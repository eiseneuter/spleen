use crate::kwin::KWinManager;
use crate::state::{RecordingPhase, SharedState, VideoFormat};
use eframe::egui::{
    self, Color32, CursorIcon, Pos2, Rect, ResizeDirection, Rounding, Stroke, Vec2,
    ViewportCommand,
};

pub struct SpleenUi;

const PANEL_WIDTH: f32 = 250.0;
const PANEL_HEIGHT: f32 = 68.0;

impl SpleenUi {
    pub fn render(
        ctx: &egui::Context,
        state_arc: &SharedState,
        on_start_record: &mut impl FnMut(),
        on_stop_record: &mut impl FnMut(),
    ) {
        let (phase, format, fps, record_mouse, record_audio, is_gui_hidden, geom) = {
            let s = state_arc.lock().unwrap();
            (
                s.phase.clone(),
                s.format,
                s.fps,
                s.record_mouse,
                s.record_audio,
                s.is_gui_hidden,
                s.geometry.clone(),
            )
        };

        // If the GUI is hidden, render absolutely nothing (100% transparent surface)
        if is_gui_hidden {
            return;
        }

        let is_recording = matches!(phase, RecordingPhase::Recording { .. });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                let rect = ui.max_rect();

                let win_w = rect.width();
                let win_h = rect.height();

                // Compute green capture frame rect:
                // When window width > PANEL_WIDTH + 2.0, frame spans the entire window.
                // When window width <= PANEL_WIDTH + 2.0, frame can be narrower than the panel (down to 140px).
                let capture_w = if win_w > PANEL_WIDTH + 2.0 {
                    win_w
                } else {
                    (geom.capture_width as f32).clamp(140.0, PANEL_WIDTH)
                };
                let capture_h = win_h;

                {
                    let mut s = state_arc.lock().unwrap();
                    s.geometry.capture_width = capture_w as u32;
                    s.geometry.window_width = win_w as u32;
                    s.geometry.window_height = win_h as u32;
                }

                let frame_rect = Rect::from_center_size(
                    rect.center(),
                    Vec2::new(capture_w, capture_h),
                );

                // 1. Draw Green Frame (continuous solid lines on all 4 sides with corner L-accents)
                // The top line runs behind the control area
                Self::draw_green_frame(ui.painter(), frame_rect);

                // 2. Handle Resizing from all sides/corners and Dragging from interior
                Self::handle_resizing_and_dragging(ui, ctx, rect, frame_rect, state_arc);

                // 3. Render Top Floating Control Panel (stays in foreground with STATIC FIXED SIZE)
                // The frame lines cleanly run behind it
                Self::render_top_panel(
                    ui,
                    ctx,
                    state_arc,
                    rect,
                    format,
                    fps,
                    record_mouse,
                    record_audio,
                );

                // 4. Render Center Controls (Record button when idle, STOP button when recording - no text modal!)
                match &phase {
                    RecordingPhase::Idle | RecordingPhase::Starting | RecordingPhase::Recording { .. } => {
                        Self::render_center_controls(
                            ui,
                            ctx,
                            frame_rect,
                            capture_w as u32,
                            capture_h as u32,
                            is_recording,
                            on_start_record,
                            on_stop_record,
                        );
                    }
                    RecordingPhase::Saving { status } => {
                        Self::render_saving_modal(ui, frame_rect, status);
                    }
                    RecordingPhase::Error(err) => {
                        Self::render_error_modal(ui, state_arc, frame_rect, err);
                    }
                }
            });
    }

    fn draw_green_frame(painter: &egui::Painter, rect: Rect) {
        let green = Color32::from_rgb(50, 245, 30); // Vibrant neon green
        let stroke_frame = Stroke::new(2.5_f32, green);
        let stroke_corner = Stroke::new(4.5_f32, green);

        // Continuous solid lines on all 4 sides (durchgezogene Linien)
        painter.line_segment([rect.left_top(), rect.right_top()], stroke_frame);
        painter.line_segment([rect.right_top(), rect.right_bottom()], stroke_frame);
        painter.line_segment([rect.right_bottom(), rect.left_bottom()], stroke_frame);
        painter.line_segment([rect.left_bottom(), rect.left_top()], stroke_frame);

        // Prominent corner L-brackets
        let corner_len = 24.0_f32;

        // Top-Left L
        painter.line_segment([rect.left_top(), rect.left_top() + Vec2::new(corner_len, 0.0)], stroke_corner);
        painter.line_segment([rect.left_top(), rect.left_top() + Vec2::new(0.0, corner_len)], stroke_corner);

        // Top-Right L
        painter.line_segment([rect.right_top(), rect.right_top() - Vec2::new(corner_len, 0.0)], stroke_corner);
        painter.line_segment([rect.right_top(), rect.right_top() + Vec2::new(0.0, corner_len)], stroke_corner);

        // Bottom-Left L
        painter.line_segment([rect.left_bottom(), rect.left_bottom() + Vec2::new(corner_len, 0.0)], stroke_corner);
        painter.line_segment([rect.left_bottom(), rect.left_bottom() - Vec2::new(0.0, corner_len)], stroke_corner);

        // Bottom-Right L
        painter.line_segment([rect.right_bottom(), rect.right_bottom() - Vec2::new(corner_len, 0.0)], stroke_corner);
        painter.line_segment([rect.right_bottom(), rect.right_bottom() - Vec2::new(0.0, corner_len)], stroke_corner);
    }

    fn handle_resizing_and_dragging(
        _ui: &egui::Ui,
        ctx: &egui::Context,
        window_rect: Rect,
        frame_rect: Rect,
        state_arc: &SharedState,
    ) {
        let pointer_pos = match ctx.input(|i| i.pointer.hover_pos()) {
            Some(pos) => pos,
            None => return,
        };

        let corner_threshold = 22.0_f32;
        let edge_threshold = 10.0_f32;

        let is_left = pointer_pos.x >= frame_rect.left() - edge_threshold && pointer_pos.x <= frame_rect.left() + edge_threshold;
        let is_right = pointer_pos.x >= frame_rect.right() - edge_threshold && pointer_pos.x <= frame_rect.right() + edge_threshold;
        let is_top = pointer_pos.y >= frame_rect.top() - edge_threshold && pointer_pos.y <= frame_rect.top() + edge_threshold;
        let is_bottom = pointer_pos.y >= frame_rect.bottom() - edge_threshold && pointer_pos.y <= frame_rect.bottom() + edge_threshold;

        let is_corner_tl = is_left && is_top && (pointer_pos - frame_rect.left_top()).length() <= corner_threshold;
        let is_corner_tr = is_right && is_top && (pointer_pos - frame_rect.right_top()).length() <= corner_threshold;
        let is_corner_bl = is_left && is_bottom && (pointer_pos - frame_rect.left_bottom()).length() <= corner_threshold;
        let is_corner_br = is_right && is_bottom && (pointer_pos - frame_rect.right_bottom()).length() <= corner_threshold;

        let resize_dir = if is_corner_tl {
            Some(ResizeDirection::NorthWest)
        } else if is_corner_tr {
            Some(ResizeDirection::NorthEast)
        } else if is_corner_bl {
            Some(ResizeDirection::SouthWest)
        } else if is_corner_br {
            Some(ResizeDirection::SouthEast)
        } else if is_top {
            Some(ResizeDirection::North)
        } else if is_bottom {
            Some(ResizeDirection::South)
        } else if is_left {
            Some(ResizeDirection::West)
        } else if is_right {
            Some(ResizeDirection::East)
        } else {
            None
        };

        let pointer_down = ctx.input(|i| i.pointer.any_pressed());
        let pointer_dragging = ctx.input(|i| i.pointer.is_decidedly_dragging());
        let is_narrow = window_rect.width() <= PANEL_WIDTH + 2.0;

        if let Some(dir) = resize_dir {
            let cursor = match dir {
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            };
            ctx.set_cursor_icon(cursor);

            if pointer_down {
                if !is_narrow {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                    KWinManager::query_geometry();
                } else if dir == ResizeDirection::North || dir == ResizeDirection::South {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                    KWinManager::query_geometry();
                } else if is_corner_bl || is_corner_br {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(ResizeDirection::South));
                    KWinManager::query_geometry();
                } else if is_corner_tl || is_corner_tr {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(ResizeDirection::North));
                    KWinManager::query_geometry();
                }
            }

            // Internal horizontal resize when window is at minimum width (PANEL_WIDTH)
            if pointer_dragging && is_narrow {
                if is_left || is_right || is_corner_tl || is_corner_tr || is_corner_bl || is_corner_br {
                    let delta_x = ctx.input(|i| i.pointer.delta().x);
                    let mut s = state_arc.lock().unwrap();
                    let current_w = s.geometry.capture_width as f32;
                    let is_left_drag = is_left || is_corner_tl || is_corner_bl;
                    let change = if is_left_drag { -delta_x * 2.0 } else { delta_x * 2.0 };
                    let new_w = (current_w + change).clamp(140.0, PANEL_WIDTH);
                    s.geometry.capture_width = new_w as u32;

                    // If dragged beyond PANEL_WIDTH, begin resizing OS window outward
                    if change > 0.0 && current_w >= PANEL_WIDTH - 2.0 {
                        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                        KWinManager::query_geometry();
                    }
                }
            }
        } else {
            // Drag window when clicking interior outside controls
            let panel_rect = Rect::from_center_size(
                Pos2::new(window_rect.center().x, window_rect.top() + 6.0 + PANEL_HEIGHT / 2.0),
                Vec2::new(PANEL_WIDTH, PANEL_HEIGHT),
            );
            let in_top_panel = panel_rect.expand(2.0).contains(pointer_pos);
            let in_center = (pointer_pos - frame_rect.center()).length() < 55.0;

            if !in_top_panel && !in_center && frame_rect.contains(pointer_pos) {
                ctx.set_cursor_icon(CursorIcon::Grab);
                if pointer_down {
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    KWinManager::query_geometry();
                }
            }
        }

        if ctx.input(|i| i.pointer.any_released()) {
            let s = state_arc.lock().unwrap();
            s.save_config();
        }
    }

    fn render_top_panel(
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        state_arc: &SharedState,
        rect: Rect,
        format: VideoFormat,
        fps: u32,
        record_mouse: bool,
        record_audio: bool,
    ) {
        // STATIC FIXED SIZE: NEVER shrinks, NEVER clipped, green frame passes behind it
        let panel_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 6.0 + PANEL_HEIGHT / 2.0),
            Vec2::new(PANEL_WIDTH, PANEL_HEIGHT),
        );

        // Solid dark background so the green frame passing behind it is cleanly covered
        let bg_color = Color32::from_rgb(38, 38, 42);
        let border_stroke = Stroke::new(1.0_f32, Color32::from_rgb(58, 58, 64));
        ui.painter().rect(panel_rect, Rounding::same(10.0), bg_color, border_stroke);

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel_rect.shrink(6.0)), |ui| {
            ui.vertical_centered(|ui| {
                // Row 1: Close (left), Mouse & Audio Checkboxes, Folder & Fullscreen (right)
                ui.horizontal(|ui| {
                    // Close Button: Red circle with X
                    let close_size = 18.0_f32;
                    let (close_rect, close_resp) = ui.allocate_exact_size(Vec2::splat(close_size), egui::Sense::click());
                    let close_color = if close_resp.hovered() {
                        Color32::from_rgb(255, 60, 60)
                    } else {
                        Color32::from_rgb(220, 40, 40)
                    };
                    let p = ui.painter();
                    p.circle_stroke(close_rect.center(), close_size / 2.0, Stroke::new(1.4_f32, close_color));
                    p.line_segment(
                        [close_rect.center() - Vec2::splat(3.5), close_rect.center() + Vec2::splat(3.5)],
                        Stroke::new(1.6_f32, close_color),
                    );
                    p.line_segment(
                        [close_rect.center() + Vec2::new(-3.5, 3.5), close_rect.center() + Vec2::new(3.5, -3.5)],
                        Stroke::new(1.6_f32, close_color),
                    );
                    if close_resp.clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }

                    ui.add_space(8.0);

                    // Mouse Checkbox
                    let mut mouse_val = record_mouse;
                    if ui.checkbox(&mut mouse_val, "Mouse").changed() {
                        let mut s = state_arc.lock().unwrap();
                        s.record_mouse = mouse_val;
                        s.save_config();
                    }

                    ui.add_space(6.0);

                    // Audio Checkbox
                    let mut audio_val = record_audio;
                    if ui.checkbox(&mut audio_val, "Audio").changed() {
                        let mut s = state_arc.lock().unwrap();
                        s.record_audio = audio_val;
                        s.save_config();
                    }

                    // Right elements: Fullscreen & Folder buttons
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Folder Button
                        let folder_size = 18.0_f32;
                        let (f_rect, f_resp) = ui.allocate_exact_size(Vec2::splat(folder_size), egui::Sense::click());
                        let f_color = if f_resp.hovered() {
                            Color32::from_rgb(255, 60, 60)
                        } else {
                            Color32::from_rgb(220, 40, 40)
                        };
                        let p = ui.painter();
                        p.circle_stroke(f_rect.center(), folder_size / 2.0, Stroke::new(1.4_f32, f_color));
                        p.text(
                            f_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "📁",
                            egui::FontId::proportional(10.0),
                            f_color,
                        );
                        if f_resp.clicked() {
                            let dir = {
                                let s = state_arc.lock().unwrap();
                                s.output_dir.clone()
                            };
                            let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
                        }

                        ui.add_space(4.0);

                        // Fullscreen Button
                        let fs_btn = ui.add(egui::Button::new("⛶").small());
                        if fs_btn.on_hover_text("Vollbild (bündig an den Bildschirmkanten)").clicked() {
                            let (sw, sh) = {
                                let s = state_arc.lock().unwrap();
                                s.geometry.screen_size()
                            };
                            // Resize ourselves right away so it also works without
                            // KWin, then let KWin snap us flush into the corner -
                            // a Wayland client cannot position itself.
                            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                                sw as f32, sh as f32,
                            )));
                            KWinManager::set_fullscreen();
                        }
                    });
                });

                ui.add_space(3.0);

                // Row 2: Format selector, FPS selector
                ui.horizontal(|ui| {
                    // Format selector pill
                    let fmt_label = match format {
                        VideoFormat::Mp4 => "MP4 (H.264)",
                        VideoFormat::Gif => "GIF (low quality)",
                    };
                    let fmt_btn = ui.add(
                        egui::Button::new(egui::RichText::new(fmt_label).size(10.0).color(Color32::WHITE))
                            .fill(Color32::from_rgb(28, 28, 30))
                            .rounding(Rounding::same(5.0)),
                    );
                    if fmt_btn.clicked() {
                        let mut s = state_arc.lock().unwrap();
                        s.format = match s.format {
                            VideoFormat::Mp4 => {
                                s.fps = 15; // GIF defaults to 15 fps
                                VideoFormat::Gif
                            }
                            VideoFormat::Gif => {
                                s.fps = 20;
                                VideoFormat::Mp4
                            }
                        };
                        s.save_config();
                    }

                    // FPS selector
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let fps_label = format!("{} fps", fps);
                        let fps_btn = ui.add(
                            egui::Button::new(egui::RichText::new(fps_label).size(10.0).color(Color32::WHITE))
                                .fill(Color32::from_rgb(28, 28, 30))
                                .rounding(Rounding::same(5.0)),
                        );
                        if fps_btn.clicked() {
                            let mut s = state_arc.lock().unwrap();
                            s.fps = match s.fps {
                                15 => 20,
                                20 => 30,
                                30 => 60,
                                _ => 15,
                            };
                            s.save_config();
                        }
                    });
                });
            });
        });
    }

    fn render_center_controls(
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        rect: Rect,
        width: u32,
        height: u32,
        is_recording: bool,
        on_start_record: &mut impl FnMut(),
        on_stop_record: &mut impl FnMut(),
    ) {
        let center = rect.center();

        // 1. Pixel Counter Badge (W x H)
        let dim_text = format!("{} x {}", width, height);
        let pill_size = Vec2::new(96.0, 24.0);
        let pill_rect = Rect::from_center_size(center - Vec2::new(0.0, 58.0), pill_size);
        ui.painter().rect(
            pill_rect,
            Rounding::same(8.0),
            Color32::from_rgb(50, 54, 58),
            Stroke::NONE,
        );
        ui.painter().text(
            pill_rect.center(),
            egui::Align2::CENTER_CENTER,
            dim_text,
            egui::FontId::proportional(12.0),
            Color32::from_rgb(50, 245, 30), // neon green
        );

        // 2. Large Round Button: Record when idle, STOP when recording (no extra text modal!)
        let btn_radius = 32.0_f32;
        let btn_center = center;
        let btn_rect = Rect::from_center_size(btn_center, Vec2::splat(btn_radius * 2.0));

        let response = ui.allocate_rect(btn_rect, egui::Sense::click());
        let is_hovered = response.hovered();

        // Outer dark ring
        ui.painter().circle_filled(btn_center, btn_radius, Color32::from_rgb(55, 58, 62));
        // Middle grey ring
        ui.painter().circle_filled(btn_center, 24.0_f32, Color32::from_rgb(110, 115, 120));

        if is_recording {
            // STOP BUTTON: Red square in the center
            let square_color = if is_hovered {
                Color32::from_rgb(255, 60, 60)
            } else {
                Color32::from_rgb(235, 25, 25)
            };
            let sq_size = 18.0_f32;
            let sq_rect = Rect::from_center_size(btn_center, Vec2::splat(sq_size));
            ui.painter().rect_filled(sq_rect, Rounding::same(3.0), square_color);
        } else {
            // RECORD BUTTON: Red circle in the center
            let red_color = if is_hovered {
                Color32::from_rgb(255, 45, 45)
            } else {
                Color32::from_rgb(235, 25, 25)
            };
            ui.painter().circle_filled(btn_center, 16.0_f32, red_color);
        }

        if is_hovered {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }

        if response.clicked() {
            if is_recording {
                on_stop_record();
            } else {
                on_start_record();
            }
        }

        // 3. Hotkey Pill Badge (Ctrl + Shift + R)
        let hotkey_pill_size = Vec2::new(125.0, 24.0);
        let hotkey_rect = Rect::from_center_size(center + Vec2::new(0.0, 58.0), hotkey_pill_size);
        ui.painter().rect(
            hotkey_rect,
            Rounding::same(8.0),
            Color32::from_rgb(50, 54, 58),
            Stroke::NONE,
        );
        ui.painter().text(
            hotkey_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Ctrl + Shift + R",
            egui::FontId::proportional(11.5),
            Color32::from_rgb(50, 245, 30), // neon green
        );
    }

    fn render_saving_modal(
        ui: &mut egui::Ui,
        rect: Rect,
        status: &str,
    ) {
        let center = rect.center();
        let modal_rect = Rect::from_center_size(center, Vec2::new(320.0, 110.0));

        ui.painter().rect(
            modal_rect,
            Rounding::same(12.0),
            Color32::from_rgb(32, 34, 38),
            Stroke::new(1.5_f32, Color32::from_rgb(50, 245, 30)),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(modal_rect.shrink(14.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.heading(egui::RichText::new("💾 Speichern unter...").color(Color32::WHITE).size(15.0));
                ui.add_space(8.0);
                ui.label(egui::RichText::new(status).color(Color32::from_rgb(200, 200, 200)).size(12.0));
            });
        });
    }

    fn render_error_modal(
        ui: &mut egui::Ui,
        state_arc: &SharedState,
        rect: Rect,
        err: &str,
    ) {
        let center = rect.center();
        let modal_rect = Rect::from_center_size(center, Vec2::new(320.0, 140.0));

        ui.painter().rect(
            modal_rect,
            Rounding::same(14.0),
            Color32::from_rgb(42, 24, 24),
            Stroke::new(1.5_f32, Color32::from_rgb(255, 60, 60)),
        );

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(modal_rect.shrink(14.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.heading(egui::RichText::new("⚠️ Fehler").color(Color32::from_rgb(255, 60, 60)).size(15.0));
                ui.add_space(8.0);
                ui.label(egui::RichText::new(err).color(Color32::WHITE).size(12.0));
                ui.add_space(10.0);

                if ui.button("Zurück").clicked() {
                    let mut s = state_arc.lock().unwrap();
                    s.phase = RecordingPhase::Idle;
                }
            });
        });
    }
}
