# Multicorder for Linux

Multicorder routes every input – cameras, microphones, screens, windows, system audio and guests
who join by link in their browser – into outputs: files, a live stream and a virtual camera for
video calls. Sources and outputs are nodes on a canvas, connected by cables. One record, pause and
stop button drives all outputs in sync.

This is the Linux version of the Mac app, which is the reference for how everything behaves. It
is written in Rust on GStreamer, wgpu and egui.

Free software under the GNU General Public License, version 3 or later – see [License](#license).

## What it does

- **Canvas:** drag sources from the library and connect them to outputs with cables. Every node
  shows a live preview and levels. Re-plug cables, switch sources and effects on and off with
  the power button on the node, rearrange the whole graph along its cables with one click (undo
  with Ctrl+Z).
- **Sources:** cameras, microphones, screens, single windows, system audio, a test picture and a
  test tone for setting up and checking sync. A source switched off on its node is not run at
  all – no capture, no computing power, the camera is free for other programs – while its cables
  and its place in the arrangements stay. A recording names the sources that are off when it
  starts.
- **Outputs:**
  - *File:* H.264 or HEVC with AAC or PCM, as MP4, MOV, M4A or WAV; landscape 16:9 or portrait
    9:16. Sound as a mix, as separate tracks per input, or both. Recordings go into a folder you
    choose – the first recording asks for it, *File › Choose Recordings Folder …* changes it –
    and every project gets its own folder inside. An output can record into a folder of its own.
    An output you forgot can still be added or wired up while recording: it joins the take with
    a file of its own that starts right then, and "Cut Now" puts that file where it joined, in
    sync with the others. An output that gets a picture after its sound (or the other way
    round) goes on in a new file, and one deleted during a take keeps its file with the take.
  - *Livestream:* Twitch, YouTube or your own RTMP(S) server. Reconnects by itself; if the upload
    is too slow, pictures are dropped instead of falling behind, the sound keeps running.
  - *Virtual camera:* the program picture as a camera in other apps – and its sound as a
    microphone, *Multicorder Microphone*, for the meeting app that takes the camera. While a
    program listens to the microphone, the camera holds its pictures back until their sound is
    there, so both arrive together. The live panel shows a virtual camera's picture mirrored,
    like your own picture in Meet, Zoom or Teams; the meeting gets it the right way round. A
    button next to the output's tabs turns that off and on.
- **Compositing:** a node that arranges pictures and mixes sound like an output, but writes
  nothing itself – combine once, use several times. Right-click it (or use the inspector) to
  send it to a recording, a livestream or the virtual camera; "Add Recording" in its footer does
  the most common one in a click. It has its own tab in the live panel, scenes and Smart Cut.
- **Live panel:** program monitor in which layers are moved and scaled directly; arrangements
  (full screen, side by side, picture in picture, grid, presentation) with animated changes;
  saved scenes; crop, corners, spacing, background. Fill or fit per picture – windows keep their
  shape and follow when they are resized. The eye hides a picture and brings it back where it
  was.
- **Snapshots:** the camera button in the live panel and in the program window, *Recording › Take
  Snapshot* (Ctrl+Alt+S) and Ctrl+Alt+Shift+S from any app save the program picture as a PNG
  next to the recordings – `<output> <date time>.png` in the project's folder, or in the
  output's own – while recording, too.
- **Mixer:** fader, mute, solo, pan and levels per input, master, monitoring on headphones.
- **Check Sync:** optional, never needed to record – in the Recording menu and in the inspector
  of a camera or microphone. Your screens turn dark and flash white six times while the
  speakers click; the camera sees the light on your face, the microphone hears the
  click, and Multicorder says how far the two are apart. One click sets the microphone's audio
  delay (−400 to +500 ms; a negative one moves its sound earlier) and remembers it for that
  microphone. What it can and cannot know on Linux is [below](#things-that-work-differently-on-linux).
- **Effects:** background blur or replacement (person segmentation on this machine), mirror,
  filter looks, logo, text; *Clear Voice* (noise removal, rumble filter, levelling) with its delay
  compensated, so recordings stay in sync.
- **Guests by link:** a guest opens a link in the browser – no app – and joins with camera,
  microphone and optionally a shared screen (WebRTC, direct and encrypted). They get their own
  mix without their own voice, and their own arranged picture. "Bring … into the Picture" (in
  the guest's tab of the live panel or the node's right-click menu) makes a compositing of what
  the guest sees and hears plus the guest – a conversation to arrange, cut by who speaks, and
  record or stream – and leaves what goes back to the guest as it is.
- **Smart Cut:** outputs arrange themselves by which window is being worked in and by who
  speaks; the same is logged while recording and turned into a rough cut in the editor. Two
  templates follow the conversation instead of the window: *Only Whoever Speaks* and *Whoever
  Speaks Big, Everyone Else Small*. For several people in one room, give each camera the
  microphone of the person in it (in the camera's inspector, or for all cameras of an output in
  the live panel's Smart Cut section, with a level meter per microphone): every microphone hears
  the others too, so Multicorder follows the voice that leads – smoothed levels, and another
  voice only takes over when it is 6 dB louder. Cameras without a microphone of their own behave
  as before, guests speak by their own sound. The rough cut in the editor cuts by speaker when
  each camera was recorded into a file of its own.
- **Editor:** takes land on a timeline with video and audio tracks, scenes, transitions, titles
  and effects; captions from speech (whisper.cpp, on this machine); undo for everything.
  *Normalize Audio …* (Edit menu, the menus of clips and audio tracks, the inspector) brings the
  selected sound clips, or all of them, to one loudness (LUFS) or one peak (dBFS) – each clip on
  its own, or all together with their balance kept – in one undo step. A clip's volume goes up to
  +24 dB.
- **Render the edit:** *Render Edit …* (Ctrl+E) writes H.264 or HEVC in 720p to 4K, or sound only
  as AAC or WAV, with loudness normalisation for podcasts (−16 LUFS) and streaming (−14 LUFS) and
  an SRT file for captions. The Export tab lists all files of the project, recordings and
  exports.
- **Projects:** *File › New Project …* asks for a name and starts clean – an empty edit, no take
  waiting to be cut – with a folder of its own for its recordings; a name whose folder holds
  recordings already gets a number ("Interview 2"). The templates on an empty canvas only build
  the setup: the project's name and edit stay.
- **Compact mode:** a small floating control, a tray symbol, and global shortcuts that work while
  another app is in front.
- **Robust:** files are written in fragments of five seconds, so a crash costs the last seconds
  at most and what is on disk plays in any player. Devices reconnect after being unplugged. The
  machine is kept awake while recording.
- English and German.

## Requirements

A Wayland desktop with PipeWire and xdg-desktop-portal (any current GNOME, KDE Plasma, Hyprland,
Sway …), a graphics card with Vulkan, and GStreamer 1.22 or newer with its usual plugin sets.
Developed and tested on Arch Linux (Hyprland, GStreamer 1.28, PipeWire 1.6, Intel graphics).

Without Vulkan the app draws with OpenGL, which needs XWayland (it switches to it by itself).
Under X11 everything works except capturing screens and windows.

## Installing

Three ways: a Flatpak that installs on any distribution, a coding agent that builds it for
you, or the same by hand.

### As a Flatpak

One file, any distribution that has Flatpak:

```sh
flatpak install --user multicorder.flatpak        # the file from the latest release
flatpak run com.syborgstudios.multicorder
```

The bundle is on the [releases page](https://github.com/SyborgStudios/multicorder-linux/releases/latest).
Build it yourself with `tools/build-flatpak.sh` (needs `flatpak` and `flatpak-builder`; writes
`dist/multicorder.flatpak`).

It runs in Flatpak's sandbox on the freedesktop runtime, which brings GStreamer, x264 and the
graphics card's encoder with it – nothing else to install: on a machine that never had the
runtime, installing the bundle fetches it from Flathub. Tried inside the sandbox, on one
machine (`tools/flatpak-test.sh` does most of it again for every release): the selftest;
recording two files at once into a folder chosen in the desktop's dialog, pausing, cutting and
exporting test signals; snapshots; Save As, Open and Import; a screen through the share dialog;
the virtual camera and microphone as PipeWire nodes; microphones and the panel icon come up.
Not tried there yet: a window through the share dialog, a camera's picture, guests, a
livestream, the keyring. The virtual camera for programs that do not use PipeWire (the
v4l2loopback kernel module) cannot be set up from inside a sandbox.

The sandbox is not a tight one, because a recording program needs the hardware. What the bundle
may reach, by its manifest (`packaging/flatpak`): every device your user may open (the graphics
card, and cameras that are plain V4L2 devices); PipeWire and PulseAudio directly, for
microphones, cameras and its own virtual camera and microphone – which also means it could
take what other programs play or show without a question from the desktop; the network (a
livestream, guests, the model for the captions); your Videos folder, and other folders only
when you choose them in a dialog; and the desktop's keyring for its stream keys, a service
that does not keep one program's secrets from another that may talk to it. It may not read
the rest of your home folder, and it owns no name on the session bus: the icon in the panel
answers under the program's own connection.

### With an AI coding agent

The repository carries a skill for coding agents, [`.claude/skills/install-multicorder`](.claude/skills/install-multicorder/SKILL.md).
It tells the agent how to install Multicorder on whatever distribution it finds itself on: look
at what the system has, get the right packages (showing you the command first – anything that
needs your password you run yourself), build, install, and prove the result with the selftest.
With [Claude Code](https://claude.com/claude-code):

```sh
git clone https://github.com/SyborgStudios/multicorder-linux.git
cd multicorder-linux
claude "install Multicorder"
```

The same skill updates and removes it (“update Multicorder”, “uninstall Multicorder”) and knows
what to look at when something does not work afterwards (“screen capture does nothing”, “Zoom
does not see the virtual camera”). Other agents that use skills can take the same folder; any
agent can simply be told to follow `.claude/skills/install-multicorder/SKILL.md`.

### By hand

```sh
tools/check-system.sh        # what is there and what is missing – changes nothing
tools/install-deps.sh        # prints the package command for your distribution (--run runs it)
cargo build --release        # about ten minutes on a four-core laptop the first time
./target/release/multicorder --selftest
PREFIX="$HOME/.local" ./tools/install.sh     # for you alone – or: sudo ./tools/install.sh
```

`tools/install-deps.sh` knows Arch, Debian and Ubuntu, Fedora, openSUSE and what derives from
them; on anything else it lists what is needed by what it is. `--optional` adds what is not
strictly needed: x264, the kernel module for the virtual camera, and so on. The build needs
Rust 1.96 or newer, which Debian and Ubuntu do not ship – the script gets it through `rustup`
there.

How far each distribution was tried:

| | |
|---|---|
| Arch Linux and derivatives | installed, built and run on a real machine, with everything in [docs/verification.md](docs/verification.md) |
| Debian 13, Ubuntu 24.04 and 26.04, Fedora 45, openSUSE Tumbleweed | in a container on that machine, with the distribution's own drivers on its Intel graphics: the script installed the packages, the build ran through, the selftest recorded in sync with no picture dropped, install and removal worked. What needs a desktop session – cameras, the share dialog, the window itself – was not tried there |
| Debian 12 | the same, with a catch: its Vulkan driver (Mesa 22.3) managed only about 24 of 30 pictures a second at 1080p. With OpenGL – `WGPU_BACKEND=gl multicorder` – it kept up. The selftest says so when it happens |
| Everything else | not tried – `tools/check-system.sh` tells what is missing |

The names package by package, what differs between distributions (Rust, H.264 encoders) and
what to do on immutable systems or NixOS are in the skill's
[notes on distributions](.claude/skills/install-multicorder/references/distros.md); build errors
and problems after installing in its [troubleshooting list](.claude/skills/install-multicorder/references/troubleshooting.md).
If a package name is wrong on your system, please open an issue.

`multicorder --selftest` records six seconds of test signals and measures picture against sound;
it also says which GStreamer plugins are missing, as does a notice when the app starts.
`multicorder --selftest-sync` runs "Check Sync" on test picture and test tone, without a window
or a sound; it has to come out at 0 ms.

### More

```sh
cargo test --lib --bins --tests                 # model, engine and app tests (plain "cargo test"
                                                # also builds every trial program again: 10 GB)
cargo build --release --no-default-features    # without captions (needs no CMake)
./tools/install.sh --uninstall                  # remove again (same PREFIX as when installing)
```

`packaging/arch/PKGBUILD` is the start of an Arch package (`makepkg -si` in that folder builds
from this repository's main branch).

## Things that work differently on Linux

**Screens and windows.** Under Wayland a program can neither list screens and windows nor capture
one by itself. The library therefore has one entry *Screen …* and one *Window …*; adding one opens
the desktop's own picker. The choice is remembered per node (a restore token in
`~/.local/state/multicorder`), so reopening a project brings the same screen back without asking.
*Choose Another …* in the inspector asks again. If you stop the sharing from the desktop's
indicator, Multicorder does not start it again by itself. Two things particular to Hyprland: its
picker stays open if you delete the node while it is showing (dismiss it with Esc), and when a
captured window is closed its last picture stays, because the portal does not report the end –
choose another window.

**Virtual camera.** Programs that take cameras from PipeWire (Firefox, OBS, GNOME apps) see
*Multicorder Camera* without any setup. For everything else (Zoom, Teams, Chrome) Linux needs the
kernel module v4l2loopback: install it (`v4l2loopback-dkms` on Arch and Debian) and press *Set Up
for All Programs* in the inspector of the virtual camera node – the desktop asks for administrator
rights – or load it yourself:

```sh
sudo modprobe v4l2loopback devices=1 video_nr=42 'card_label=Multicorder Camera' exclusive_caps=1
```

**Virtual microphone.** The Mac needs a driver for it that is installed separately. Linux needs
nothing: PipeWire lets a program offer a microphone, so *Multicorder Microphone* is there
whenever a project has a virtual camera output, for programs that use PipeWire and for programs
that use the PulseAudio protocol (browsers, Zoom, Teams). It carries that output's mix – what is
plugged into the virtual camera node's sound input – and is gone when Multicorder quits. It has
the lowest priority, so it does not take the default microphone's place while there is another
one, and *Offer Sound as Microphone* in the camera's inspector switches it off. Meeting apps take picture and sound from two devices and
play both as they arrive, and the sound comes 0.17 s after the picture (the mixer's latency):
so while a program is recording from the microphone, the camera shows every picture that much
later; while none is (the meeting app uses a real microphone), pictures go out at once. Whether
somebody listens is asked from the sound server twice a second, through the PulseAudio
protocol; where that is not there, the pictures are held back whenever the microphone is
offered. Keep the meeting's own sound (system audio) out of that output, or the others hear
themselves; for music, switch off noise suppression in the meeting app.

**File dialogs** – choosing the recordings folder, opening and saving a project, importing
media – are the desktop's own, asked for through its portal. While one is open, Multicorder's
window says so and waits; "Cancel" there stops the waiting if the dialog got lost behind
something. A bare compositor may have no file dialog at all (it comes with a portal backend such
as `xdg-desktop-portal-gtk` or `-kde`): Multicorder then says so, and recordings go to
`Videos/Multicorder` so that recording does not depend on it.

**Global shortcuts** go through the desktop's GlobalShortcuts portal, which only serves installed
programs: the desktop entry has to be there (`tools/install.sh`). KDE and GNOME then ask you to
confirm the keys (Ctrl+Alt+Shift+R record/stop, +P pause, +S snapshot, +1–5 arrangement). Hyprland wants them
bound in its configuration to the names `hyprctl globalshortcuts` lists:

```
com.syborgstudios.multicorder:record-stop   :pause   :snapshot   :layout-1 … :layout-5
```

with its `global` dispatcher – `bind = CTRL ALT SHIFT, R, global, com.syborgstudios.multicorder:record-stop`
in a hyprlang configuration, `hl.bind("CTRL + ALT + SHIFT + R", hl.dsp.global("com.syborgstudios.multicorder:record-stop"))`
in a Lua one.

**Windows that stay on top.** Wayland gives programs no say in that. For the mini control
(“Multicorder – Mini Control”) and the floating program picture, use a window rule of your
compositor that floats and pins them; all of Multicorder's windows carry the app id
`com.syborgstudios.multicorder`.

**Stream keys** are kept in the desktop keyring (Secret Service: GNOME Keyring, KWallet,
KeePassXC), never in the project file. Without a keyring a key lasts until Multicorder quits.

**Smart Cut** needs to know which captured window you are working in. Wayland tells a program
neither that nor which window a capture shows, so Multicorder infers it: while you type or move
the mouse, the captured window that is changing is the one in use.

**Check Sync.** The Mac compares a camera and microphone with its own built-in pair, which
Apple keeps in sync. A Linux machine has no pair it could trust like that. So the flash counts
from the moment the desktop reports it on screen (Wayland's presentation feedback; under X11 a
usual value is assumed), and the click from the moment it was due at the sound output. Monitors
and speakers add delays of their own that nobody reports – a monitor 10–40 ms, speakers with
sound processing as much – and the result is off by their difference; the dialog says so. It
finds what matters (a Bluetooth microphone a tenth of a second late, a capture card's delay) and
is no judge of the last 20 ms. The clicks come from the sound card's own speakers where it has
some, as on a laptop – also while headphones are the default output – and from the default output
otherwise; `MULTICORDER_SYNC_SPEAKER` names another one. The dark screens are surfaces of
their own, one per screen; under X11 the main window flashes where it is instead.

**System audio** is captured from the monitor of an output device. It contains everything that
device plays – including Multicorder's own headphone monitoring, if that goes to the same device.

## Not there yet

- Hosting audio plug-ins and instruments (the Mac's music rack with Audio Units and VST3).
- ProRes recording and export.
- Capture of screens and windows under X11 (everything else works there).
- A list of screens and windows in the library, and Smart Cut knowing the focused window for
  certain: both need more than the portal offers (compositor-specific protocols).
- Pictures travel through system memory: screens are uploaded to the graphics card, the program
  picture is read back and converted for the encoder on the CPU. Recording a 1080p screen with
  camera and microphone takes about a third of a four-core laptop-class CPU. Converting on the
  graphics card and zero-copy capture (DMA-BUF) would cut that down.
- The graphics card's encoders (VA-API) do not write the colour description into the video
  stream. It is in the file (MP4, MOV) and the data is BT.709, which is what players assume for
  HD anyway.

How each feature was checked on Linux, with the numbers, is in [docs/verification.md](docs/verification.md).

## How it is built

```
crates/model     the project: nodes, cables, arrangements, scenes, mixer, edit timeline, Smart Cut
                 – no media code, tested on its own
crates/engine    media: one small GStreamer pipeline per source on a shared clock, pictures as GPU
                 textures in hubs, sound in timelines by sample position; compositor (wgpu) and
                 mixer in Rust; outputs fed through appsrc into encoders and muxers
  src/platform   the Linux desktop: portals, keyring, fonts, folders, the settings file
app              the interface (egui), sharing the engine's wgpu device so previews need no copy
packaging        desktop entry, icons, AppStream metadata, PKGBUILD
```

Why not one big GStreamer pipeline: cables can be re-plugged live without restarting anything,
every node has its own preview, a failing device stays a problem of its own source, and mixer,
timing and delay compensation work exactly as on the Mac.

Timing: everything runs on the monotonic system clock. Sound is written at the sample position of
its capture time on a common time axis, clock drift between devices is corrected inaudibly. All
files of a recording share one session, so start, pause and stop are the same instant for each.
An output draws at its frame rate by its own clock – unless it shows other outputs (the stream
of what the file records): then it draws when each of them has a new picture, so that every
picture arrives exactly once.

A file's pictures are ordered back from the graphics card by the output that drew them and
waited for by a writer thread of the file, so an output's pace does not hang on the graphics
card. The interface draws 30 times a second, not at the screen's rate: it shares the graphics
card with the outputs. `MULTICORDER_TIMING=1` prints how evenly each output draws, how long its
pictures wait for the graphics card, and how often the interface draws.

Headless trial runs of the engine live in `crates/engine/examples` (`record`, `formats`,
`multi_record`, `join_take`, `sources`, `compose`, `effects`, `voice`, `loopback`, `stream`,
`stream_key`, `chain`, `guest`, `vcam`, `vmic`, `edit_export`, `transcribe` …); `gpu_info` shows
what the graphics driver offers.
The app itself can be driven by a script for end-to-end checks and pictures of each state. A
script cannot answer the dialog for the recordings folder, so it is given one:

```sh
MULTICORDER_RECORDINGS=/tmp/takes multicorder --demo --script "wait 2; record; wait 3; stop; idle; cut; idle; export h264; idle; shot edit.png; quit"
```

Screen and window capture can be tried without anyone answering the share dialog, on a throwaway
desktop (a nested Hyprland with its own session bus and portal, whose picker is answered by a
script; it does not touch the real desktop's portal, and it draws on a screen of its own that
opens no window on yours):

```sh
tools/capture-sandbox.sh tools/capture-test.sh
```

File dialogs are tried there as well – every place of the app that opens one, the buttons
pressed where a pointer would press them, the dialogs answered by a script
(`tools/dialog-answers.py`), and once with the real GTK dialog, typed into:

```sh
tools/capture-sandbox.sh tools/dialog-test.sh
SANDBOX_DIALOGS=gtk tools/capture-sandbox.sh tools/dialog-gtk-test.sh
```

And a walk over the whole interface with the pointer – every kind of node, every menu entry,
the toolbar, the edit's tools – that asks only whether the program survives it:

```sh
tools/capture-sandbox.sh tools/tour-test.sh
```

What the live panel does with the pointer and the keyboard – snapshots, the mirrored preview of
a virtual camera, the eye, the microphone of a camera, the global shortcuts pressed through the
compositor – and who Smart Cut shows when somebody speaks: two stand-in cameras showing red and
blue, two stand-in microphones with a tone for a voice that the other microphone hears 12 dB
more quietly, checked down to the colour of the recorded and of the exported picture (needs
`pactl`, `gst-launch-1.0` and `ffmpeg`; nothing is heard):

```sh
tools/capture-sandbox.sh tools/live-panel-test.sh
tools/capture-sandbox.sh tools/voices-test.sh
```

Outputs that join a running take, "Normalize Audio …" and "New Project …": file outputs added,
wired up and deleted while a take runs, judged by what `ffprobe` finds in their files, by where
the test picture's flashes fall in them and by where "Cut Now" puts them; clips normalized by
loudness and by peak, each and all together, judged by `ffmpeg`'s own meters on the rendered
files; the question for a new project's name typed into, answered and dismissed (needs `ffmpeg`
and `ffprobe`; its last part opens the first camera and microphone for a few seconds):

```sh
tools/capture-sandbox.sh tools/workflow-test.sh
```

What a review of the whole code found before the repository went public, each part something
that went wrong before: cables set during a pause; an output whose picture is deleted, whose
resolution is changed or whose separate sound tracks change while it records (it goes on in a
new file); a disk that runs full under one file of a take; "Open …" during a take and over work
that is in no project file; keys typed behind a dialog; renaming a node; a stream key and the
server it was entered for (needs `ffprobe` and `unshare`):

```sh
tools/capture-sandbox.sh tools/review-test.sh
```

The Flatpak is tried there too, as it is installed: inside its own sandbox, where paths and
permissions are not those of a program started from the build folder, and with a home folder of
its own, so that your projects and settings are neither read nor written (it may run while your
Multicorder is open). The selftest; a first recording of two files at once into a folder that
is asked for and lies outside the sandbox; snapshots, also by the global shortcut; Save As, Open
and Import; a screen through the share dialog; the virtual camera and microphone seen from
outside; an output that joins a running take, "Normalize Audio" and a new project with its
folder (needs the bundle installed, `ffprobe`, `pw-cli` and `pactl`):

```sh
flatpak install --user dist/multicorder.flatpak
tools/capture-sandbox.sh tools/flatpak-test.sh
```

"Check Sync" runs there too, without a camera, a microphone or a sound in the room: the app's
screen flashes, a capture of that screen stands in for the camera, and the clicks go
to a silent output made for the test (needs `pactl`):

```sh
tools/capture-sandbox.sh tools/sync-test.sh
multicorder --selftest-sync-click --microphone NAME   # audible: the clicks alone, into a real microphone
```

## Environment variables

| Variable | Effect |
|---|---|
| `MULTICORDER_LANG=en\|de` | language of the interface (default: the desktop's) |
| `MULTICORDER_AUDIO=pulse\|pipewire\|auto` | how sound is captured and played |
| `MULTICORDER_H264_ENCODER`, `MULTICORDER_HEVC_ENCODER` | encoder to use, e.g. `x264enc` |
| `MULTICORDER_SOFTWARE_DECODE=1` | do not use the graphics card for decoding in the editor |
| `MULTICORDER_TEST_SCREEN=<PipeWire node>` | for tests: screen and window sources read this node instead of asking the desktop |
| `MULTICORDER_SYNC_SPEAKER=<output device>` | the output "Check Sync" plays its clicks on |
| `MULTICORDER_RECORDINGS=<folder>` | record and export into this folder and ask for none (scripts, trial runs) |
| `MULTICORDER_TIMING=1` | print how evenly outputs and interface draw (to stderr) |
| `MULTICORDER_GUEST_SERVER` | meeting point for guests (default `https://multicorder.net`) |
| `WGPU_BACKEND=vulkan\|gl`, `WGPU_POWER_PREF=low\|high` | graphics API and card |

If Multicorder ever ends by itself, what it said last is in `~/.local/state/multicorder/crash.log`
(in the Flatpak: `~/.var/app/com.syborgstudios.multicorder/.local/state/multicorder/`).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): how to try a change for real, and the agreement under
which contributions are accepted.

## License

Copyright © 2026 Simon Meyborg

Multicorder for Linux is free software: you can redistribute it and/or modify it under the terms
of the GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. It is distributed in the hope that it will
be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
FITNESS FOR A PARTICULAR PURPOSE. The full text is in [LICENSE](LICENSE).

What it contains that others wrote – a segmentation model, whisper.cpp, fonts, Rust crates – is
listed with its licences in [THIRD-PARTY.md](THIRD-PARTY.md).

Multicorder for macOS and Windows are separate products of Simon Meyborg (Syborg Studios) and
not covered by this license. "Multicorder" and its icon are marks of Simon Meyborg: the license
covers the code, not the name – a changed version that is passed on needs a name and an icon of
its own.
