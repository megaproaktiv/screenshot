# Screenshot – Notizen für die Entwicklung

Screenshot ist ein Desktop-Programm für Bildschirmfotos (macOS als Hauptziel, Windows mitgebaut).
Es nimmt per Tastenkürzel einen Bereich, ein Fenster, den ganzen Bildschirm oder einen einmal
festgelegten „festen Bereich“ auf und öffnet die Aufnahme in einem Editor mit Pfeilen, Unschärfe,
Zahlen, Text im abgerundeten Kasten, Ausschneiden/Einfügen und Zuschneiden. Keine Videoaufnahme.

Früherer Name: **Bildfang** (bis 0.1). Seit 0.2 heißt alles „Screenshot“, siehe „Daten“ unten.

## Regeln

- **Clean Room:** Das Programm ist ein eigener Nachbau der Kernfunktionen von Snagit 2024. Nichts aus
  dem Original (Programm, Dateien, Ordner) wird geöffnet, gelesen, gestartet oder zerlegt. Keine
  Logos, Markennamen, Bilder oder Texte des Originals übernehmen. Gestaltung und Symbole sind eigene.
- Oberfläche auf **Deutsch**, Code und Kommentare auf Englisch in einfachen Worten.
- Kein Dev-Server, keine Watcher, nichts, was nicht von selbst endet.
- `--screenshot <datei.png>` muss funktionieren: startet wie beim ersten Mal (Übungsbild statt
  eigener Aufnahmen, keine Tastenkürzel, kein Menüleisten-Symbol, Fenster ohne Fokus), zeichnet
  etwa 120 Frames, speichert das Fenster als PNG und beendet sich (`src/shot.rs`).

## Bauen, testen, verpacken

```sh
cargo build                 # Debug-Build, target/debug/Screenshot
cargo test                  # 16 Tests, ohne sichtbare Fenster (egui_kittest + wgpu)
sh paket.sh                 # alle Downloads nach dist/, siehe unten
./target/debug/Screenshot --screenshot /tmp/bild.png   # Startprobe
SCREENSHOT_DATA=/tmp/probe ./target/debug/Screenshot   # mit eigenem Datenordner ausprobieren
```

`paket.sh` baut:

- `dist/Screenshot.app` – Universal-Programm (arm64 + x86_64 per `lipo`), Symbol aus
  `shots/icon.png`, Info.plist mit Version aus `Cargo.toml`, nur **ad-hoc signiert**
  (`codesign --sign -`). Auf anderen Macs warnt Gatekeeper; dort Rechtsklick › Öffnen oder
  `xattr -dr com.apple.quarantine Screenshot.app`. Nach jedem neuen Build fragt macOS evtl. erneut
  nach der Erlaubnis „Bildschirmaufnahme“.
- `dist/Screenshot-<version>-macos.zip`
- `dist/Screenshot-<version>-windows-x64.zip` – `Screenshot.exe`, auf dem Mac quer übersetzt mit
  dem Ziel `x86_64-pc-windows-gnu`. Voraussetzung: `brew install mingw-w64` und
  `rustup target add x86_64-pc-windows-gnu aarch64-apple-darwin x86_64-apple-darwin`.
  Die exe braucht nur Windows-eigene DLLs. Sie wurde bisher **nicht auf echtem Windows gestartet**.

Die Tests schreiben Bilder nach `shots/` (`start`, `marks`, `settings`, `text`, `part`, `pasted`,
`crop`, `export`, `icon`, `menubar` …). Nach UI-Änderungen diese Bilder ansehen. `shots/icon.png`
wird von `paket.sh` gebraucht und vom Test `export_matches_the_editor` erzeugt.

### Neue Version veröffentlichen

1. Version in `Cargo.toml` erhöhen, `cargo test`, `sh paket.sh`.
2. `git commit`, `git tag v<version>`, `git push --follow-tags`.
3. `gh release create v<version> dist/Screenshot-<version>-*.zip --title … --notes …`
   (`gh` nimmt den Server aus `git remote -v`; das Repository ist privat).

## Aufbau (`src/`)

| Datei | Inhalt |
|---|---|
| `main.rs` | Start, Fenstergröße 1240×800 (min. 1060×620), App-Symbol, `--screenshot` |
| `app.rs` | Der Programmzustand `App`: Aufnahmen auslösen, Editor-Fenster (Leisten, Werkzeuge, Eigenschaften, Streifen unten), Einstellungen, Tastatur, Kopieren/Ausschneiden/Einfügen, Zuschneiden, Herausziehen, „Bearbeiten“ in einem anderen Programm |
| `canvas.rs` | Zeichenfläche: Bild mit Markierungen anzeigen, Maus, Werkzeuge (Auswählen, Pfeil, Unschärfe, Zahl, Text, Ausschneiden, Zuschneiden), Zoom |
| `model.rs` | `Doc` (Aufnahme + Markierungen + Rückgängig), `Mark` (Arrow, Blur, Number, Text, Picture), `Piece` (eingefügtes Bild als Base64-PNG) |
| `render.rs` | Gemeinsame Formen für Editor und Export, Unschärfe, `flatten` (fertiges Bild), Text im Kasten, Schriften |
| `overlay.rs` | Auswahl von Bereich/Fenster auf einem eingefrorenen Bild aller Bildschirme (je Bildschirm ein Fenster „Screenshot Auswahl n“) |
| `platform.rs` | Alles mit dem Betriebssystem: Bildschirme, Fenster, Pixel holen, Erlaubnis, Fokus, Teilen-Menü, Ziehen in den Finder (`DragSource`), Öffnen in anderem Programm, Ton. macOS über objc2/CoreGraphics, sonst über `xcap` |
| `hotkeys.rs` | Globale Tastenkürzel (`global-hotkey`) und das eine Symbol in der Menüleiste mit Menü (`tray-icon`) |
| `store.rs` | Einstellungen und Aufnahmen auf der Platte, Schreiben im Hintergrund-Thread |
| `look.rs` | Farben, Schriften, selbst gezeichnete Symbole und Knöpfe, App-Symbol |
| `sample.rs` | Das ausgedachte Übungsbild vor der ersten Aufnahme |
| `shot.rs` | Der `--screenshot`-Lauf |
| `tests.rs` | UI-Tests, die das echte Fenster steuern |

### Bedienung (zum Nachprüfen)

- Globale Kürzel, Standard: ⌃⇧1 Bereich, ⌃⇧2 Fenster, ⌃⇧3 Bildschirm, ⌃⇧4 fester Bereich
  (in den Einstellungen änderbar). Esc bricht die Auswahl ab.
- Werkzeuge: V Auswählen, P Pfeil, U Unschärfe, Z Zahl, T Text, A Ausschneiden, C Zuschneiden.
- ⌘Z / ⌘⇧Z, ⌘C / ⌘X / ⌘V, ⌘S speichern, ⌘0 einpassen, ⌘+ / ⌘−, Entf löscht, Enter bestätigt
  das Zuschneiden, Esc beendet Werkzeug/Text.
- Menüleiste: **nur ein** Symbol (gefüllte Kachel mit ausgesparten Ecken und Punkt). Sein Menü:
  die vier Aufnahmearten, „Screenshot öffnen“, „Beenden“. Einzelne Symbole je Aufnahmeart waren
  kurz drin (0.2) und wurden auf Wunsch wieder entfernt.
- „Bearbeiten“ öffnet eine Kopie in einem einstellbaren Programm, Standard **PhotoCraft**.

## Daten

- Einstellungen und Aufnahmen: `~/Library/Application Support/Bildfang/` (Windows:
  `%APPDATA%\Bildfang`, Linux: `~/.local/share/bildfang`). Der Ordner behält absichtlich den alten
  Namen, damit frühere Aufnahmen erhalten bleiben. `SCREENSHOT_DATA` setzt einen anderen Ordner.
  - `einstellungen.json` – `Settings` (Kürzel, Verhalten nach der Aufnahme, feste Bereiche,
    Programm zum Bearbeiten, Aussehen neuer Markierungen). Unbekannte Felder werden ignoriert,
    fehlende bekommen Standardwerte (`#[serde(default)]`).
  - `Aufnahmen/<id>.png`, `<id>.klein.png` (Vorschau), `<id>.json` (`Shot`: Zeit, Art, Größe,
    Skalierung, Markierungen). `id` = `JJJJMMTT-HHMMSS-mmm`.
- Kopien für andere Programme: `~/Pictures/Screenshot/` (werden nie überschrieben).
- Zum Herausziehen/Teilen: Temp-Ordner `screenshot-teilen`, beim Start geleert.

## Fallstricke

- Aufnahmen lassen die eigenen Fenster weg über `CGWindowListCreateImageFromArray` (veraltet,
  funktioniert auf macOS 27).
- `MenuEvent::set_event_handler` (muda/tray-icon) wirkt nur **einmal** pro Lauf; Menüeinträge
  haben deshalb feste Namen (`ENTRIES` in `hotkeys.rs`).
- Das Menüleisten-Symbol wird erst 0,5 s nach dem Start angelegt (`App::tray_soon`); zu früh
  angelegte Symbole landeten in zufälliger Reihenfolge.
- Die `drag`-Crate verträgt sich nicht mit tray-icon (gtk); das Ziehen in den Finder ist selbst
  geschrieben (`platform::drag_file`). Nach dem Ziehen meldet macOS das Loslassen nicht ans
  Fenster, darum schickt `raw_input_hook` es nach.
- Bild und JSON einer Aufnahme werden oft gleichzeitig geschrieben: Temp-Dateien hängen `.tmp`
  an den **vollen** Namen an (`write_safely`), sonst gehen Daten verloren.
- Fehlende Zeichen in der Schrift (z. B. „↩“) erscheinen als Kästchen; lieber Wörter nehmen.
- Das Einstellungsfenster scrollt, wenn das Fenster klein ist; „Fertig“ bleibt immer sichtbar.
- Crop und Ausschneiden ändern das Grundbild; Rückgängig hält `State { base, marks }` und gilt nur,
  solange das Programm läuft.
- Ebenen: Unschärfen und eingefügte Bilder liegen in der Reihenfolge ihres Entstehens unter Pfeilen,
  Zahlen und Text. Eine Unschärfe verdeckt vorher eingefügte Bilder, ein später eingefügtes Bild
  liegt über der Unschärfe.

## Noch nicht im Alltag geprüft

Echtes Ablegen im Finder, Öffnen in PhotoCraft, System-Zwischenablage, Speichern-Dialog,
Teilen-Menü, echte Tastendrücke der globalen Kürzel, echter Mausklick auf das Menüleisten-Symbol,
mehrere Bildschirme, die Windows-Version auf einem echten Windows.

## Versionen

- **0.3.0** – nur noch ein Symbol in der Menüleiste; Universal-Mac-App und Windows-Build; diese Datei.
- **0.2.0** – Name „Screenshot“; vier Aufnahme-Symbole in der Menüleiste (in 0.3 wieder entfernt).
- **0.1.x** – „Bildfang“: Aufnahme per Kürzel, Editor mit Pfeil/Unschärfe/Zahl, fester Bereich;
  danach Herausziehen als PNG, Ausschneiden/Einfügen, Text im Kasten, Zuschneiden,
  „Bearbeiten“ in PhotoCraft.
