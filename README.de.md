# Spleen - Wayland Screen Recorder in Rust 🎬

Ein schlanker, moderner und performanter Bildschirmrekorder für Wayland (KDE Plasma & andere Wayland-Compositors), geschrieben in **Rust**.

![Icon](spleenicon.png)

## ✨ Features & Funktionen

- **Interaktiver Rahmen im Look des Designs:**
  - Markanter neongrüner Rahmen mit echten L-Eckmarkierungen.
  - **Unabhängiges Eck- und Kanten-Resizing:** Jede Ecke und jede Kante lässt sich mit der Maus unabhängig ziehen, ohne dass benachbarte Seiten mitskalieren.
  - **Freies Verschieben:** Durch Klick auf den Innenbereich lässt sich der gesamte Rahmen nahtlos über den gewünschten Aufnahmebereich bewegen.
  - **Live-Pixelzähler:** Das zentrierte Badge (z. B. `547 x 420`) aktualisiert sich in Echtzeit bei jeder Größenänderung.

- **Kompakte Kontrollleiste (zentriert an der Oberkante):**
  - **Schließen-Symbol (`✕`):** Beendet die Anwendung direkt.
  - **Maus-Checkbox:** Schaltet die Sichtbarkeit des Mauszeigers im Video ein/aus.
  - **Audio-Checkbox:** Rote Status-Checkbox. Zeichnet den Desktop-Sound des aktuellen Audio-Outputs auf (Monitor-Stream).
  - **Vollbild-Button (`⛶`):** Legt den Rahmen bündig über den gesamten Monitor (Position *und* Größe, via KWin).
  - **Kanten-Snapping:** Wird der Rahmen beim Verschieben oder Vergrößern bis auf 24 px an eine Bildschirmkante gebracht, rastet er bündig daran ein.
  - **Ordner-Symbol (`📁`):** Öffnet den Zielordner (`~/Videos/Spleen/`) direkt im Dateimanager (Dolphin).

- **Aufnahmeformate & Bildwiederholrate:**
  - Umschaltung zwischen **MP4 (H.264)** und **GIF (low quality)**.
  - FPS-Auswahl: **15 / 20 / 30 / 60 fps** (GIF wählt automatisch 15 fps).
  - **Konstante Qualität (CRF 20) statt fester Bitrate** – keine Klötzchen/Blockartefakte mehr bei Bewegung. Das x264-Speed-Preset wird automatisch anhand Auflösung, FPS und CPU-Kernzahl gewählt, damit die Aufnahme in Echtzeit durchläuft.

- **Großer Record-Button & Hotkey:**
  - Zentraler roter Aufnahmeknopf im markanten Design.
  - Globaler & lokaler Hotkey: **`Ctrl + Shift + R`**.
  - Sobald die Aufnahme startet, **verschwindet das Programmfenster komplett**, sodass nur der gewünschte Bildschirmbereich aufgenommen wird.

- **System-Tray Integration (StatusNotifierItem / KSNI):**
  - **Normaler Modus:** Zeigt das hinterlegte `spleenicon.png`. Menü enthält *Record* und *Quit*.
  - **Aufnahme-Modus:** Das Tray-Icon wechselt dynamisch zu einem auffälligen **roten Punkt**, Menü bietet *Stop*.
  - Bei *Stop* (über Tray oder Hotkey) erscheint das Fenster sofort wieder.

- **Speichern:**
  - Der *Speichern unter*-Dialog öffnet sich **parallel** zum Finalisieren der Videodatei, statt darauf zu warten – das Speichern fühlt sich dadurch deutlich schneller an.
  - Liegt das Ziel auf demselben Dateisystem, ist das Ablegen ein reines `rename` und damit sofort erledigt.
  - Nach Fertigstellung kann die Aufnahme mit einem Klick im Ordner angezeigt werden.

---

## 🚀 Starten

### Release-Binary ausführen:
```bash
./target/release/spleen
```
Oder direkt über das Startmenü / KRunner: **Spleen** eintippen und starten.

### Im Entwicklungsmodus starten:
```bash
cargo run --release
```

---

## 🛠 Technische Details

- **GUI-Toolkit:** `eframe` / `egui` (Hardware-beschleunigt, transparentes und rahmenloses Wayland-Fenster).
- **Wayland Video-Capture:** `ashpd` (XDG Desktop Portal ScreenCast) & PipeWire.
- **Video- & Audio-Pipeline:** GStreamer (`pipewiresrc`, `videocrop`, `queue`, `videorate`, `x264enc` im CRF-Modus, `h264parse`, `mp4mux`, `pulsesrc`, `avenc_aac`). Ein `queue` entkoppelt Capture- und Encoder-Thread, damit sich keine Frames stauen und die Datei beim Stoppen sofort fertig ist.
- **Tray-System:** `ksni` (Freedesktop / KDE StatusNotifierItem Protokoll).
- **Globale Shortcuts & Geometrie:** KWin D-Bus Scripting Bridge.
