<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/marke/logo-dark.svg">
    <img alt="Tonfeder" src="docs/marke/logo-light.svg" width="560">
  </picture>
</p>

<p align="center">
  <b>Taste halten, sprechen, loslassen — und der Text steht in jeder App.</b><br>
  Eine Spracheingabe für alle Programme. Komplett lokal, ohne Konto, ohne Cloud.
</p>

> **Tonfeder hieß früher DictaFlow** — dieselbe App, neuer Name. Einstellungen,
> Verlauf und Modelle werden beim ersten Start automatisch übernommen.

<p align="center">
  <a href="https://github.com/patimweb-labs/tonfeder/releases/latest"><b>Download</b></a> ·
  macOS · Windows · Linux ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <img src="docs/bilder/tonfeder-dark.png" alt="Tonfeder: Diktat fertig, Text im Fenster, Verlauf links" width="860">
</p>

**Inhalt** ·
[Warum Tonfeder](#warum-tonfeder) ·
[Was es kann](#was-es-kann) ·
[So sieht es aus](#so-sieht-es-aus) ·
[Modelle](#modelle) ·
[Im Vergleich](#im-vergleich) ·
[Installation](#installation) ·
[Daten und Datenschutz](#daten-und-datenschutz) ·
[Entwicklung](#entwicklung)

## Warum Tonfeder

Jedes Programm hat seine eigene Diktierfunktion — oder gar keine. Teams, Outlook,
Slack, der Browser, das Terminal, die IDE: überall ein anderer Knopf, eine andere
Qualität, oft ein Upload in irgendeine Cloud. **Tonfeder ersetzt das alles durch
eine einzige Spracheingabe**, die überall gleich funktioniert: Taste halten,
sprechen, loslassen — der Text landet genau dort, wo der Cursor steht.

Der eigentliche Gewinn ist ein anderer: **Du denkst laut, statt zu tippen.**
Wer schreibt, bleibt an Formulierungen hängen, korrigiert mitten im Satz und
verliert den Faden. Sprechen ist schneller als jede Tastatur und näher am
Gedanken — du sagst, was du meinst, so wie du es meinst, und hast es sofort als
Text: eine Mail, eine Antwort im Chat, ein Ticket, eine Notiz, ein Prompt für die
KI, einen Befehl im Terminal.

Und das alles **auf deinem Rechner**. Die Erkennung läuft lokal — auf dem Mac
sogar auf der Neural Engine. Kein Wort verlässt das Gerät, es gibt kein Konto,
kein Abo und kein Wortlimit.

## Was es kann

- **Diktieren in jede App.** Push-to-Talk mit einer Taste deiner Wahl — eine
  Modifikatortaste wie rechte ⌘/⌥, jede andere Taste oder eine Maustaste
  (Seitentasten). Die Taste wird abgefangen, die App im Vordergrund merkt nichts
  davon und behält den Fokus.
- **Feste Ziel-App.** Leg eine App fest (z. B. Teams oder das Terminal) — jedes
  Diktat landet dort, auch wenn gerade etwas anderes vorne ist. Danach geht der
  Fokus zurück.
- **Tippen oder Einfügen.** Automatisch das Richtige: Terminals bekommen Zeichen
  für Zeichen, alle anderen über die Zwischenablage — deren alter Inhalt kommt
  danach zurück. Optional mit Enter am Ende, praktisch für Befehle und Prompts.
- **Live-Transkript.** Während du sprichst, siehst du den Text entstehen; beim
  Loslassen wird die ganze Aufnahme noch einmal sauber erkannt.
- **Kleine Anzeige** am unteren Bildschirmrand, solange du in eine andere App
  diktierst — sie nimmt nie den Fokus.
- **Verlauf** aller Diktate zum Kopieren, Bearbeiten und Sichern, mit
  automatischem Aufräumen (z. B. nach 2 Tagen), damit sich nichts ansammelt.
- **Dateien transkribieren:** Audiodatei ins Fenster ziehen, Text kommt.
- **Läuft im Hintergrund** mit Symbol in der Menüleiste bzw. im Infobereich, auf
  Wunsch ab der Anmeldung. Ton bei Start und Stopp.
- **25 Sprachen**, automatisch erkannt.
- **Hell, dunkel, mono** — sieht auf allen drei Systemen gleich aus.

## So sieht es aus

| Live beim Diktieren | Push-to-Talk mit fester Ziel-App |
| --- | --- |
| ![Aufnahme läuft, Live-Transkript](docs/bilder/live.png) | ![Push-to-Talk-Einstellungen](docs/bilder/push-to-talk.png) |
| **Modell wählen** | **Einstellungen** |
| ![Modellwahl mit Genauigkeit und Tempo](docs/bilder/modelle.png) | ![Einstellungen: Modelle](docs/bilder/einstellungen.png) |
| **Hell** | **Erster Start** |
| ![Tonfeder hell](docs/bilder/tonfeder-light.png) | ![Modell einmal laden](docs/bilder/start.png) |

## Gespräche mitschreiben

Für Calls und Meetings schreibt Tonfeder ein Live-Transkript: dein Mikrofon
als „Ich“, der Systemton als „Andere“ — angezeigt als Chat mit Zeitstempeln.
Alles läuft lokal, gespeichert wird nur Text, nie Audio. Bitte informiere alle
Teilnehmenden, dass mitgeschrieben wird. Auf dem Mac braucht der Systemton
macOS 14.2 oder neuer; davor schreibt Tonfeder nur dein Mikrofon mit.

### Tonquellen wählen

Wähle unter **Mitschreiben** den Rechnerton deiner Gesprächs-App. Windows
und macOS erfassen in der Voreinstellung alle Ausgänge, Linux den
PipeWire-Standardausgang. Nutzt der Anruf ein anderes Gerät, wähle das
Headset direkt. Für eine einzelne App starte dort die Wiedergabe und klicke
auf **Aktualisieren**. Schalte für ein Webinar dein Mikrofon aus oder für
eine Sprachnotiz den Rechnerton.

Prüfe während des Anrufs beide Pegel. Bei fehlendem Systemton kannst du
pausieren, den Ausgang ändern und dieselbe Mitschrift fortsetzen. Eine
stille Gegenstelle allein ist kein Gerätefehler. Bereits verpasste Worte
lassen sich aus dem gespeicherten Text nicht wiederherstellen.

Der gemeinsame Verlauf durchsucht Diktate, Gespräche und ältere Mitschriften.
Neue Mitschriften verwenden den Gesprächsspeicher, seine Aufbewahrungsfrist
und bei aktiviertem MCP dessen Lesezugriff. Der Export bietet TXT, Markdown
und SRT. Diktate ohne Abschnittszeiten erhalten einen SRT-Eintrag.

## Gespräche für KI-Assistenten (MCP)

Solange Tonfeder läuft, stellt es deine Gespräche über einen lokalen
MCP-Server bereit: `http://127.0.0.1:29813/mcp`, nur auf diesem Rechner und nur
mit Token. Claude Code, Claude Desktop und andere Clients können damit
Gespräche auflisten, durchsuchen und lesen — nur lesen. Unter
**Einstellungen → Daten → MCP-Server** kopierst du den fertigen Befehl für
Claude Code, erzeugst ein neues Token oder schaltest den Server ab.

## Modelle

Tonfeder nutzt ein einziges Modell: **Phonon-2.5** von Fermion Research, auf
Basis von NVIDIA Parakeet TDT 0.6B. Es erkennt die Sprache selbst, in 25
Sprachen. Das Modell wird beim ersten Gebrauch einmalig geladen — nie
mitgeliefert — aus dem eigenen Spiegel:
[huggingface.co/patimweb/phonon-2.5](https://huggingface.co/patimweb/phonon-2.5).
Danach braucht Tonfeder kein Internet mehr.

- **macOS:** die CoreML-Fassung rechnet auf der Neural Engine (~346 MB).
- **Windows und Linux:** dieselben Gewichte als int8-ONNX-Modell über
  [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) auf der CPU (~670 MB).

## Im Vergleich

| | Tonfeder | Diktierfunktion des Systems | Cloud-Diktat / Meeting-Tools | Diktierknopf einzelner Apps |
| --- | --- | --- | --- | --- |
| funktioniert in jeder App | ✓ | teilweise | – | nur in dieser App |
| Audio bleibt auf dem Gerät | ✓ | je nach System | – | meist nicht |
| ohne Konto und Abo | ✓ | ✓ | – | unterschiedlich |
| Push-to-Talk mit eigener Taste/Maustaste | ✓ | – | – | – |
| feste Ziel-App | ✓ | – | – | – |
| ein lokales Modell, 25 Sprachen | ✓ | – | – | – |
| macOS, Windows, Linux gleich | ✓ | – | ✓ | – |

## Installation

Alle Pakete: **[Releases](https://github.com/patimweb-labs/tonfeder/releases/latest)**.

- **macOS** (Apple Silicon): `Tonfeder-…-macOS-arm64.dmg` öffnen, Tonfeder in
  „Programme“ ziehen. Die App ist nicht notarisiert — beim ersten Start
  **Rechtsklick › Öffnen**. Für Push-to-Talk fragt macOS nach den
  Bedienungshilfen, fürs Mikrofon nach dem Mikrofonzugriff.
- **Windows** (x64): `Tonfeder-…-Windows-x64-Setup.exe` ausführen. Der Installer
  ist nicht signiert — bei der SmartScreen-Meldung **Weitere Informationen ›
  Trotzdem ausführen**. **Portabel ohne Installation:**
  `Tonfeder-…-Windows-x64-portable.zip` entpacken und `Tonfeder.exe` starten —
  Einstellungen, Verlauf und Modelle bleiben im Ordner `Daten` daneben (z. B. auf
  einem USB-Stick). Gesteuert über die beiliegende `portable.txt`.
  **MSI** (`Tonfeder-…-Windows-x64.msi`, je Benutzer, still mit `/qn`) für die
  Softwareverteilung, z. B. Intune.
- **Linux** (x86_64): **Flatpak** — `flatpak install --user Tonfeder-…-x86_64.flatpak`.
  Alternativ `Tonfeder-…-x86_64.AppImage` (ausführbar machen, starten) oder
  `.deb` (`sudo apt install ./Tonfeder-…-x86_64.deb`). Push-to-Talk über die
  globale Taste des Desktops (KDE Plasma ≥ 6.2, GNOME ≥ 48) oder ein eigenes
  Tastenkürzel auf `tonfeder --toggle`. Zum Einfügen in andere Apps braucht
  Tonfeder unter Wayland Schreibzugriff auf `/dev/uinput` oder `ydotool` mit
  laufendem `ydotoold`, unter X11 `xdotool`.

### Aktualisierung

Tonfeder aktualisiert sich selbst (Einstellungen › Allgemein › Aktualisierung):
alle sechs Stunden fragt es bei GitHub, lädt das Paket für diese Installation,
prüft es gegen `SHA256SUMS`, testet die neue Fassung (`--selbsttest`), tauscht
sie ein und startet neu — automatisch nur, wenn gerade nichts aufgenommen wird.
Startet die neue Fassung nicht, holt der nächste Start die alte zurück. Selbst
tauschen können die macOS-App, das MSI je Benutzer, das portable ZIP und das
AppImage. Setup (für alle Benutzer), `.deb` und Flatpak aktualisiert ihr
Installationsprogramm bzw. die Paketverwaltung; Tonfeder zeigt dann nur, dass es
eine neue Fassung gibt. Einstellungen, Verlauf, Gespräche und Modelle bleiben
unberührt.

## Daten und Datenschutz

- Die Spracherkennung läuft **ausschließlich lokal**. Audio und Text verlassen
  das Gerät nie.
- Einziger Netzzugriff: der einmalige Download eines Modells von Hugging Face,
  danach mit Prüfsumme bzw. Größe kontrolliert.
- Verlauf, Aufnahmen und Einstellungen liegen nur auf deinem Rechner und werden
  auf Wunsch automatisch aufgeräumt.
- Das Protokoll enthält Zeiten und Fehler, nie diktierten Text.

## Entwicklung

Bei schmalen Fenstern wandert die Navigation an den unteren Rand. Die
Vorschautests prüfen zentrale Aktionen bis hinunter zu 320 × 480 Punkten.
`cargo test -p tonfeder-fenster --test vorschau kompakt` schreibt Bilder
für Telefon, Tablet und Querformat nach `target/vorschau/`. Die Tests
simulieren Fenstergrößen auf dem Desktop.

Unter Linux prüft `bash Scripts/test-gespraech-linux.sh` mit PipeWire,
WirePlumber, D-Bus und Python 3, ob zwei unterschiedliche Testtöne in den
richtigen Spuren ankommen. Der Test verwendet virtuelle Geräte. Für einen
Gerätetest mit laufender Wiedergabe und Standardmikrofon setze
`TONFEDER_TEST_MIKRO` auf eine leere Zeichenkette und führe
`cargo test -p tonfeder-kern --test gespraech_ton -- --ignored` aus.

Eine Rust/egui-App für alle drei Systeme, aufgebaut nach derselben Vorlage wie
[mcp-quiver](https://github.com/patimweb-labs/mcp-quiver): Datenmodell als einzige
Wahrheit, Design-Tokens statt Farben im Code, Oberflächentests mit Vorschaubildern.
Struktur, Regeln und Befehle: [AGENTS.md](AGENTS.md).

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
Scripts/bundle-macos.sh          # build/Tonfeder.app
```

## Lizenz und Dank

Tonfeder steht unter der MIT-Lizenz. Danke an: Fermion Research (Phonon), NVIDIA
(Parakeet, das Grundmodell), das [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)-Projekt,
Inter Tight (OFL) und Lucide (ISC). Die Modellgewichte stehen unter CC-BY-4.0 —
siehe [NOTICE](NOTICE).
