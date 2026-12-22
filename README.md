# ScreenForge

[![Rust](https://img.shields.io/badge/Rust-100%25-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![License: BUSL-1.1](https://img.shields.io/badge/license-BUSL--1.1-blue.svg)](LICENSE)
[![Version](https://img.shields.io/github/v/tag/screenforgestudio/screenforge?sort=semver&label=Version&color=bd93f9)](https://github.com/screenforgestudio/screenforge/releases/latest)
[![Download for macOS](https://img.shields.io/badge/Download-macOS%20.dmg-bd93f9?logo=apple&logoColor=white)](https://dl.screenforge.studio/latest/ScreenForge.dmg)
[![CI](https://github.com/screenforgestudio/screenforge/actions/workflows/ci.yml/badge.svg)](https://github.com/screenforgestudio/screenforge/actions/workflows/ci.yml)
[![macOS 14+](https://img.shields.io/badge/macOS-14%2B%20Apple%20silicon-000?logo=apple&logoColor=white)](https://github.com/screenforgestudio/screenforge/releases/latest)
[![Linux](https://img.shields.io/badge/Linux-x86__64%20X11%20%7C%20Wayland-fcc624?logo=linux&logoColor=black)](https://github.com/screenforgestudio/screenforge/releases/latest)
[![Windows](https://img.shields.io/badge/Windows-10%2B%20x86__64-0078d4?logo=windows&logoColor=white)](https://dl.screenforge.studio/latest/ScreenForge-windows-x86_64-setup.exe)
[![Status](https://img.shields.io/badge/Status-beta-ffe16b)](docs/STATUS.md)

**Your AI screen editor. Just ask. It edits.**

ScreenForge is an AI video editor and screen recorder for macOS, Windows and Linux,
written in Rust. Record your screen, your camera or an iPhone, or drop in any MP4, MOV or M4V,
then tell the agent what you want: "cut the ums and the long pauses", "zoom on my clicks",
"get this under a minute", "add calm music and a mountain photo behind it". It edits the
project on the timeline while you watch, and everything it does can be changed or undone by
hand. Projects are saved as `.screenforge` packages.

![The ScreenForge agent editing a recording from one prompt: cuts, speed, music, an Unsplash wallpaper and narration](docs/demo-agent-editing.gif)

## AI features

- **Editing agent** (Agent page, ⌘L): ask in plain words, or *Auto edit* for a first cut. Claude
  edits through the same tools you use by hand: cuts, speed, splits, zooms, masks, camera
  layouts, audio clips, music and voice-overs, backgrounds (including Unsplash search), presets
  and every sidebar setting. It reads the transcript, finds typing, clicks and idle stretches in
  the input log, measures motion in the video itself (so imported and iPhone videos work too)
  and looks at frames to check what is on screen. A whole answer is one undo; editing by hand
  stops the agent and keeps your edit. Models: Sonnet 5.5 (default), Opus 5.5 or Haiku 5.5.
- **AI voice narration**: type a script and Kokoro-82M reads it into a voice-over take, on your
  computer (six voices, adjustable speed), or pick one of eight studio-quality ElevenLabs voices,
  read online and free for everyone. The agent can write and place narration too, and
  uses ElevenLabs (Eric) when asked for a more realistic voice.
- **Enhance a recorded voice-over** with ElevenLabs (free): *Clean up* takes out
  background noise, echo and hum, or *Re-voice* says it in a studio voice. Your timing,
  delivery and accent stay, captions stay in place, and the recording is kept to go back to.
- **My voice**: ElevenLabs clones your own voice from about a minute of voice-over you
  recorded (free, with your consent), so narration, the agent and Re-voice speak in your voice
  and accent. Delete it any time.
- **Automatic captions**: on-device Whisper transcription of the microphone and recorded
  voice-overs; narrated takes carry their exact words. Styled captions in preview and export,
  SRT and WebVTT export.
- **Camera smarts**: on-device face tracking keeps you centred; DaVinci Resolve style colour
  grading and `.cube` LUTs.
- **Use your own agent (MCP)**: `sf mcp` lets Claude Code, Codex, Cursor or any MCP client
  record the screen and edit projects with the same tools as the built-in agent, and see the
  result with `render_frame`. ScreenForge spends no tokens of its own. An open editor picks up
  the edits live. Set up from the toolbar's settings menu (AI agents → Add to Claude Code,
  Cursor or VS Code), the Claude Code plugin (`/plugin marketplace add
  screenforgestudio/screenforge-plugins`), or `claude mcp add screenforge -- screenforge-cli mcp`
  after a Homebrew install; see [docs/AGENTS.md](docs/AGENTS.md).
- **Details for publishing**: every export writes a title, a description (ending with the
  chapters) and tags beside the video (`Demo.details.txt`) and shows them to copy. With the agent
  on, Claude writes them from the transcript while the video renders; otherwise they come from
  the project name, the opening words and the chapter titles.

## Async video and Loom

- **Share links** (free, no sign-in) make ScreenForge an async video tool: Export uploads the video and lists
  the page link, the MP4, Markdown with the poster (GitHub, Notion) and an HTML embed, each with
  a copy button. Exporting again keeps the same link.
- **Import from Loom**: paste a `loom.com/share/…` link in the New project window (or run
  `sf import <link>`). The video is downloaded and becomes a project named after its Loom title.
  Public videos only ("anyone with the link"), and not ones whose owner turned downloads off.
  Loom's camera bubble is part of its picture, so it comes in with the screen.

Captions, on-device narration and face tracking run locally; the agent runs on Claude and the
ElevenLabs voices on ElevenLabs, both through the ScreenForge backend (see `site/privacy.html` for what is sent).

## Download

**[Download ScreenForge for macOS](https://dl.screenforge.studio/latest/ScreenForge.dmg)**
(Apple silicon, macOS 14 or later; signed and notarized). Open the DMG, drag ScreenForge to
Applications, and grant Screen Recording and Input Monitoring on first launch. What changed in each
version is in the [changelog](https://screenforge.studio/changelog/); the website is
[screenforge.studio](https://screenforge.studio).

**Linux (x86_64):** [.deb](https://dl.screenforge.studio/latest/screenforge_amd64.deb)
(`sudo apt install ./screenforge_amd64.deb`) or a portable
[.tar.gz](https://dl.screenforge.studio/latest/ScreenForge-linux-x86_64.tar.gz).
ffmpeg is included. Editing and exporting work everywhere; system audio and typing-caret zooms
are macOS-only.

ScreenForge needs glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40) and the
desktop's GTK 3, ALSA, PipeWire and X11 libraries. On Debian or Ubuntu:

```sh
sudo apt install libgtk-3-0t64 libasound2t64 libpipewire-0.3-0t64 libxtst6 libxkbcommon0
```

**Windows (x86_64):** [installer](https://dl.screenforge.studio/latest/ScreenForge-windows-x86_64-setup.exe)
(per-user, no admin rights; adds a Start menu entry and the `.screenforge` association) or a
portable [.zip](https://dl.screenforge.studio/latest/ScreenForge-windows-x86_64.zip).
Windows 10 version 2004 or later; ffmpeg is included. Recording uses the Desktop Duplication API (GDI as a fallback) and records the
cursor, clicks, keystrokes and system audio (WASAPI loopback) like the macOS build. The
download is signed by Smartloop Inc. via Azure Trusted Signing; if SmartScreen still asks, choose "More info" → "Run anyway".

**Homebrew (macOS and Linux):** `brew install screenforgestudio/tap/screenforge` installs the same builds
(the app into /Applications on a Mac, a `screenforge` command on Linux), and `brew upgrade`
picks up new releases a few hours after they are published. The tap moved from `zot24/tap` to
[screenforgestudio/homebrew-tap](https://github.com/screenforgestudio/homebrew-tap); Homebrew moves
existing installs over on its own, or run `brew uninstall --cask screenforge` and install again
with the command above.

Recording works on **X11 and Wayland** sessions. On Wayland (GNOME, KDE Plasma and other
desktops with an xdg-desktop-portal backend) the first recording asks you to pick a screen in
the system's "Share your screen" dialog; ScreenForge remembers the choice and only asks again
when you record on a different monitor. To record a window, pick it in the same dialog's
Window tab (Wayland does not let apps list other windows). The app's own windows run on
XWayland. On Wayland the cursor is recorded as part of the video and clicks and keystrokes
are not recorded, so automatic zooms and cursor effects are not available there yet.

If the dialog never appears or recording reports that no ScreenCast portal was found (common
after switching between desktops), restart the portal: `systemctl --user restart xdg-desktop-portal`.

**Pricing:** recording and editing are free, each computer gets 2 free exports and 50 free
AI agent credits (top-up packs work without a plan); after that, exporting needs a license.

- **Pro**, US$7.99/month: the AI agent with 400 credits a month (one credit is about US$0.01 of
  Claude usage) and unlimited export. Credit packs (500 / 1,250 / 2,500 for US$10 / 25 / 50)
  top it up and never expire.
- **Creator**, US$49 once: unlimited export for life, verified offline, no agent.

The license pays for the maintained, signed and notarized download, the CI that builds it, and
ongoing maintenance. The hosted agent needs Pro. See `backend/README.md` for how keys and credits
are issued.

> Status: beta. Records the screen (plus an optional webcam or a cabled iPhone/iPad),
> edits on a GPU-rendered timeline (cuts, speed, zooms that follow the cursor, smoothed cursor,
> backgrounds, masks, crop, device frames, camera layouts with face tracking and colour
> grading, captions, voice-overs and AI narration), edits for you with the agent, and exports
> MP4/HEVC/ProRes/GIF/WebM with mixed audio and background music. See `docs/STATUS.md` for what
> is missing.

## Layout

| crate | purpose |
|---|---|
| `crates/sf-project`  | `.screenforge` package model: superjson envelope, v4 schema, v3→v4 migration, recording metadata, input event logs |
| `crates/sf-engine`   | timeline (output↔source time), react-spring compatible springs, cursor smoothing, zoom camera, layout, auto zoom |
| `crates/sf-media`    | ffmpeg-driven decode (HLS fMP4 → RGBA) and encode (rawvideo → H.264/HEVC/ProRes/GIF/WebM + audio mix) |
| `crates/sf-render`   | wgpu compositor (WGSL): background, shadow, rounded screen, camera (Resolve style grade, 3D LUTs), cursor sprites |
| `crates/sf-session`  | an opened project: sources, caches, face tracking, per-frame `FrameDesc` |
| `crates/sf-agent`    | editing agent: Claude tool loop (timeline, cuts, speed, zooms, settings, activity, motion, frames) over a copy of the project |
| `crates/sf-tts`      | AI narration: on-device Kokoro-82M via ONNX Runtime, misaki pronunciation, word timings for captions; the ElevenLabs voices and their timing |
| `crates/sf-transcribe` | on-device captions: whisper.cpp with per-word timestamps |
| `crates/sf-catalog`  | local SQLite database: AI models and prices synced from the backend, free exports |
| `crates/sf-license`  | offline Ed25519 license keys that gate export |
| `crates/sf-vision`   | on-device face detection for the camera feed (SeetaFace cascade, model compiled in) |
| `crates/sf-export`   | headless export loop |
| `crates/sf-recording`| recorder (ScreenCaptureKit, webcam, iPhone/iPad, input events, cursor capture) writing the polyrecorder layout; video import |
| `apps/studio`        | egui desktop app (launcher, editor, agent panel, narration, export) |
| `apps/sf-cli`        | `sf record | sources | inspect | frame | export | transcribe | mcp …`; `sf mcp` is the MCP server for your own agent |

## Requirements

- macOS 14+ on Apple silicon, Rust stable. The app bundle ships its own ffmpeg; for
  `cargo run`, `ffmpeg` on PATH is used.
- Linux: Rust stable plus `pkg-config libgtk-3-dev libasound2-dev libxkbcommon-dev libx11-dev
  libxtst-dev libxi-dev libxcursor-dev libxrandr-dev libpipewire-0.3-dev libclang-dev` and
  `ffmpeg`; `scripts/bundle-linux.sh` builds the `.deb` and `.tar.gz`.
- Windows: Rust stable (MSVC), Visual Studio Build Tools with the C++ workload, CMake and LLVM
  (`winget install LLVM.LLVM`, then `LIBCLANG_PATH=C:\Program Files\LLVM\bin`; whisper.cpp's
  bindings need it) and `ffmpeg` on PATH or `SF_FFMPEG`; `scripts/bundle-windows.sh` (Git
  Bash) builds the `.zip` and, with Inno Setup installed (`winget install JRSoftware.InnoSetup`),
  the `-setup.exe`, both with a static ffmpeg from BtbN's builds.
- Built-in wallpapers and music live in `assets/` (generated by `scripts/gen-wallpapers.py`
  and `scripts/gen-music.py`); the desktop's own wallpapers appear as
  their own category: macOS on a Mac, the distribution's (e.g. Ubuntu) on Linux, Windows on
  Windows.
- To try camera layouts with a project that has no webcam channel, set
  `SF_DEBUG_CAMERA=/path/to/clip.mp4` (e.g. `ffmpeg -f lavfi -i testsrc=size=640x480:rate=30 -t 60 cam.mp4`).

## Try it

```sh
cargo run -p sf-cli -- inspect "My Recording.screenforge"
cargo run -p sf-cli -- frame   "…/My Recording.screenforge" --at-ms 12000 -o frame.png
cargo run -p sf-cli -- export  "…/My Recording.screenforge" -o out.mp4 --fps 60 --height 1080
cargo run -p studio -- "…/My Recording.screenforge"   # editor
cargo run -p studio                                      # recording picker
```

The app needs Screen Recording and Input Monitoring permissions (System Settings →
Privacy & Security) for the process that runs it (your terminal when using `cargo run`).

Editor shortcuts: Space play/pause · ←/→ frame · ⇧←/→ second · S split · ⌫ delete clip ·
⌘Z/⌘⇧Z undo/redo · ⌘L agent · ⌘S save · ⌘E export · ⌘+wheel zoom timeline.

## License

ScreenForge is source-available under the [Business Source License 1.1](LICENSE) (`BUSL-1.1`).

- You may read, modify, self-host and use it in production, including inside your company.
- You may not offer it to third parties as a hosted or embedded commercial product that competes with Smartloop's paid offerings.
- Each version converts to the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0) four years after it is published.

For a commercial license or questions, contact [hello@smartloop.ai](mailto:hello@smartloop.ai).

Releases up to 0.1.64 were published under Apache-2.0 and stay under it.

## Releasing

`scripts/setup-release.sh` stores notarization credentials once (verified with Apple). Then
`scripts/release.sh 0.1.0` builds, signs with the Developer ID in the keychain, notarizes,
staples, makes the DMG and creates the GitHub Release, all from this Mac. No App Store record is
involved (Developer ID distribution). `scripts/setup-release.sh --ci` additionally exports the
certificate and sets the secrets for `.github/workflows/release.yml`, if releases should run on
Actions instead. After publishing a build, the workflow pushes the new version and checksums to
the cask in [screenforgestudio/homebrew-tap](https://github.com/screenforgestudio/homebrew-tap)
(`scripts/bump-homebrew-tap.sh`), which needs the `HOMEBREW_TAP_TOKEN` secret: a fine-grained
personal access token limited to that repo with Contents read and write (the org does not allow
deploy keys). The tap also runs `brew bump` daily as a fallback.

## Third-party software in the app bundle

The app bundles statically linked `ffmpeg` and `ffprobe` binaries from
[ffmpeg.martin-riedl.de](https://ffmpeg.martin-riedl.de) (GPL builds of FFmpeg, run as separate
processes). FFmpeg is licensed under the GPL/LGPL; its source is available from ffmpeg.org.
`scripts/fetch-ffmpeg.sh` downloads them at bundle time.

It also carries the Kokoro-82M voice model and misaki's pronunciation dictionaries (Apache-2.0,
unmodified). `cargo run -p sf-tts --bin fetch-kokoro` downloads and checks them at bundle time,
from the addresses in `.cargo/config.toml`.
