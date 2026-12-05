mod app;
mod kwin;
mod recorder;
mod state;
mod tray;
mod ui;

use app::SpleenApp;
use kwin::KWinManager;
use recorder::Recorder;
use state::{AppState, SharedState};
use tray::SpleenTray;

use eframe::egui::ViewportBuilder;
use std::sync::{Arc, Mutex};

fn main() -> Result<(), eframe::Error> {
    // 1. Initialize Tokio Runtime for async portal / dbus tasks
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");

    let _guard = rt.enter();

    // 2. Load window and app icon
    let icon_bytes = include_bytes!("../spleenicon.png");
    let icon_data = eframe::icon_data::from_png_bytes(icon_bytes).ok();

    // 3. Application State (loads persisted SpleenConfig)
    let initial_state = AppState::default();
    let init_w = (initial_state.geometry.capture_width.max(250)) as f32;
    let init_h = initial_state.geometry.window_height as f32;

    let state: SharedState = Arc::new(Mutex::new(initial_state));

    // 4. Viewport Options (Borderless, Transparent, Resizable)
    let mut viewport = ViewportBuilder::default()
        .with_title("Spleen - Wayland Screen Recorder")
        .with_transparent(true)
        .with_decorations(false)
        .with_inner_size([init_w, init_h])
        .with_min_inner_size([250.0, 160.0])
        .with_resizable(true);

    if let Some(icon) = icon_data {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let state_for_app = state.clone();

    eframe::run_native(
        "Spleen - Wayland Screen Recorder",
        native_options,
        Box::new(move |cc| {
            let egui_ctx = cc.egui_ctx.clone();

            // Initialize Recorder first so KWinManager and SpleenTray can invoke it directly
            let recorder = Recorder::new(state_for_app.clone(), Some(egui_ctx.clone()));

            // Spawn KWin D-Bus service and global hotkey listener
            let kwin_mgr = KWinManager::new(state_for_app.clone(), recorder.clone(), Some(egui_ctx.clone()));
            kwin_mgr.start();

            // Spawn KSNI System Tray
            let tray = SpleenTray::new(state_for_app.clone(), Some(recorder.clone()), Some(egui_ctx.clone()));
            let tray_handle = tray.spawn();

            // Register tray handle with recorder for icon updates
            recorder.set_tray_handle(tray_handle.clone());

            Ok(Box::new(SpleenApp::new(
                state_for_app,
                recorder,
            )))
        }),
    )
}
