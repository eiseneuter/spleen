use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoFormat {
    Mp4,
    Gif,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpleenConfig {
    pub capture_width: u32,
    pub capture_height: u32,
    pub format: VideoFormat,
    pub fps: u32,
    pub record_mouse: bool,
    pub record_audio: bool,
    pub output_dir: PathBuf,
}

impl Default for SpleenConfig {
    fn default() -> Self {
        let default_output_dir = dirs::video_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
            .join("Spleen");

        Self {
            capture_width: 600,
            capture_height: 450,
            format: VideoFormat::Mp4,
            fps: 20,
            record_mouse: true,
            record_audio: true,
            output_dir: default_output_dir,
        }
    }
}

impl SpleenConfig {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("spleen")
            .join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(data) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&data) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum RecordingPhase {
    Idle,
    Starting,
    Recording {
        started_at: Instant,
        temp_file: PathBuf,
        format: VideoFormat,
    },
    Saving {
        status: String,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub window_width: u32,
    pub window_height: u32,
    pub capture_width: u32,
    pub screen_width: u32,
    pub screen_height: u32,
}

impl Geometry {
    /// Screen size of the output the window currently lives on, with a sane
    /// fallback in case KWin has not reported anything yet.
    pub fn screen_size(&self) -> (u32, u32) {
        let w = if self.screen_width >= 160 { self.screen_width } else { 1920 };
        let h = if self.screen_height >= 160 { self.screen_height } else { 1080 };
        (w, h)
    }
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            x: 980,
            y: 495,
            window_width: 600,
            window_height: 450,
            capture_width: 600,
            screen_width: 2560,
            screen_height: 1440,
        }
    }
}

pub struct AppState {
    pub format: VideoFormat,
    pub fps: u32,
    pub record_mouse: bool,
    pub record_audio: bool,
    pub output_dir: PathBuf,
    pub phase: RecordingPhase,
    pub geometry: Geometry,
    pub is_gui_hidden: bool,

    // Geometry settling / edge snapping
    pub geom_seq: u64,
    pub last_settled_size: Option<(u32, u32)>,

    // Flags for cross-thread synchronization (UI, KWin D-Bus, Tray)
    pub trigger_toggle_record: bool,
    pub trigger_start_record: bool,
    pub trigger_stop_record: bool,
    pub should_show_window: bool,
    pub should_hide_window: bool,
}

impl Default for AppState {
    fn default() -> Self {
        let cfg = SpleenConfig::load();
        let _ = std::fs::create_dir_all(&cfg.output_dir);

        let geom = Geometry {
            capture_width: cfg.capture_width,
            window_width: cfg.capture_width.max(250),
            window_height: cfg.capture_height,
            ..Geometry::default()
        };

        Self {
            format: cfg.format,
            fps: cfg.fps,
            record_mouse: cfg.record_mouse,
            record_audio: cfg.record_audio,
            output_dir: cfg.output_dir,
            phase: RecordingPhase::Idle,
            geometry: geom,
            is_gui_hidden: false,

            geom_seq: 0,
            last_settled_size: None,

            trigger_toggle_record: false,
            trigger_start_record: false,
            trigger_stop_record: false,
            should_show_window: false,
            should_hide_window: false,
        }
    }
}

impl AppState {
    pub fn save_config(&self) {
        let cfg = SpleenConfig {
            capture_width: self.geometry.capture_width,
            capture_height: self.geometry.window_height,
            format: self.format,
            fps: self.fps,
            record_mouse: self.record_mouse,
            record_audio: self.record_audio,
            output_dir: self.output_dir.clone(),
        };
        cfg.save();
    }
}

pub type SharedState = Arc<Mutex<AppState>>;
