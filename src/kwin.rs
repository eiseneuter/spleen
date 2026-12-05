use crate::state::SharedState;
use zbus::connection;
use zbus::interface;

pub struct SpleenDbus {
    state: SharedState,
    recorder: crate::recorder::Recorder,
    waker: Option<eframe::egui::Context>,
}

#[interface(name = "org.spleen.Recorder")]
impl SpleenDbus {
    async fn update_geometry(&self, x: i32, y: i32, w: i32, h: i32, screen_w: i32, screen_h: i32) {
        let seq = {
            let mut s = self.state.lock().unwrap();
            s.geometry.x = x;
            s.geometry.y = y;
            s.geometry.window_width = w as u32;
            s.geometry.window_height = h as u32;
            if w as u32 > 250 {
                s.geometry.capture_width = w as u32;
            }
            if screen_w > 0 && screen_h > 0 {
                s.geometry.screen_width = screen_w as u32;
                s.geometry.screen_height = screen_h as u32;
            }
            // Geometry updates arrive on every single mouse step while moving or
            // resizing, so config writes and edge snapping are deferred until the
            // user actually lets go (see settle task below).
            s.geom_seq = s.geom_seq.wrapping_add(1);
            s.geom_seq
        };

        if let Some(waker) = &self.waker {
            waker.request_repaint();
        }

        let state = self.state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(220)).await;
            KWinManager::settle_geometry(&state, seq);
        });
    }

    async fn toggle_record(&self) {
        self.recorder.toggle_recording_async();
    }
}

pub struct KWinManager {
    state: SharedState,
    recorder: crate::recorder::Recorder,
    waker: Option<eframe::egui::Context>,
}

impl KWinManager {
    pub fn new(
        state: SharedState,
        recorder: crate::recorder::Recorder,
        waker: Option<eframe::egui::Context>,
    ) -> Self {
        Self { state, recorder, waker }
    }

    pub fn start(&self) {
        let dbus_obj = SpleenDbus {
            state: self.state.clone(),
            recorder: self.recorder.clone(),
            waker: self.waker.clone(),
        };

        // Spawn D-Bus server in tokio runtime
        tokio::spawn(async move {
            match connection::Builder::session() {
                Ok(builder) => {
                    match builder
                        .name("org.spleen.Recorder")
                        .and_then(|b| b.serve_at("/org/spleen/Recorder", dbus_obj))
                    {
                        Ok(configured_builder) => {
                            match configured_builder.build().await {
                                Ok(_conn) => {
                                    println!("D-Bus service 'org.spleen.Recorder' successfully registered.");
                                    std::future::pending::<()>().await;
                                }
                                Err(e) => eprintln!("Failed to build D-Bus connection: {}", e),
                            }
                        }
                        Err(e) => eprintln!("Failed to configure D-Bus builder: {}", e),
                    }
                }
                Err(e) => eprintln!("Failed to open D-Bus session bus: {}", e),
            }
        });

        // Initialize persistent KWin script for global shortcut and continuous geometry tracking
        Self::install_persistent_kwin_script();
    }

    /// Distance (in px) within which a window edge is pulled flush to the screen edge.
    const SNAP_PX: i32 = 24;

    /// Called a short moment after the last geometry update. If nothing moved in
    /// the meantime the interaction is over: snap the frame to the screen edges
    /// and persist the configuration once.
    fn settle_geometry(state: &SharedState, seq: u64) {
        let target = {
            let mut s = state.lock().unwrap();
            if s.geom_seq != seq {
                return; // still moving - a later settle task will handle it
            }

            let (sw, sh) = s.geometry.screen_size();
            let (sw, sh) = (sw as i32, sh as i32);
            let cur = (
                s.geometry.x,
                s.geometry.y,
                s.geometry.window_width as i32,
                s.geometry.window_height as i32,
            );

            // The very first report after startup must not reshape the window.
            let first_report = s.last_settled_size.is_none();
            let size_changed = s
                .last_settled_size
                .map(|(lw, lh)| lw as i32 != cur.2 || lh as i32 != cur.3)
                .unwrap_or(true);

            s.last_settled_size = Some((cur.2 as u32, cur.3 as u32));
            s.save_config();

            if first_report {
                None
            } else {
                Some(Self::snap_rect(cur, (sw, sh), size_changed)).filter(|snapped| *snapped != cur)
            }
        };

        if let Some((x, y, w, h)) = target {
            Self::set_geometry(x, y, w, h);
        }
    }

    /// Pure geometry math so it stays testable: pulls edges flush to the output.
    /// A resize drags the nearest edge outwards/inwards, a move translates the
    /// whole frame.
    fn snap_rect(
        rect: (i32, i32, i32, i32),
        screen: (i32, i32),
        size_changed: bool,
    ) -> (i32, i32, i32, i32) {
        let (mut x, mut y, mut w, mut h) = rect;
        let (sw, sh) = screen;
        let snap = Self::SNAP_PX;

        if size_changed {
            if x.abs() <= snap {
                w += x;
                x = 0;
            }
            if ((x + w) - sw).abs() <= snap {
                w = sw - x;
            }
            if y.abs() <= snap {
                h += y;
                y = 0;
            }
            if ((y + h) - sh).abs() <= snap {
                h = sh - y;
            }
        } else {
            if x.abs() <= snap {
                x = 0;
            } else if ((x + w) - sw).abs() <= snap {
                x = sw - w;
            }
            if y.abs() <= snap {
                y = 0;
            } else if ((y + h) - sh).abs() <= snap {
                y = sh - h;
            }
        }

        // Never produce a frame the app cannot live with.
        w = w.clamp(250, sw.max(250));
        h = h.clamp(160, sh.max(160));
        x = x.clamp(0, (sw - w).max(0));
        y = y.clamp(0, (sh - h).max(0));

        (x, y, w, h)
    }

    /// Move/resize the Spleen window via KWin (Wayland clients cannot position
    /// themselves). Coordinates are relative to the window's current output.
    pub fn set_geometry(x: i32, y: i32, w: i32, h: i32) {
        std::thread::spawn(move || {
            let script = format!(
                r#"
            var wins = workspace.windowList();
            for (var i = 0; i < wins.length; ++i) {{
                var win = wins[i];
                if (win.resourceClass === 'spleen' || (win.caption && win.caption.indexOf('Spleen - Wayland') !== -1)) {{
                    var ox = 0, oy = 0;
                    if (win.output && win.output.geometry) {{
                        ox = win.output.geometry.x;
                        oy = win.output.geometry.y;
                    }}
                    win.frameGeometry = {{ x: ox + {x}, y: oy + {y}, width: {w}, height: {h} }};
                    break;
                }}
            }}
            "#
            );
            Self::run_ephemeral_kwin_script(&script);
        });
    }

    /// Snap the frame to the full geometry of the output it currently sits on,
    /// flush with all four screen edges.
    pub fn set_fullscreen() {
        std::thread::spawn(|| {
            let script = r#"
            var wins = workspace.windowList();
            for (var i = 0; i < wins.length; ++i) {
                var win = wins[i];
                if (win.resourceClass === 'spleen' || (win.caption && win.caption.indexOf('Spleen - Wayland') !== -1)) {
                    var g = (win.output && win.output.geometry)
                        ? win.output.geometry
                        : { x: 0, y: 0, width: workspace.workspaceWidth, height: workspace.workspaceHeight };
                    win.frameGeometry = { x: g.x, y: g.y, width: g.width, height: g.height };
                    callDBus(
                        "org.spleen.Recorder", "/org/spleen/Recorder", "org.spleen.Recorder",
                        "UpdateGeometry",
                        0, 0, Math.round(g.width), Math.round(g.height),
                        Math.round(g.width), Math.round(g.height)
                    );
                    break;
                }
            }
            "#;
            Self::run_ephemeral_kwin_script(script);
        });
    }

    pub fn query_geometry() {
        std::thread::spawn(|| {
            Self::execute_kwin_query();
        });
    }

    pub fn hide_window() {
        std::thread::spawn(|| {
            let script = r#"
            var wins = workspace.windowList();
            for (var i = 0; i < wins.length; ++i) {
                var w = wins[i];
                if (w.resourceClass === 'spleen' || (w.caption && w.caption.indexOf('Spleen - Wayland') !== -1)) {
                    w.minimized = true;
                    break;
                }
            }
            "#;
            Self::run_ephemeral_kwin_script(script);
        });
    }

    pub fn show_window() {
        std::thread::spawn(|| {
            let script = r#"
            var wins = workspace.windowList();
            for (var i = 0; i < wins.length; ++i) {
                var w = wins[i];
                if (w.resourceClass === 'spleen' || (w.caption && w.caption.indexOf('Spleen - Wayland') !== -1)) {
                    w.minimized = false;
                    workspace.activeWindow = w;
                    break;
                }
            }
            "#;
            Self::run_ephemeral_kwin_script(script);
        });
    }

    fn run_ephemeral_kwin_script(script: &str) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = std::env::temp_dir().join(format!("spleen_cmd_{}_{}.js", std::process::id(), nanos));
        if std::fs::write(&tmp_path, script).is_ok() {
            if let Ok(output) = std::process::Command::new("qdbus6")
                .args([
                    "org.kde.KWin",
                    "/Scripting",
                    "org.kde.kwin.Scripting.loadScript",
                    tmp_path.to_str().unwrap(),
                ])
                .output()
            {
                let script_id = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if let Ok(id) = script_id.parse::<i32>() {
                    let script_path = format!("/Scripting/Script{}", id);
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                        .output();
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.stop"])
                        .output();
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", &id.to_string()])
                        .output();
                }
            }
            let _ = std::fs::remove_file(&tmp_path);
        }
    }

    fn install_persistent_kwin_script() {
        std::thread::spawn(|| {
            // Give D-Bus server a brief moment to bind
            std::thread::sleep(std::time::Duration::from_millis(150));

            let script_content = r#"
            // Spleen KWin Script: Global shortcut and real-time geometry tracking
            try {
                registerShortcut("SpleenRecord", "Spleen Screen Recorder (Toggle)", "Ctrl+Shift+R", function() {
                    callDBus("org.spleen.Recorder", "/org/spleen/Recorder", "org.spleen.Recorder", "ToggleRecord");
                });
            } catch (e) {
                console.log("Spleen shortcut registration note: " + e);
            }

            function attachToSpleen(w) {
                if (!w) return;
                var isSpleen = (w.resourceClass === "spleen") ||
                               (w.caption && w.caption.indexOf("Spleen - Wayland Screen Recorder") !== -1);
                if (isSpleen) {
                    function sendGeom() {
                        var outX = 0, outY = 0;
                        var outW = workspace.workspaceWidth || 2560;
                        var outH = workspace.workspaceHeight || 1440;
                        if (w.output && w.output.geometry) {
                            outX = w.output.geometry.x;
                            outY = w.output.geometry.y;
                            outW = w.output.geometry.width;
                            outH = w.output.geometry.height;
                        }
                        var rx = Math.round(w.x - outX);
                        var ry = Math.round(w.y - outY);
                        var rw = Math.round(w.width);
                        var rh = Math.round(w.height);

                        callDBus(
                            "org.spleen.Recorder",
                            "/org/spleen/Recorder",
                            "org.spleen.Recorder",
                            "UpdateGeometry",
                            rx,
                            ry,
                            rw,
                            rh,
                            Math.round(outW),
                            Math.round(outH)
                        );
                    }

                    if (w.frameGeometryChanged) {
                        w.frameGeometryChanged.connect(sendGeom);
                    }
                    sendGeom();
                }
            }

            var windows = workspace.windowList();
            for (var i = 0; i < windows.length; ++i) {
                attachToSpleen(windows[i]);
            }

            if (workspace.windowAdded) {
                workspace.windowAdded.connect(attachToSpleen);
            }
            "#;

            let tmp_path = std::env::temp_dir().join(format!("spleen_kwin_{}.js", std::process::id()));
            if std::fs::write(&tmp_path, script_content).is_ok() {
                if let Ok(output) = std::process::Command::new("qdbus6")
                    .args([
                        "org.kde.KWin",
                        "/Scripting",
                        "org.kde.kwin.Scripting.loadScript",
                        tmp_path.to_str().unwrap(),
                    ])
                    .output()
                {
                    let script_id = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if let Ok(id) = script_id.parse::<i32>() {
                        let script_path = format!("/Scripting/Script{}", id);
                        let _ = std::process::Command::new("qdbus6")
                            .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                            .output();
                    }
                }
                let _ = std::fs::remove_file(&tmp_path);
            }
        });
    }

    fn execute_kwin_query() {
        let script_content = r#"
        var windows = workspace.windowList();
        for (var i = 0; i < windows.length; ++i) {
            var w = windows[i];
            var isSpleen = (w.resourceClass === "spleen") ||
                           (w.caption && w.caption.indexOf("Spleen - Wayland Screen Recorder") !== -1);
            if (isSpleen) {
                var outX = 0, outY = 0;
                var outW = workspace.workspaceWidth || 2560;
                var outH = workspace.workspaceHeight || 1440;
                if (w.output && w.output.geometry) {
                    outX = w.output.geometry.x;
                    outY = w.output.geometry.y;
                    outW = w.output.geometry.width;
                    outH = w.output.geometry.height;
                }
                var rx = Math.round(w.x - outX);
                var ry = Math.round(w.y - outY);
                var rw = Math.round(w.width);
                var rh = Math.round(w.height);

                callDBus(
                    "org.spleen.Recorder",
                    "/org/spleen/Recorder",
                    "org.spleen.Recorder",
                    "UpdateGeometry",
                    rx,
                    ry,
                    rw,
                    rh,
                    Math.round(outW),
                    Math.round(outH)
                );
                break;
            }
        }
        "#;

        let tmp_path = std::env::temp_dir().join(format!("spleen_geom_{}.js", std::process::id()));
        if std::fs::write(&tmp_path, script_content).is_ok() {
            if let Ok(output) = std::process::Command::new("qdbus6")
                .args([
                    "org.kde.KWin",
                    "/Scripting",
                    "org.kde.kwin.Scripting.loadScript",
                    tmp_path.to_str().unwrap(),
                ])
                .output()
            {
                let script_id = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if let Ok(id) = script_id.parse::<i32>() {
                    let script_path = format!("/Scripting/Script{}", id);
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                        .output();
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.stop"])
                        .output();
                    let _ = std::process::Command::new("qdbus6")
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", &id.to_string()])
                        .output();
                }
            }
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KWinManager;

    const SCREEN: (i32, i32) = (1920, 1080);

    #[test]
    fn resize_near_edges_pulls_frame_flush() {
        // Bottom right corner dragged to within the snap distance of the edges.
        let got = KWinManager::snap_rect((1000, 600, 905, 470), SCREEN, true);
        assert_eq!(got, (1000, 600, 920, 480));
    }

    #[test]
    fn resize_near_top_left_keeps_opposite_edge_put() {
        // Top left dragged close to 0,0: position snaps, size grows accordingly.
        let got = KWinManager::snap_rect((18, 12, 600, 450), SCREEN, true);
        assert_eq!(got, (0, 0, 618, 462));
    }

    #[test]
    fn full_screen_sized_frame_snaps_to_whole_output() {
        let got = KWinManager::snap_rect((7, 9, 1910, 1065), SCREEN, true);
        assert_eq!(got, (0, 0, 1920, 1080));
    }

    #[test]
    fn move_translates_instead_of_resizing() {
        let got = KWinManager::snap_rect((15, 900, 600, 170), SCREEN, false);
        assert_eq!(got, (0, 910, 600, 170));
    }

    #[test]
    fn far_from_any_edge_is_left_untouched() {
        let rect = (500, 400, 600, 450);
        assert_eq!(KWinManager::snap_rect(rect, SCREEN, true), rect);
        assert_eq!(KWinManager::snap_rect(rect, SCREEN, false), rect);
    }
}
