use crate::state::{RecordingPhase, SharedState, VideoFormat};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::Session;
use chrono::Local;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct WarmPortalSession {
    pub screencast: Screencast,
    pub session: Session<Screencast>,
    pub node_id: u32,
    pub record_mouse: bool,
}

pub struct RecorderSession {
    child: Child,
    temp_file: PathBuf,
    format: VideoFormat,
    fps: u32,
    _pw_fd: std::os::fd::OwnedFd,
}

#[derive(Clone)]
pub struct Recorder {
    state: SharedState,
    session: Arc<Mutex<Option<RecorderSession>>>,
    warm_portal: Arc<tokio::sync::Mutex<Option<WarmPortalSession>>>,
    waker: Option<eframe::egui::Context>,
    tray_handle: Arc<Mutex<Option<ksni::Handle<crate::tray::SpleenTray>>>>,
    tokio_handle: tokio::runtime::Handle,
}

impl Recorder {
    pub fn new(state: SharedState, waker: Option<eframe::egui::Context>) -> Self {
        let rec = Self {
            state,
            session: Arc::new(Mutex::new(None)),
            warm_portal: Arc::new(tokio::sync::Mutex::new(None)),
            waker,
            tray_handle: Arc::new(Mutex::new(None)),
            tokio_handle: tokio::runtime::Handle::current(),
        };

        rec.prewarm();
        rec
    }

    pub fn set_tray_handle(&self, handle: ksni::Handle<crate::tray::SpleenTray>) {
        *self.tray_handle.lock().unwrap() = Some(handle);
    }

    pub fn notify_tray(&self) {
        if let Some(tray) = self.tray_handle.lock().unwrap().as_ref() {
            tray.update(|_| {});
        }
    }

    pub fn start_recording_async(&self) {
        if self.is_recording() {
            return;
        }

        let rec = self.clone();
        self.tokio_handle.spawn(async move {
            // 1. Hide GUI immediately (transparent buffer & KWin minimize)
            {
                let mut s = rec.state.lock().unwrap();
                s.is_gui_hidden = true;
            }
            crate::kwin::KWinManager::hide_window();
            if let Some(waker) = &rec.waker {
                waker.request_repaint();
            }

            // 2. Wait 80ms to ensure window buffer is cleared and unmapped
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;

            // 3. Start recording
            if let Err(e) = rec.start_recording().await {
                eprintln!("Error starting recorder: {}", e);
                let mut s = rec.state.lock().unwrap();
                s.phase = RecordingPhase::Error(format!("Aufnahme fehlgeschlagen: {}", e));
                s.is_gui_hidden = false;
                s.should_show_window = true;
                crate::kwin::KWinManager::show_window();
                if let Some(waker) = &rec.waker {
                    waker.request_repaint();
                }
            }
        });
    }

    pub fn toggle_recording_async(&self) {
        if self.is_recording() {
            self.stop_recording();
        } else {
            self.start_recording_async();
        }
    }

    pub fn prewarm(&self) {
        let warm_slot = self.warm_portal.clone();
        let record_mouse = {
            let s = self.state.lock().unwrap();
            s.record_mouse
        };

        self.tokio_handle.spawn(async move {
            println!("Pre-warming ScreenCast portal session in background...");
            match Self::create_portal_session(record_mouse).await {
                Ok(warm) => {
                    println!("ScreenCast portal session pre-warmed successfully! Node: {}", warm.node_id);
                    let mut lock = warm_slot.lock().await;
                    *lock = Some(warm);
                }
                Err(e) => {
                    eprintln!("Pre-warming ScreenCast portal session failed: {}", e);
                }
            }
        });
    }

    async fn create_portal_session(record_mouse: bool) -> Result<WarmPortalSession, Box<dyn std::error::Error + Send + Sync>> {
        let screencast = Screencast::new().await?;
        let session = screencast.create_session(Default::default()).await?;

        let cursor_mode = if record_mouse {
            CursorMode::Embedded
        } else {
            CursorMode::Hidden
        };

        let token_path = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("spleen")
            .join("portal_token.txt");
        let saved_token = std::fs::read_to_string(&token_path).ok();
        let token_str = saved_token.as_deref().map(str::trim);

        let sources: enumflags2::BitFlags<SourceType> = SourceType::Monitor.into();
        let mut select_options = SelectSourcesOptions::default()
            .set_cursor_mode(cursor_mode)
            .set_sources(sources)
            .set_persist_mode(ashpd::desktop::PersistMode::ExplicitlyRevoked);

        if let Some(tok) = token_str {
            if !tok.is_empty() {
                select_options = select_options.set_restore_token(Some(tok));
            }
        }

        screencast.select_sources(&session, select_options).await?;

        let start_res = screencast.start(&session, None, Default::default()).await?;
        let response = start_res.response()?;

        if let Some(tok) = response.restore_token() {
            if let Some(p) = token_path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let _ = std::fs::write(&token_path, tok);
        }

        let streams = response.streams();
        let stream = streams
            .first()
            .ok_or_else(|| "No screencast stream returned by portal")?;
        let node_id = stream.pipe_wire_node_id();

        Ok(WarmPortalSession {
            screencast,
            session,
            node_id,
            record_mouse,
        })
    }

    #[allow(dead_code)]
    pub fn is_recording(&self) -> bool {
        self.session.lock().unwrap().is_some()
    }

    pub async fn start_recording(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (format, fps, record_mouse, record_audio, output_dir, geom) = {
            let s = self.state.lock().unwrap();
            (
                s.format,
                s.fps,
                s.record_mouse,
                s.record_audio,
                s.output_dir.clone(),
                s.geometry.clone(),
            )
        };

        let _ = std::fs::create_dir_all(&output_dir);
        let temp_file = output_dir.join(format!(".spleen_rec_tmp_{}.mp4", std::process::id()));

        // Obtain PipeWire stream & FD from warm session or fresh session with fallback
        let mut warm_lock = self.warm_portal.lock().await;

        let (pw_fd, node_id) = match warm_lock.take() {
            Some(warm) if warm.record_mouse == record_mouse => {
                match warm.screencast.open_pipe_wire_remote(&warm.session, Default::default()).await {
                    Ok(fd) => {
                        let nid = warm.node_id;
                        *warm_lock = Some(warm);
                        (fd, nid)
                    }
                    Err(e) => {
                        eprintln!("Warm portal session invalid ({:?}), creating fresh session...", e);
                        let fresh = Self::create_portal_session(record_mouse).await?;
                        let fd = fresh.screencast.open_pipe_wire_remote(&fresh.session, Default::default()).await?;
                        let nid = fresh.node_id;
                        *warm_lock = Some(fresh);
                        (fd, nid)
                    }
                }
            }
            _ => {
                println!("Creating fresh ScreenCast portal session...");
                let fresh = Self::create_portal_session(record_mouse).await?;
                let fd = fresh.screencast.open_pipe_wire_remote(&fresh.session, Default::default()).await?;
                let nid = fresh.node_id;
                *warm_lock = Some(fresh);
                (fd, nid)
            }
        };

        let raw_fd = pw_fd.as_raw_fd();
        // Clear FD_CLOEXEC so child process can inherit it
        unsafe {
            libc::fcntl(raw_fd, libc::F_SETFD, 0);
        }

        // Calculate accurate crops (accounting for centered frame when width < panel width)
        let panel_w = 250_u32;
        let (crop_x, crop_w) = if geom.capture_width < panel_w {
            let offset = (panel_w - geom.capture_width) / 2;
            (geom.x.max(0) as u32 + offset, geom.capture_width)
        } else {
            (geom.x.max(0) as u32, geom.window_width)
        };
        let crop_y = geom.y.max(0) as u32;
        let crop_h = geom.window_height;

        let (sw, sh) = geom.screen_size();

        let crop_x = crop_x.clamp(0, sw.saturating_sub(10));
        let crop_y = crop_y.clamp(0, sh.saturating_sub(10));
        let max_w = sw.saturating_sub(crop_x);
        let max_h = sh.saturating_sub(crop_y);
        let mut w = crop_w.clamp(32, max_w);
        let mut h = crop_h.clamp(32, max_h);

        // Enforce even dimensions for H.264
        w = (w / 2) * 2;
        h = (h / 2) * 2;

        let top = crop_y;
        let left = crop_x;
        let right = sw.saturating_sub(left + w);
        let bottom = sh.saturating_sub(top + h);

        println!(
            "Starting recording: {}x{} at ({},{}) on screen {}x{}, crop: T{} L{} R{} B{}",
            w, h, left, top, sw, sh, top, left, right, bottom
        );

        let want_audio = record_audio && format == VideoFormat::Mp4;
        let pipeline_args = Self::build_pipeline_args(
            raw_fd,
            node_id,
            (top, left, right, bottom),
            fps,
            w,
            h,
            want_audio,
            &temp_file,
        );

        println!("GStreamer pipeline: {}", pipeline_args.join(" "));

        let mut child = Command::new("gst-launch-1.0")
            .arg("-e") // -e forwards EOS on SIGINT
            .args(&pipeline_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        // These pipes MUST be drained. gst-launch writes its messages from the
        // same thread that runs the GLib main loop, so a full pipe blocks it in
        // write() - the SIGINT below would then never be handled and the
        // recording could not be stopped at all.
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || Self::drain_child_output(out));
        }
        if let Some(err) = child.stderr.take() {
            std::thread::spawn(move || Self::drain_child_output(err));
        }

        let session_obj = RecorderSession {
            child,
            temp_file: temp_file.clone(),
            format,
            fps,
            _pw_fd: pw_fd,
        };

        *self.session.lock().unwrap() = Some(session_obj);

        {
            let mut s = self.state.lock().unwrap();
            s.phase = RecordingPhase::Recording {
                started_at: Instant::now(),
                temp_file,
                format,
            };
        }

        self.notify_tray();

        if let Some(waker) = &self.waker {
            waker.request_repaint();
        }

        Ok(())
    }

    /// Forward a child pipe to our own stderr, and keep reading it forever.
    /// Printing is capped because a misconfigured pipeline can repeat the same
    /// warning thousands of times, but reading never stops - that is the whole
    /// point of this thread.
    fn drain_child_output<R: std::io::Read>(reader: R) {
        use std::io::{BufRead, BufReader};

        let mut printed = 0_usize;
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            if printed < 200 {
                eprintln!("[gst] {}", line);
            } else if printed == 200 {
                eprintln!("[gst] (weitere Ausgaben werden unterdrückt)");
            }
            printed += 1;
        }
    }

    /// Pick an x264 speed preset that still encodes faster than realtime on the
    /// machine at hand. Image quality is pinned by the CRF value, so a faster
    /// preset costs file size - not picture quality.
    fn x264_speed_preset(w: u32, h: u32, fps: u32) -> &'static str {
        let pixel_rate = w as u64 * h as u64 * fps.max(1) as u64;
        let cores = std::thread::available_parallelism()
            .map(|n| n.get() as u64)
            .unwrap_or(4);

        // Rule of thumb per core: ~30 MPix/s at veryfast, ~55 at superfast.
        if pixel_rate <= cores * 30_000_000 {
            "veryfast"
        } else if pixel_rate <= cores * 55_000_000 {
            "superfast"
        } else {
            "ultrafast"
        }
    }

    /// gst-launch argument vector, one element per pipeline token.
    ///
    /// Every token has to stay its own argv element: gst-launch escapes spaces
    /// inside a token before parsing, which is exactly what keeps an output path
    /// containing spaces in one piece.
    ///
    /// Two things matter here for the result quality: the encoder runs in
    /// constant-quality mode (CRF) instead of a hard 4 Mbit/s cap - that fixed
    /// cap is what produced blocky macroblock artefacts whenever something moved
    /// on screen - and a queue decouples the capture thread from the encoder, so
    /// frames no longer pile up and the file is finished almost instantly on stop.
    #[allow(clippy::too_many_arguments)]
    fn build_pipeline_args(
        raw_fd: i32,
        node_id: u32,
        crop: (u32, u32, u32, u32),
        fps: u32,
        w: u32,
        h: u32,
        want_audio: bool,
        temp_file: &PathBuf,
    ) -> Vec<String> {
        let (top, left, right, bottom) = crop;
        let fps = fps.max(1);
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(16);

        let mut a: Vec<String> = Vec::new();
        let mut tok = |s: &str| a.push(s.to_string());

        // Muxer + sink first so both branches can reference "mux.".
        tok("mp4mux");
        tok("name=mux");
        tok("faststart=false");
        tok("!");
        tok("filesink");
        tok(&format!("location={}", temp_file.to_string_lossy()));
        tok("sync=false");

        // --- video branch ---------------------------------------------------
        tok("pipewiresrc");
        tok(&format!("fd={}", raw_fd));
        tok(&format!("path={}", node_id));
        tok("keepalive-time=1000");
        tok("resend-last=true");
        tok("do-timestamp=true");
        tok("provide-clock=false");
        tok("!");
        tok("videocrop");
        tok(&format!("top={}", top));
        tok(&format!("left={}", left));
        tok(&format!("right={}", right));
        tok(&format!("bottom={}", bottom));
        // Absorbs capture bursts so PipeWire never has to wait for the encoder.
        tok("!");
        tok("queue");
        tok("max-size-buffers=0");
        tok("max-size-bytes=0");
        tok("max-size-time=4000000000");
        tok("!");
        tok("videorate");
        tok("!");
        tok(&format!("video/x-raw,framerate={}/1", fps));
        tok("!");
        tok("videoconvert");
        tok(&format!("n-threads={}", threads.min(8)));
        tok("!");
        tok("x264enc");
        tok(&format!("speed-preset={}", Self::x264_speed_preset(w, h, fps)));
        // pass=qual + quantizer is x264's CRF mode: constant quality, variable
        // bitrate. qp-max keeps the worst case away from visible blockiness.
        tok("pass=qual");
        tok("quantizer=20");
        tok("qp-max=32");
        tok(&format!("key-int-max={}", fps * 2));
        tok("bframes=0");
        tok(&format!("threads={}", threads));
        tok("sliced-threads=false");
        tok("!");
        tok("h264parse");
        tok("!");
        tok("queue");
        tok("!");
        tok("mux.");

        // --- audio branch: desktop output of the current default sink --------
        if want_audio {
            for t in [
                "pulsesrc",
                "device=@DEFAULT_SINK@.monitor",
                "!",
                "audioconvert",
                "!",
                "audioresample",
                "!",
                "audio/x-raw,channels=2",
                "!",
                "avenc_aac",
                "bitrate=160000",
                "!",
                // mp4mux has to line both branches up, so this branch must be
                // able to buffer at least as much as the video encoder delays.
                // The default 1s queue is less than x264's lookahead latency,
                // which makes mp4mux spam "Impossible to configure latency".
                "queue",
                "max-size-buffers=0",
                "max-size-bytes=0",
                "max-size-time=5000000000",
                "!",
                "mux.",
            ] {
                tok(t);
            }
        }

        a
    }

    pub fn stop_recording(&self) {
        let maybe_session = self.session.lock().unwrap().take();
        if let Some(mut session) = maybe_session {
            let state_arc = self.state.clone();
            let waker_clone = self.waker.clone();
            let rec_clone = self.clone();

            {
                let mut s = state_arc.lock().unwrap();
                s.phase = RecordingPhase::Saving {
                    status: "Beende Videoaufzeichnung...".into(),
                };
            }
            if let Some(waker) = &waker_clone {
                waker.request_repaint();
            }

            std::thread::spawn(move || {
                // Target path is needed up front so the file dialog can be opened
                // in parallel with the encoder flush below.
                let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
                let ext = match session.format {
                    VideoFormat::Mp4 => "mp4",
                    VideoFormat::Gif => "gif",
                };
                let filter_str = match session.format {
                    VideoFormat::Mp4 => "Video (*.mp4)",
                    VideoFormat::Gif => "GIF Animation (*.gif)",
                };
                let default_dir = {
                    let s = state_arc.lock().unwrap();
                    s.output_dir.clone()
                };
                let default_file = default_dir.join(format!("Spleen_{}.{}", timestamp, ext));

                // Starting kdialog costs noticeably more time than flushing the
                // encoder, so both happen at once instead of one after the other.
                let (dialog_tx, dialog_rx) = std::sync::mpsc::channel();
                {
                    let default_file = default_file.clone();
                    let filter = filter_str.to_string();
                    std::thread::spawn(move || {
                        let _ = dialog_tx.send(Self::prompt_save_as_dialog(&default_file, &filter));
                    });
                }

                // SIGINT makes gst-launch (-e) send EOS, so mp4mux writes the
                // final headers and the file stays playable.
                let pid = session.child.id() as i32;
                unsafe {
                    libc::kill(pid, libc::SIGINT);
                }

                // Generous timeout: killing early would leave a broken MP4. With
                // the queue in front of the encoder there is no backlog left to
                // drain, so in practice this returns within a few hundred ms.
                let start_wait = Instant::now();
                let mut resent_sigint = false;
                loop {
                    match session.child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) => {
                            let waited = start_wait.elapsed();
                            if !resent_sigint && waited > std::time::Duration::from_secs(2) {
                                // Cheap safety net in case the first signal was
                                // raised before the handler was installed.
                                resent_sigint = true;
                                unsafe {
                                    libc::kill(pid, libc::SIGINT);
                                }
                            }
                            if waited > std::time::Duration::from_secs(30) {
                                eprintln!("GStreamer did not finish in time, terminating.");
                                let _ = session.child.kill();
                                let _ = session.child.wait();
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
                println!(
                    "Videodatei fertiggestellt in {} ms",
                    start_wait.elapsed().as_millis()
                );

                // The capture is over, so the window and the tray icon come back
                // right now instead of after the file dialog - otherwise nothing
                // tells the user that the recording actually stopped.
                {
                    let mut s = state_arc.lock().unwrap();
                    s.phase = RecordingPhase::Saving {
                        status: "Speichern...".into(),
                    };
                    s.is_gui_hidden = false;
                    s.should_show_window = true;
                }
                crate::kwin::KWinManager::show_window();
                rec_clone.notify_tray();
                if let Some(waker) = &waker_clone {
                    waker.request_repaint();
                }

                let chosen_path = dialog_rx.recv().unwrap_or(None);

                if let Some(mut target_path) = chosen_path {
                    if target_path.extension().is_none() {
                        target_path.set_extension(ext);
                    }
                    if let Some(parent) = target_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }

                    match session.format {
                        VideoFormat::Mp4 => {
                            // Same filesystem is the normal case, so this is a
                            // rename and therefore instant.
                            if std::fs::rename(&session.temp_file, &target_path).is_err() {
                                let _ = std::fs::copy(&session.temp_file, &target_path);
                                let _ = std::fs::remove_file(&session.temp_file);
                            }
                        }
                        VideoFormat::Gif => {
                            Self::convert_to_gif(&session.temp_file, &target_path, session.fps);
                            let _ = std::fs::remove_file(&session.temp_file);
                        }
                    }
                    println!("Aufnahme erfolgreich gespeichert unter: {}", target_path.display());
                } else {
                    println!("Speichern abgebrochen. Lösche temporäre Aufnahme.");
                    let _ = std::fs::remove_file(&session.temp_file);
                }

                // Immediately return to Idle and restore window for a new recording
                {
                    let mut s = state_arc.lock().unwrap();
                    s.phase = RecordingPhase::Idle;
                    s.is_gui_hidden = false;
                    s.should_show_window = true;
                }
                crate::kwin::KWinManager::show_window();

                rec_clone.notify_tray();
                rec_clone.prewarm();

                if let Some(waker) = &waker_clone {
                    waker.request_repaint();
                }
            });
        }
    }

    /// Single-pass GIF conversion with an adaptive palette - a plain `fps=`
    /// filter leaves the default 216-colour web palette, which is what made
    /// GIF exports look banded.
    fn convert_to_gif(source: &PathBuf, target: &PathBuf, fps: u32) {
        let filter = format!(
            "fps={},split[a][b];[a]palettegen=stats_mode=diff[p];\
             [b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
            fps.max(1)
        );
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-i",
                &source.to_string_lossy(),
                "-filter_complex",
                &filter,
                "-loop",
                "0",
                &target.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        // Fall back to the simple filter if the palette graph was rejected.
        let ok = status.map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-i",
                    &source.to_string_lossy(),
                    "-vf",
                    &format!("fps={}", fps.max(1)),
                    &target.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn prompt_save_as_dialog(default_file: &PathBuf, filter: &str) -> Option<PathBuf> {
        // 1. Try native KDE kdialog first
        match Command::new("kdialog")
            .args([
                "--getsavefilename",
                default_file.to_str().unwrap_or(""),
                filter,
            ])
            .output()
        {
            Ok(output) => {
                // If kdialog ran, user either picked a file or clicked Cancel.
                // If Cancel was clicked, return None immediately (NEVER show a second dialog!).
                if output.status.success() {
                    let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !path_str.is_empty() {
                        return Some(PathBuf::from(path_str));
                    }
                }
                return None;
            }
            Err(_) => {
                // kdialog is not installed on system, fallback to zenity
            }
        }

        // 2. Fallback to zenity only if kdialog command was not found
        if let Ok(output) = Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                &format!("--filename={}", default_file.display()),
            ])
            .output()
        {
            if output.status.success() {
                let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !path_str.is_empty() {
                    return Some(PathBuf::from(path_str));
                }
            }
        }

        None
    }
}
