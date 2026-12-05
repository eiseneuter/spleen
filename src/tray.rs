use crate::state::{RecordingPhase, SharedState};
use image::{imageops::FilterType, GenericImageView};
use ksni::{menu::StandardItem, Icon, MenuItem, Tray, TrayService};

pub struct SpleenTray {
    state: SharedState,
    recorder: Option<crate::recorder::Recorder>,
    normal_icons: Vec<Icon>,
    recording_icons: Vec<Icon>,
    ctx_waker: Option<eframe::egui::Context>,
}

impl SpleenTray {
    pub fn new(
        state: SharedState,
        recorder: Option<crate::recorder::Recorder>,
        ctx_waker: Option<eframe::egui::Context>,
    ) -> Self {
        let normal_icons = load_spleen_icons();
        let recording_icons = generate_red_dot_icons();

        Self {
            state,
            recorder,
            normal_icons,
            recording_icons,
            ctx_waker,
        }
    }

    pub fn spawn(self) -> ksni::Handle<Self> {
        let service = TrayService::new(self);
        let handle = service.handle();
        service.spawn();
        handle
    }
}

fn load_spleen_icons() -> Vec<Icon> {
    let raw_bytes = include_bytes!("../spleenicon.png");
    if let Ok(img) = image::load_from_memory(raw_bytes) {
        let mut icons = Vec::new();
        for &sz in &[24, 32, 48] {
            let resized = img.resize_exact(sz, sz, FilterType::Lanczos3);
            let mut data = Vec::with_capacity((sz * sz * 4) as usize);
            for y in 0..sz {
                for x in 0..sz {
                    let pixel = resized.get_pixel(x, y);
                    // ARGB network byte order: A, R, G, B
                    data.push(pixel[3]);
                    data.push(pixel[0]);
                    data.push(pixel[1]);
                    data.push(pixel[2]);
                }
            }
            icons.push(Icon {
                width: sz as i32,
                height: sz as i32,
                data,
            });
        }
        icons
    } else {
        generate_red_dot_icons()
    }
}

fn generate_red_dot_icons() -> Vec<Icon> {
    let mut icons = Vec::new();

    for &size in &[22, 24, 32, 48] {
        let mut data = Vec::with_capacity((size * size * 4) as usize);
        let center = size as f32 / 2.0;
        let radius = center - 2.5;

        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 - center + 0.5;
                let dy = y as f32 - center + 0.5;
                let dist = (dx * dx + dy * dy).sqrt();

                if dist <= radius {
                    // Bright vibrant red dot
                    data.push(255); // A
                    data.push(235); // R
                    data.push(25);  // G
                    data.push(25);  // B
                } else if dist <= radius + 1.2 {
                    // Anti-aliased border
                    let fraction = (radius + 1.2 - dist) / 1.2;
                    let alpha = (fraction.clamp(0.0, 1.0) * 255.0) as u8;
                    data.push(alpha); // A
                    data.push(235);   // R
                    data.push(25);    // G
                    data.push(25);    // B
                } else {
                    // Fully transparent
                    data.push(0);
                    data.push(0);
                    data.push(0);
                    data.push(0);
                }
            }
        }

        icons.push(Icon {
            width: size as i32,
            height: size as i32,
            data,
        });
    }

    icons
}

impl Tray for SpleenTray {
    fn id(&self) -> String {
        "spleen-recorder".into()
    }

    fn title(&self) -> String {
        "Spleen".into()
    }

    // Must return empty string so KDE uses the custom pixmap instead of a white monochrome theme icon!
    fn icon_name(&self) -> String {
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let is_recording = {
            let s = self.state.lock().unwrap();
            matches!(s.phase, RecordingPhase::Recording { .. })
        };

        if is_recording {
            self.recording_icons.clone()
        } else {
            self.normal_icons.clone()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let is_recording = {
            let s = self.state.lock().unwrap();
            matches!(s.phase, RecordingPhase::Recording { .. })
        };

        let recorder_clone = self.recorder.clone();
        let recorder_clone2 = self.recorder.clone();

        if is_recording {
            vec![MenuItem::Standard(StandardItem {
                label: "Stop".into(),
                icon_name: "media-playback-stop".into(),
                activate: Box::new(move |_| {
                    if let Some(r) = &recorder_clone {
                        r.stop_recording();
                    }
                }),
                ..Default::default()
            })]
        } else {
            let state_clone2 = self.state.clone();
            let waker_clone2 = self.ctx_waker.clone();

            vec![
                MenuItem::Standard(StandardItem {
                    label: "Record".into(),
                    icon_name: "media-record".into(),
                    activate: Box::new(move |_| {
                        if let Some(r) = &recorder_clone2 {
                            r.start_recording_async();
                        }
                    }),
                    ..Default::default()
                }),
                MenuItem::Separator,
                MenuItem::Standard(StandardItem {
                    label: "Fenster anzeigen".into(),
                    activate: Box::new(move |_| {
                        let mut s = state_clone2.lock().unwrap();
                        s.should_show_window = true;
                        s.is_gui_hidden = false;
                        crate::kwin::KWinManager::show_window();
                        if let Some(waker) = &waker_clone2 {
                            waker.request_repaint();
                        }
                    }),
                    ..Default::default()
                }),
                MenuItem::Separator,
                MenuItem::Standard(StandardItem {
                    label: "Quit".into(),
                    icon_name: "application-exit".into(),
                    activate: Box::new(|_| {
                        std::process::exit(0);
                    }),
                    ..Default::default()
                }),
            ]
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let mut s = self.state.lock().unwrap();
        s.should_show_window = true;
        s.is_gui_hidden = false;
        crate::kwin::KWinManager::show_window();
        if let Some(waker) = &self.ctx_waker {
            waker.request_repaint();
        }
    }
}
