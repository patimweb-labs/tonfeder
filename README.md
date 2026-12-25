<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/marke/logo-dark.svg">
    <img alt="Tonfeder" src="docs/marke/logo-light.svg" width="560">
  </picture>
</p>

<p align="center">
  <b>Hold a key, speak, let go — and the text is in any app.</b><br>
  One voice input for every program. Fully local, no account, no cloud.
</p>

> **Tonfeder was formerly called DictaFlow** — same app, new name. Settings,
> history and models are taken over automatically on first start.

<p align="center">
  <a href="https://github.com/patimweb-labs/tonfeder/releases/latest"><b>Download</b></a> ·
  macOS · Windows · Linux ·
  <a href="README.de.md">Deutsch</a>
</p>

<p align="center">
  <img src="docs/bilder/tonfeder-dark.png" alt="Tonfeder: finished dictation, text in the window, history on the left" width="860">
</p>

**Contents** ·
[Why Tonfeder](#why-tonfeder) ·
[What it does](#what-it-does) ·
[Screenshots](#screenshots) ·
[Models](#models) ·
[Compared](#compared) ·
[Installation](#installation) ·
[Data and privacy](#data-and-privacy) ·
[Development](#development)

## Why Tonfeder

Every program has its own dictation feature — or none at all. Teams, Outlook,
Slack, the browser, the terminal, the IDE: a different button everywhere, a
different quality, often an upload to some cloud. **Tonfeder replaces all of
that with a single voice input** that works the same everywhere: hold a key,
speak, let go — the text lands exactly where your cursor is.

The real gain is something else: **you think out loud instead of typing.** When
you write, you get stuck on phrasing, fix things mid-sentence and lose the
thread. Speaking is faster than any keyboard and closer to the thought — you say
what you mean, the way you mean it, and have it as text right away: an email, a
chat reply, a ticket, a note, a prompt for an AI, a command in the terminal.

And all of it **on your machine**. Recognition runs locally — on a Mac even on
the Neural Engine. No word leaves the device; there is no account, no
subscription and no word limit.

## What it does

- **Dictate into any app.** Push-to-talk with a key of your choice — a modifier
  such as right ⌘/⌥, any other key, or a mouse button (side buttons). The key is
  intercepted, so the app in front never sees it and keeps its focus.
- **Fixed target app.** Pick an app (e.g. Teams or the terminal) — every
  dictation goes there, even if something else is in front. Focus returns
  afterwards.
- **Type or paste.** Automatically the right thing: terminals get characters one
  by one, everything else via the clipboard — whose previous content is put back.
  Optionally presses Enter at the end, handy for commands and prompts.
- **Live transcript.** Watch the text appear while you speak; on release the
  whole take is recognized once more, cleanly.
- **Small overlay** at the bottom of the screen while you dictate into another
  app — it never takes focus.
- **History** of all dictations to copy, edit and save, with automatic cleanup
  (e.g. after 2 days) so nothing piles up.
- **Transcribe files:** drop an audio file into the window.
- **Transcribe conversations:** write a call or meeting as a chat — your
  microphone as "You", the system audio as "Others", with timestamps.
- **Runs in the background** with an icon in the menu bar / system tray,
  optionally from login. Sound on start and stop.
- **25 languages**, detected automatically.
- **Light, dark, mono** — looks the same on all three systems.

## Screenshots

| Live while dictating | Push-to-talk with a fixed target app |
| --- | --- |
| ![Recording, live transcript](docs/bilder/live.png) | ![Push-to-talk settings](docs/bilder/push-to-talk.png) |
| **Choosing a model** | **Settings** |
| ![Model picker with accuracy and speed](docs/bilder/modelle.png) | ![Settings: models](docs/bilder/einstellungen.png) |
| **Light** | **First start** |
| ![Tonfeder light](docs/bilder/tonfeder-light.png) | ![Download a model once](docs/bilder/start.png) |

The app is German-first; screenshots show the German interface.

## Transcribe conversations

For calls and meetings, Tonfeder writes a live transcript: your microphone is
"You", the system audio is "Others" — shown as a chat with timestamps.
Everything runs locally, and only text is saved, never audio. Please tell
everyone in the meeting that it is being transcribed. On macOS, system audio
needs macOS 14.2 or later; before that, only your microphone is transcribed.

## Recording sources

In **Mitschreiben**, choose the output used by your call. Windows and macOS
default to all outputs, Linux to the default PipeWire sink. Select the headset
directly if the call uses a separate output. For one app, start playing audio
in it and click **Aktualisieren**. Disable the microphone for a webinar or
computer audio for a voice note.

Check both meters during a call. Pause to switch outputs, then resume the same
transcript. Search covers dictations, conversations and older transcripts.
New transcripts use conversation storage, including its retention settings
and read access when MCP is enabled. Export to TXT, Markdown or SRT.
Dictations without segment timestamps produce a single subtitle.

## Conversations for AI assistants (MCP)

While Tonfeder runs, it serves your conversations through a local MCP server:
`http://127.0.0.1:29813/mcp`, reachable only from this computer and only with a
token. Claude Code, Claude Desktop and other clients can list, search and read
conversations — read-only. Under **Settings → Data → MCP server** you copy the
ready-made command for Claude Code, create a new token or switch the server off.

## Models

Tonfeder uses a single model: **Phonon-2.5** by Fermion Research, based on
NVIDIA Parakeet TDT 0.6B. It detects the language itself across 25 languages.
The model is downloaded once on first use — never bundled — from the project's
own mirror: [huggingface.co/patimweb/phonon-2.5](https://huggingface.co/patimweb/phonon-2.5).
After that Tonfeder needs no internet.

- **macOS:** the CoreML build runs on the Neural Engine (~346 MB).
- **Windows and Linux:** the same weights as an int8 ONNX model via
  [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) on the CPU (~670 MB).

## Compared

| | Tonfeder | OS dictation | Cloud dictation / meeting tools | Per-app dictation buttons |
| --- | --- | --- | --- | --- |
| works in every app | ✓ | partly | – | only in that app |
| audio stays on the device | ✓ | depends on OS | – | usually not |
| no account, no subscription | ✓ | ✓ | – | varies |
| push-to-talk with your own key/mouse button | ✓ | – | – | – |
| fixed target app | ✓ | – | – | – |
| one local model, 25 languages | ✓ | – | – | – |
| same on macOS, Windows, Linux | ✓ | – | ✓ | – |

## Installation

All packages: **[Releases](https://github.com/patimweb-labs/tonfeder/releases/latest)**.

- **macOS** (Apple Silicon): open `Tonfeder-…-macOS-arm64.dmg`, drag Tonfeder
  to Applications. The app is not notarized — on first start **right-click ›
  Open**. For push-to-talk macOS asks for Accessibility, for the microphone for
  microphone access.
- **Windows** (x64): run `Tonfeder-…-Windows-x64-Setup.exe`. The installer is
  not signed — on the SmartScreen notice choose **More info › Run anyway**.
  **Portable, no installation:** unzip `Tonfeder-…-Windows-x64-portable.zip` and
  start `Tonfeder.exe` — settings, history and models stay in the `Daten` folder
  next to it (e.g. on a USB stick). Controlled by the included `portable.txt`.
  **MSI** (`Tonfeder-…-Windows-x64.msi`, per user, silent with `/qn`) for
  software distribution such as Intune.
- **Linux** (x86_64): **Flatpak** — `flatpak install --user Tonfeder-…-x86_64.flatpak`.
  Alternatively `Tonfeder-…-x86_64.AppImage` (make executable, run) or the
  `.deb` (`sudo apt install ./Tonfeder-…-x86_64.deb`). Push-to-talk via the
  desktop's global shortcut (KDE Plasma ≥ 6.2, GNOME ≥ 48) or your own shortcut
  bound to `tonfeder --toggle`. To insert into other apps, Tonfeder
  needs write access to `/dev/uinput` or `ydotool` with a running `ydotoold`
  (Wayland), or `xdotool` (X11).

### Updates

Tonfeder updates itself (Settings › General › Updates): it checks GitHub every
six hours, downloads the package for this installation, verifies it against
`SHA256SUMS`, tests the new version (`--selbsttest`), swaps it in and restarts
— automatically only while nothing is being recorded. If the new version does
not start, the next start brings back the old one. Self-updating works for the
macOS app, the per-user MSI, the portable ZIP and the AppImage. The Setup
(all users), `.deb` and Flatpak are updated by their installer or package
manager; Tonfeder only shows that a new version exists. Settings, history,
conversations and models are never touched.

## Data and privacy

- Speech recognition runs **only locally**. Audio and text never leave the
  device.
- The only network access: the one-time model download from Hugging Face,
  verified by checksum or size afterwards.
- History, recordings and settings stay on your machine and are cleaned up
  automatically if you want.
- The log holds times and errors, never dictated text.

## Development

Narrow windows move navigation to the bottom. Preview tests check key
actions down to 320 × 480 points. Run
`cargo test -p tonfeder-fenster --test vorschau kompakt` to generate
phone, tablet and landscape previews in `target/vorschau/`. These tests
simulate window sizes on desktop.

On Linux, `bash Scripts/test-gespraech-linux.sh` uses PipeWire, WirePlumber,
D-Bus and Python 3 to verify that two test tones reach separate tracks
through virtual devices. To test hardware, play audio, set
`TONFEDER_TEST_MIKRO` to an empty string for the default microphone and run
`cargo test -p tonfeder-kern --test gespraech_ton -- --ignored`.

One Rust/egui app for all three systems, built on the same template as
[mcp-quiver](https://github.com/patimweb-labs/mcp-quiver): the data model as the
single source of truth, design tokens instead of colours in code, UI tests with
rendered previews. Structure, rules and commands: [AGENTS.md](AGENTS.md).

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
Scripts/bundle-macos.sh          # build/Tonfeder.app
```

## License and thanks

Tonfeder is MIT-licensed. Thanks to Fermion Research (Phonon), NVIDIA (Parakeet,
the base model), the [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) project,
Inter Tight (OFL) and Lucide (ISC). The model weights are CC-BY-4.0 — see
[NOTICE](NOTICE).
