# Distributions

Contents: [what was verified](#what-was-verified) · [package names by family](#package-names-by-family)
· [what differs](#what-differs-between-distributions) · [any other distribution](#any-other-distribution)
· [special systems](#special-systems)

`tools/install-deps.sh` carries these names; this file is for when it does not fit, and for
explaining a choice to the user.

## What was verified

| | How |
|---|---|
| Arch Linux (and what derives from it) | installed, built and run on a real machine |
| Debian 13, Ubuntu 24.04 and 26.04, Fedora 45, openSUSE Tumbleweed | in a container on that machine (November 2026), with the distribution's own Mesa and VA-API drivers on its Intel graphics: `tools/install-deps.sh --run`, the build, the selftest (0 dropped, picture and sound within 1 ms), install and removal. **Nothing that needs a desktop session was tried there**: no cameras, no share dialog, no window. |
| Debian 12 | the same – and its Vulkan driver (Mesa 22.3) drew only about 24 of 30 pictures a second at 1080p, where OpenGL (`WGPU_BACKEND=gl`) drew all of them. |
| Everything else | not at all |

So the package lists are proven for those releases, and on anything else a well-founded
starting point – with `tools/check-system.sh` plus the selftest as the proof. If a name turns out wrong, find the
right one ([below](#any-other-distribution)) and tell the user, so that it can be corrected in
`tools/install-deps.sh`.

## Package names by family

| What | Arch | Debian / Ubuntu | Fedora | openSUSE |
|---|---|---|---|---|
| Compiler, make | `base-devel` | `build-essential` | `gcc gcc-c++ make` | `gcc gcc-c++ make` |
| CMake, pkg-config, git | `cmake` (pkgconf is in base-devel) `git` | `cmake pkg-config git` | `cmake pkgconf-pkg-config git-core` | `cmake pkgconf-pkg-config git-core` |
| GStreamer development files | in the packages below | `libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev` | `gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-bad-free-devel` | `gstreamer-devel gstreamer-plugins-base-devel gstreamer-plugins-bad-devel` |
| GStreamer and `gst-inspect-1.0` | `gstreamer` | `gstreamer1.0-tools` | `gstreamer1` | `gstreamer gstreamer-utils` |
| Plugin sets base, good, bad | `gst-plugins-base gst-plugins-good gst-plugins-bad` | `gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad` | `gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free` | `gstreamer-plugins-base gstreamer-plugins-good gstreamer-plugins-bad` |
| FFmpeg plugin (AAC, decoding in the editor) | `gst-libav` | `gstreamer1.0-libav` | `gstreamer1-plugin-libav` | `gstreamer-plugins-libav` |
| H.264 on the graphics card (VA-API) | `gst-plugin-va` | in `gstreamer1.0-plugins-bad`; Ubuntu 26.04: `gstreamer1.0-plugins-extra` | in `gstreamer1-plugins-bad-free` | in `gstreamer-plugins-bad` |
| H.264 on the CPU: x264 | `gst-plugins-ugly` | `gstreamer1.0-plugins-ugly` | RPM Fusion: `gstreamer1-plugins-ugly` | Packman: `gstreamer-plugins-ugly` |
| H.264 on the CPU: OpenH264 | in `gst-plugins-bad` | in `gstreamer1.0-plugins-bad` | `gstreamer1-plugin-openh264` | in `gstreamer-plugins-bad` |
| PipeWire plugin | `gst-plugin-pipewire` | `gstreamer1.0-pipewire` | `pipewire-gstreamer` | `gstreamer-plugin-pipewire` |
| libnice plugin (guests) | `libnice` | `gstreamer1.0-nice` | `libnice-gstreamer1` | `gstreamer-libnice` |
| TLS, portal, fonts, opening links | `glib-networking xdg-desktop-portal fontconfig xdg-utils` | the same names | the same names | the same names |
| Vulkan loader and drivers | `vulkan-icd-loader` and `vulkan-intel` or `vulkan-radeon` | `libvulkan1 mesa-vulkan-drivers` | `vulkan-loader mesa-vulkan-drivers` | `libvulkan1` and `libvulkan_intel` or `libvulkan_radeon` |
| VA-API driver (for the hardware encoder) | `intel-media-driver`; AMD: in `mesa` | `intel-media-va-driver` / `mesa-va-drivers` | `libva-intel-media-driver`; AMD with H.264: RPM Fusion `mesa-va-drivers-freeworld` | `intel-media-driver` / `Mesa-libva` |
| fdk-aac (optional, best AAC) | in `gst-plugins-bad` | `gstreamer1.0-fdkaac` (non-free / multiverse) | in `gstreamer1-plugins-bad-free` | in `gstreamer-plugins-bad` |
| Virtual camera for all programs (optional) | `v4l2loopback-dkms` | `v4l2loopback-dkms` | RPM Fusion: `akmod-v4l2loopback` | `v4l2loopback-kmp-default` |
| Portal backend of the desktop | `xdg-desktop-portal-gnome`, `-kde`, `-wlr`, `-hyprland`, `-cosmic` - usually installed with the desktop | | | |

`gstreamer1.0-pulseaudio` on Debian and Ubuntu is an empty transitional package; the PulseAudio
plugin is in `gstreamer1.0-plugins-good`.

## What differs between distributions

**Rust.** The build needs the version in `Cargo.toml` (`rust-version`, 1.96 when this was
written). Arch, Fedora 45 (1.98) and Tumbleweed (1.99) ship one that is new enough. Debian
(12: 1.63, 13: 1.85) and Ubuntu (24.04: 1.75, 26.04: 1.93) do not: use `rustup` there - a
package on Debian 13 and Ubuntu 24.04 and later (`apt install rustup`, then
`rustup default stable`), the installer from <https://rustup.rs> on Debian 12. On Arch the
packages `rust` and `rustup` exclude each other; if `rustup` is there, use it.

**GStreamer.** 1.22 is the oldest that builds (Debian 12 has exactly that; Ubuntu 24.04: 1.24,
Debian 13: 1.26, Ubuntu 26.04 and Fedora 45: 1.28). Development was on 1.28. One fault of the
older ones is known and worked around: up to 1.24 the graphics card's encoder does not pass
the pictures' timestamps on unchanged (1.22 renumbers them outright, which let the picture run
ahead of the sound); the program now puts the right times back. Say so if something else odd happens on 1.22 or 1.24.

**Old graphics drivers.** On Debian 12 (Mesa 22.3) Vulkan was too slow to draw 30 pictures a
second at 1080p on Intel graphics; the selftest's `Pictures:` line shows it. OpenGL kept up:
`WGPU_BACKEND=gl multicorder`. To make that lasting, the user can put the variable into the
launcher entry's `Exec=` line (`Exec=env WGPU_BACKEND=gl …`) – ask before editing it.

**H.264 encoders** are where distributions differ for patent reasons, and the app needs one to
record at all. It picks the first that exists: the graphics card's (`vah264enc`, NVIDIA's
`nvh264enc`), then `x264enc`, then `openh264enc`.
- Debian, Ubuntu, Arch: all of them are in the normal repositories.
- Fedora: no x264 without RPM Fusion; OpenH264 comes from the Cisco repository that Fedora
  sets up by default (`gstreamer1-plugin-openh264`). On AMD cards Fedora's own Mesa leaves out
  H.264 on the card; `mesa-va-drivers-freeworld` from RPM Fusion has it.
- openSUSE: no x264 without Packman; OpenH264 is in `gstreamer-plugins-bad`, its library comes
  from openSUSE's `openh264` repository.
OpenH264 is good enough for recording; it is slower and less efficient than x264. Whether to
add a third-party repository for x264 is the user's decision.

**A freshly installed Arch** (and Omarchy, which installs offline) has no package lists:
`pacman -S` answers `target not found` for everything. `pacman -Syu --needed …` fetches them
first, together with the updates that are pending - the script prints that line. Never `-Sy`
alone: packages from new lists on a system that is not updated is a partial upgrade, which Arch
does not support. Say that it is a full update, because it may include a new kernel.

## Any other distribution

`tools/install-deps.sh` exits with status 3 and lists what is needed. Find the packages by the
files they contain - that works everywhere, where guessing names does not:

| Package manager | Which package has this file? |
|---|---|
| apt | `apt-file search FILE` (needs `apt-file update` once), or packages.debian.org |
| dnf | `dnf provides '*/FILE'` |
| zypper | `zypper search --provides --match-exact FILE`, or `zypper what-provides` |
| pacman | `pacman -F FILE` (needs `pacman -Fy` once) |
| xbps (Void) | `xbps-query -Ro '*FILE*'` (xtools: `xlocate FILE`) |
| apk (Alpine) | `apk search -x cmd:NAME` for programs, pkgs.alpinelinux.org/contents for files |
| portage (Gentoo) | `equery belongs FILE`, or `e-file FILE` |

The files to look for:

- to build: `gstreamer-1.0.pc`, `gstreamer-app-1.0.pc`, `gstreamer-video-1.0.pc`,
  `gstreamer-sdp-1.0.pc`, `gstreamer-webrtc-1.0.pc`, `glib-2.0.pc`, `gio-2.0.pc`;
- plugins, under `…/gstreamer-1.0/`: `libgstisomp4.so` `libgstaudioparsers.so` `libgstwavenc.so`
  `libgstjpeg.so` `libgstflv.so` `libgstrtp.so` `libgstvpx.so` `libgstvideo4linux2.so`
  `libgstpulseaudio.so` (plugin set good); `libgstvideoparsersbad.so` `libgstrtmp2.so`
  `libgstwebrtc.so` `libgstdtls.so` `libgstsrtp.so` (bad); `libgstopus.so` `libgstplayback.so`
  (base); `libgstlibav.so`; `libgstpipewire.so`; `libgstnice.so`;
- an H.264 encoder: `libgstva.so`, `libgstx264.so` or `libgstopenh264.so`;
- programs: `gst-inspect-1.0`, `fc-match`, `xdg-open`, `cmake`.

Then `tools/check-system.sh` until it reports nothing missing. Alpine and other systems built on
musl instead of glibc were never tried; say that before spending the user's time on it.

## Special systems

**Immutable systems** (Fedora Silverblue and Kinoite, Bazzite, Aurora, SteamOS, openSUSE
Aeon): packages are not meant to be installed on the base system, and layering them
(`rpm-ostree install`) needs a reboot. What is needed to *build* can live in a container
(`toolbox` or `distrobox` with a matching Fedora or Arch image) - but the program then runs on
the host, with the host's GStreamer plugins, and those must include everything in the *To run*
part of `tools/check-system.sh` (run it on the host). Lay out both ways - layering the missing
plugins, or running the app from inside the container with `distrobox-export` - and let the
user choose. This combination was never tested.

**NixOS**: nothing here applies; libraries are not in the usual places. It needs a `shell.nix`
or flake with `gst_all_1.gstreamer`, `gst-plugins-base`, `-good`, `-bad`, `-ugly`, `gst-libav`,
`pipewire`, `libnice`, `glib-networking`, `cmake`, `pkg-config`, a Rust toolchain, and
`GST_PLUGIN_SYSTEM_PATH_1_0` set for running. The repository has none yet. Offer to write one,
and say that it would be untested.

**GStreamer older than 1.22** (Ubuntu 22.04, Debian 11, openSUSE Leap 15.4 and earlier): the
build stops at `gstreamer-webrtc-1.0 >= 1.22`. There is no way around it short of a newer
release, or a container with one (see immutable systems for what that entails).

**Not x86-64** (aarch64, for instance a Raspberry Pi or an ARM laptop): nothing is known to
stand in the way, but it was never built or run there. Hardware encoding depends on the
board's own GStreamer elements (`v4l2h264enc`), which the app does not look for; it would
record with x264 or OpenH264 on the CPU.

**X11 sessions**: everything works except capturing screens and windows, which goes through
the Wayland portal. Tell the user before installing if `XDG_SESSION_TYPE` is `x11`.
