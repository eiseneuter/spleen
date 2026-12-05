use crate::kwin::KWinManager;
use crate::recorder::Recorder;
use crate::state::SharedState;
use crate::ui::SpleenUi;
use eframe::egui::{self, ViewportCommand};

pub struct SpleenApp {
    state: SharedState,
    recorder: Recorder,
}

impl SpleenApp {
    pub fn new(
        state: SharedState,
        recorder: Recorder,
    ) -> Self {
        Self {
            state,
            recorder,
        }
    }

    fn start_recording(&mut self) {
        self.recorder.start_recording_async();
    }

    fn stop_recording(&mut self) {
        self.recorder.stop_recording();
    }
}

impl eframe::App for SpleenApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // 100% fully transparent window background
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Check local keyboard shortcut: Ctrl + Shift + R
        let hotkey_pressed = ctx.input(|i| {
            i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::R)
        });

        if hotkey_pressed {
            self.recorder.toggle_recording_async();
        }

        {
            let mut s = self.state.lock().unwrap();

            if s.trigger_toggle_record {
                s.trigger_toggle_record = false;
                drop(s);
                self.recorder.toggle_recording_async();
            } else if s.trigger_start_record {
                s.trigger_start_record = false;
                drop(s);
                self.start_recording();
            } else if s.trigger_stop_record {
                s.trigger_stop_record = false;
                drop(s);
                self.stop_recording();
            } else {
                if s.should_show_window {
                    s.should_show_window = false;
                    s.is_gui_hidden = false;
                    KWinManager::show_window();
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }

                if s.should_hide_window {
                    s.should_hide_window = false;
                    s.is_gui_hidden = true;
                    KWinManager::hide_window();
                    ctx.request_repaint();
                }
            }
        }

        let rec_for_start = self.recorder.clone();
        let mut start_callback = move || {
            rec_for_start.start_recording_async();
        };

        let rec_for_stop = self.recorder.clone();
        let mut stop_callback = move || {
            rec_for_stop.stop_recording();
        };

        SpleenUi::render(ctx, &self.state, &mut start_callback, &mut stop_callback);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let s = self.state.lock().unwrap();
        s.save_config();
    }
}
