# When something does not work

Contents: [installing packages](#installing-packages) · [building](#building) ·
[the selftest](#the-selftest) · [after installing](#after-installing) · [what to send along with a report](#what-to-send-along-with-a-report)

Start from `tools/check-system.sh` - most of what follows shows up there as a line.

## Installing packages

| What you see | What it means | What to do |
|---|---|---|
| pacman: `target not found` for every package, with `database file for 'core' does not exist` | no package lists yet (fresh install) | `sudo pacman -Syu --needed …`: the lists and the pending updates together (what `tools/install-deps.sh` prints). Never `-Sy` alone: packages from new lists on a system that is not updated is a partial upgrade, which Arch does not support |
| pacman: `rust and rustup are in conflict` | both provide cargo | keep the one that is there; with rustup: `rustup default stable` |
| apt: `Unable to locate package gstreamer1.0-…` | the `universe` component is off (Ubuntu), or the lists are stale | `sudo add-apt-repository universe`, `sudo apt-get update` |
| apt: `Unable to locate package rustup` | Debian 12 has no such package | the installer from rustup.rs (tell the user first) |
| dnf: `No match for argument: gstreamer1-plugin-openh264` | the Cisco OpenH264 repository is disabled | `sudo dnf config-manager setopt fedora-cisco-openh264.enabled=1` |
| `sudo: a password is required` | you cannot type it | hand the command to the user |

## Building

The first error is the cause; what follows it is usually fallout.

| What you see | What it means | What to do |
|---|---|---|
| `rustc 1.xx is not supported by the following package` / `requires rustc 1.96` | Rust too old | rustup (`rustup update stable`); check which `cargo` is first on `PATH` |
| `error: could not find Cargo.toml` | not in the repository | `cd` into the checkout |
| `The system library gstreamer-… required by crate gstreamer-…-sys was not found` or `Package … was not found in the pkg-config search path` | development files missing | the *GStreamer development files* row in `distros.md`; `gstreamer-webrtc-1.0` is in the "bad" set |
| `gstreamer-webrtc-1.0 >= 1.22` not satisfied | GStreamer too old | see "GStreamer older than 1.22" in `distros.md` |
| `failed to run custom build command for whisper-rs-sys` with `cmake` or a compiler in the message | CMake or the C++ compiler missing | install them; or build without captions: `cargo build --release --no-default-features` |
| the same, with a version manager's complaint (`mise ERROR No version is set for shim: cmake`, `asdf: No version is set`) | the `cmake` on `PATH` is a stand-in that has no version chosen | if the manager has one installed (`ls ~/.local/share/mise/installs/cmake/*/*/bin`), put that folder first on `PATH` for the build; lasting: `mise use -g cmake@VERSION`, or the distribution's package |
| the same, mentioning `libclang` or `bindgen` | the repository's `.cargo/config.toml` is not being read (it sets `WHISPER_DONT_GENERATE_BINDINGS=1`) | build from the repository's top folder |
| `linker 'cc' not found` | no C compiler | the *Compiler* row in `distros.md` |
| the build is killed, or `signal: 9` | out of memory | `cargo build --release -j 2`; close other programs |
| `No space left on device` | `target/` needs several gigabytes | free space, or `CARGO_TARGET_DIR=/somewhere/bigger` |
| `failed to download` / `spurious network error` | crates.io not reachable | network, proxy (`HTTPS_PROXY`); run it again - downloads resume |

## The selftest

| What you see | What it means | What to do |
|---|---|---|
| `Missing for recording: …` and it stops | no MP4 muxer, parser, H.264 or AAC encoder | install the plugin sets named (`distros.md` for the names); then `rm -rf ~/.cache/gstreamer-1.0` if GStreamer still does not see them |
| `Missing for capture / streaming / guests: …` | those features will not work, recording does | the same |
| `Graphics:` shows `llvmpipe` or `lavapipe` | no driver for the graphics card: drawing happens on the CPU | the Vulkan driver of the card (`distros.md`) |
| no graphics device at all, or a panic in `wgpu` | neither Vulkan nor OpenGL works | drivers; over SSH check that `/dev/dri` is readable (group `video` or `render`) |
| `H.264 encoder: x264enc` or `openh264enc` on a machine with Intel or AMD graphics | the hardware encoder is not usable | `gst-inspect-1.0 vah264enc`; the VA-API driver (`vainfo` lists `H264 … EncSlice`); on Fedora with AMD see `distros.md` |
| `Pictures: 141 of 180 – the machine does not keep up …` | drawing or reading back the picture takes longer than a 30th of a second: a busy machine, or an old graphics driver (seen with Mesa 22.3's Vulkan on Debian 12) | on an idle machine try `WGPU_BACKEND=gl multicorder --selftest`; if that keeps up, start the app the same way |
| `Median` lines far from 0 ms, or dropped frames | the machine was busy, or the encoder is too slow | run it again on an idle machine; if it stays: report it with the output |
| an encoder is named but the file cannot be read back | an old or odd encoder | try another: `MULTICORDER_H264_ENCODER=x264enc multicorder --selftest` |

## After installing

**`multicorder: command not found` in a terminal.** `~/.local/bin` is not on `PATH` (per-user
install). The launcher entry works regardless - it names the full path. For the terminal, add
the folder to `PATH` in the shell's profile.

**It is not in the launcher.** The desktop reads launcher entries from `~/.local/share/applications`
and the system's folders; an install into another `PREFIX` is not seen. Some launchers only
notice new entries after logging in again.

**It starts with a notice that plugins are missing.** The same check as the selftest's
`Missing for …`; see there.

**Adding a screen or window does nothing, or says "Nothing was chosen".** The desktop's share
dialog did not come up or was dismissed. `tools/check-system.sh --run` must show *desktop portal
with screen capture*. If not: `xdg-desktop-portal` plus the backend *of this desktop* have to be
installed (`-gnome`, `-kde`, `-wlr`, `-hyprland`, `-cosmic`) and running
(`systemctl --user status xdg-desktop-portal`). With several backends installed,
`~/.config/xdg-desktop-portal/portals.conf` decides which one answers. Under X11 screen capture
is not available at all.

**Global shortcuts do nothing.** They need three things: the launcher entry installed
(`tools/install.sh` - running from `target/` is not enough), a desktop whose portal offers them
(the check script says), and on Hyprland a binding in its configuration to the names
`hyprctl globalshortcuts` lists. The README shows the lines.

**The virtual camera is missing in Zoom, Teams or Chrome.** Those do not take cameras from
PipeWire. They need the kernel module v4l2loopback (optional packages in `distros.md`) and it
has to be loaded: *Set Up for All Programs* in the camera node's inspector, or
`sudo modprobe v4l2loopback devices=1 video_nr=42 'card_label=Multicorder Camera' exclusive_caps=1`.
After a kernel update the module must be rebuilt (DKMS does it if the kernel headers are
installed).

**"Multicorder Microphone" is missing in the meeting app, or silent.** It exists only while a
project with a virtual camera output is open and *Offer Sound as Microphone* is on in that
node's inspector; `pactl list short sources` then lists `multicorder-microphone`. It needs
PipeWire and GStreamer's PipeWire plugin (the check script names both). It carries the sound
plugged into the virtual camera node - with nothing plugged in, it is silent; with *Only While
Recording* on, it is silent until Record is pressed. Some meeting apps only read the list of
microphones when they start.

**Record does nothing but ask for a folder, or a script says "NOT recording".** Recordings go
into a folder the user chooses; there is no pre-set one. In the app: *File › Choose Recordings
Folder …*. For scripts and trial runs: `MULTICORDER_RECORDINGS=/some/folder`.

**"This desktop has no file dialog."** File dialogs come from a portal backend:
`xdg-desktop-portal-gtk`, `-kde` or `-gnome`, next to the one of the desktop (Hyprland's and
wlroots' own backends have none). Without one, recordings go to `Videos/Multicorder`; opening
and saving projects needs the backend installed.

**The program closes by itself.** Version 0.2.0 and the builds before it did so whenever a file
dialog was to open (Open, Save As, a folder, a logo, Import) - update. For anything else: its
last words are in `~/.local/state/multicorder/crash.log`; send that along.

**No sound from a microphone, or the wrong device.** `MULTICORDER_AUDIO=pipewire` or `=pulse`
switches how sound is captured; `pactl list short sources` shows what the system offers.

**Stream keys are forgotten when the program quits.** No keyring is running (Secret Service:
GNOME Keyring, KWallet, KeePassXC).

**Recording makes the machine slow.** Check that the hardware encoder is in use (selftest's
`H.264 encoder:` line). Without one, 1080p encoding on the CPU is heavy; 720p or 30 instead of
60 frames per second helps.

**GStreamer does not see plugins that were just installed.** Its registry cache is stale:
`rm -rf ~/.cache/gstreamer-1.0`.

## What to send along with a report

The output of `tools/check-system.sh` and of `multicorder --selftest`, the distribution and
desktop, and the graphics card. Issues: <https://github.com/SyborgStudios/multicorder-linux/issues>.
