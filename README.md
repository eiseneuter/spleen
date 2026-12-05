# Spleen

Lean screen recorder for KDE Plasma 6 on Wayland, written in Rust. Drag the frame, hit record, done.

**[Download the AppImage](https://github.com/eiseneuter/spleen/releases/latest)**

![The recording frame with control bar, pixel counter and record button](screenshots/recording-frame.png)

## Features

- **Just the area you need:** a neon-green frame marks the recording area. Every corner and edge can be dragged on its own, the frame snaps to the screen edges within 24 px, shows its size in pixels live, and one click stretches it across the whole monitor.
- **Out of the way:** as soon as recording starts, the window disappears completely – the video shows only your content. Stop via the tray icon (it turns red while recording) or the hotkey.
- **MP4 (H.264) or GIF** at 15, 20, 30 or 60 frames per second. Constant image quality instead of a fixed bitrate – no blocky artifacts during motion; the encoder speed adapts to resolution, frame rate and CPU.
- **Desktop audio** and **mouse cursor** can be switched on or off.
- **Global hotkey** Ctrl+Shift+R.
- **Fast saving:** the save dialog opens while the video is still being finalised; the folder button opens `~/Videos/Spleen/`.

## Requirements

- KDE Plasma 6 on Wayland (Spleen talks to KWin for the frame and the hotkey, and uses the desktop portal for screen capture).
- GStreamer (`gst-launch-1.0`) with the PipeWire plugin, the good, bad and ugly plugin sets (x264 is in *ugly*) and gst-libav for audio.
- ffmpeg, for GIF export only.

The AppImage runs on systems with glibc 2.35 or newer and does not need FUSE.

## Build

```bash
cargo run --release        # run from source
./build_appimage.sh        # build Spleen-<version>-x86_64.AppImage
```

How it works: `eframe`/`egui` for the transparent, borderless window, the XDG desktop portal (`ashpd`) and PipeWire for capture, a GStreamer pipeline (`x264enc` in constant-quality mode, `mp4mux`, `pulsesrc` + `avenc_aac`) for encoding, `ksni` for the tray icon, and KWin scripting over D-Bus for geometry and shortcuts.

A more detailed description in German is in [README.de.md](README.de.md).
