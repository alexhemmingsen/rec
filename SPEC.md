# Rec: product spec

The decisions behind Rec, agreed before it was built. When the code and this
file disagree, fix one of them on purpose.

## What it is

A free, open-source (MIT) desktop app for people building with AI. Press a
shortcut, drag a box, the recording starts. Click Stop and the video's file
path is on your clipboard, ready to paste into Claude Code, Codex, Cursor or
any other agent. The agent reads the video with ffmpeg or any tool it likes.

## The recording flow

- Press the global shortcut. You choose it; the default is ⌃⇧5 (Ctrl+Shift+5
  on Windows and Linux). A crosshair overlay covers the screen.
- Drag a region on one screen. Esc, or a click without dragging, cancels.
- Recording starts the moment you let go. No countdown.
- The mouse pointer is visible. The only sound is your voice, while the
  microphone is on (below); otherwise the video's sound track is silent.
- A floating **■ Stop 0:12** pill sits just outside a corner of the region,
  so it isn't in the video. If the region fills the screen, the pill sits
  inside it and is still left out of the video. The pill is the only way to
  stop.
- Beside the pill, a pen button showing its keys, ⌘⇧D (Ctrl+Shift+D on
  Windows and Linux): click it or press the keys to draw on the region, and
  the lines are in the video. It turns red while on; again turns it off.
  Rec only claims those keys while recording.
- Each line fades a few seconds after you draw it (3 by default, 1–60 in
  Settings), or, if Settings say so, stays until you stop.
- To the right of the pill, a microphone button and a camera button, each
  crossed out while off. Click to turn either on or off at any point:
  - Microphone: your voice in the video, for a voiceover.
  - Camera: you, in a circle in the bottom-right corner of the region, in
    the video.
  Both stay as you left them for the next recording, so a voiceover starts
  with it. The system asks for permission the first time; if the
  microphone or camera can't be used, its button turns off and its tooltip
  says why.
- Stop saves `rec-YYYY-MM-DD-HH-MM-SS.mp4` (H.264, 30 fps, full Retina
  sharpness, no time limit; sound as mono 48 kHz AAC, or Opus on Linux
  without an AAC encoder) to Downloads or the folder chosen in Settings,
  and puts the **absolute path as plain text** on the clipboard.
- The pill then shows "✓ Path copied" briefly and disappears.
- Pressing the shortcut while selecting or recording does nothing.

## The app

- A normal desktop app with a window and a Dock/taskbar icon. Closing the
  window doesn't quit it (macOS: it stays in the Dock; Windows/Linux: it
  minimizes), so the shortcut keeps working.
- Three sections:
  - **Overview:** a how-to guide.
  - **Settings:** permissions (Screen Recording, Microphone, Camera),
    shortcut, annotations (disappear with delay or stay until Stop, and the
    delay), save folder, open at login, update check.
  - **History:** thumbnail, date, length; Copy path / Open / Show in folder /
    Delete; shown as "missing" when the file was moved; nothing is ever
    deleted automatically.
- **Onboarding**, with no account: welcome → Screen Recording permission →
  shortcut + "Open at login" (ticked by default) → ffmpeg check (a
  suggestion, skippable; "or use any tool you like") → practice recording.

## Principles

- Everything stays on your computer: no account, no cloud, no analytics, no
  crash reports. The only network call is an update check against GitHub
  Releases, and it can be turned off.
- Not in v1: editing or trimming, the computer's own sound, GIF, uploads.

## Tech and release

- Tauri 2 with the capture code in Rust: ScreenCaptureKit on macOS, Windows
  Graphics Capture on Windows, PipeWire on Linux. One codebase.
- Releases go macOS → Windows → Linux. v1 is macOS 14+ on Apple Silicon only.
  Wayland's limits get handled when Linux comes up.
- Signing: a free self-made certificate while building (it keeps the Screen
  Recording permission across updates), and an Apple Developer ID before the
  public launch: the owner's own, not a company's. Windows signing is decided
  at the Windows release.
- Name: **Rec**, bundle ID `com.alexhem.rec`. Downloads come from GitHub
  Releases. No App Store. The website, alexhem.com/rec, links to the newest
  release's `Rec-macOS.dmg`, so it never needs changing for a release.
