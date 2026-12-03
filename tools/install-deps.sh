#!/bin/sh
# Prints – or with --run, runs – the commands that install what Multicorder needs on this
# distribution: the tools to build it, GStreamer with its plugins, and what it uses when it runs.
#
#   tools/install-deps.sh              print the commands
#   tools/install-deps.sh --run        run them (asks for the password through sudo; without a
#                                      terminal – a script, an agent – nothing is asked back)
#   tools/install-deps.sh --optional   also print what is optional: hardware encoding, x264,
#                                      the virtual camera for all programs …
#
# Knows Arch, Debian/Ubuntu, Fedora and openSUSE and what derives from them. On anything else it
# says what is needed by what it is, so that the packages can be looked up
# (tools/check-system.sh then shows what is still missing).
#
# Tried on a real Arch machine, and in containers of Debian 12 and 13, Ubuntu 24.04 and 26.04,
# Fedora 45 and openSUSE Tumbleweed: there this script installed the packages, and the build and
# the program's selftest ran through.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
run=0
optional=0
for arg in "$@"; do
    case "$arg" in
        --run) run=1 ;;
        --optional) optional=1 ;;
        -h | --help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "install-deps: unknown option $arg" >&2; exit 2 ;;
    esac
done

have() { command -v "$1" > /dev/null 2>&1; }
at_least() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -t. -k1,1n -k2,2n -k3,3n | head -n 1)" = "$2" ]; }

ID=""; ID_LIKE=""; VERSION_ID=""; PRETTY_NAME=""
if [ -r /etc/os-release ]; then . /etc/os-release; fi
family=""
for name in $ID $ID_LIKE; do
    case "$name" in
        arch | archlinux | manjaro | endeavouros | cachyos | garuda | artix) family=arch ;;
        debian | ubuntu | linuxmint | pop | elementary | zorin | raspbian | neon | kali) family=debian ;;
        fedora | nobara | rhel | centos | rocky | almalinux) family=fedora ;;
        suse | opensuse | opensuse-tumbleweed | opensuse-leap | sles) family=suse ;;
    esac
    [ -n "$family" ] && break
done

# Rust: is one there that is new enough? (on PATH, or where rustup puts it)
need_rust=$(sed -n 's/^rust-version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" 2> /dev/null | head -n 1)
need_rust=${need_rust:-1.96}
cargo=""
if have cargo; then cargo=cargo; elif [ -x "$HOME/.cargo/bin/cargo" ]; then cargo="$HOME/.cargo/bin/cargo"; fi
rust_ok=0
if [ -n "$cargo" ]; then
    rust=$("$cargo" --version 2> /dev/null | awk '{print $2}' | sed 's/-.*//')
    if [ -n "$rust" ] && at_least "$rust" "$need_rust"; then rust_ok=1; fi
fi

# Which graphics cards are there, and which desktop: they decide the drivers and the portal
gpus=""
for vendor in /sys/class/drm/card*/device/vendor; do
    [ -r "$vendor" ] || continue
    case "$(cat "$vendor")" in
        0x8086) gpus="$gpus intel" ;;
        0x1002) gpus="$gpus amd" ;;
        0x10de) gpus="$gpus nvidia" ;;
    esac
done
desktop=$(printf '%s' "${XDG_CURRENT_DESKTOP:-}" | tr '[:upper:]' '[:lower:]')
portal=""
case "$desktop" in
    *gnome* | *unity* | *budgie* | *niri*) portal=gnome ;;
    *kde* | *plasma*) portal=kde ;;
    *hyprland*) portal=hyprland ;;
    *sway* | *wlroots* | *river* | *labwc* | *wayfire*) portal=wlr ;;
    *cosmic*) portal=cosmic ;;
esac

commands=""   # one command per line
notes=""
add() { commands="$commands$1
"; }
say() { notes="$notes$1
"; }

sudo=""
[ "$(id -u)" -eq 0 ] || sudo="sudo "
# pacman asks before it installs. Run from here without a terminal, there is nobody to answer.
noconfirm=""
if [ "$run" -eq 1 ] && [ ! -t 0 ]; then noconfirm=" --noconfirm"; fi

case "$family" in
arch)
    packages="base-devel cmake git gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav gst-plugin-va gst-plugin-pipewire libnice glib-networking pipewire xdg-desktop-portal fontconfig xdg-utils vulkan-icd-loader"
    if [ "$rust_ok" -eq 0 ]; then
        # the packages rust and rustup exclude each other
        if have rustup; then add "rustup default stable"; else packages="$packages rust"; fi
    fi
    [ -n "$portal" ] && [ "$portal" != cosmic ] && packages="$packages xdg-desktop-portal-$portal"
    case "$gpus" in *intel*) packages="$packages vulkan-intel intel-media-driver" ;; esac
    case "$gpus" in *amd*) packages="$packages vulkan-radeon" ;; esac
    # no graphics card to be seen (a virtual machine): Vulkan drawn by the CPU
    [ -z "$gpus" ] && packages="$packages vulkan-swrast"
    # Only what is not there yet: pacman would bring every package named up to the newest
    # version, and updating some packages but not the rest is what Arch does not support.
    wanted=""
    for package in $packages; do
        pacman -Qq "$package" > /dev/null 2>&1 || wanted="$wanted $package"
    done
    if [ -z "$wanted" ]; then
        say "All packages are installed already."
    elif ls /var/lib/pacman/sync/*.db > /dev/null 2>&1; then
        add "${sudo}pacman -S --needed$noconfirm$wanted"
        say "If pacman cannot download a package (error 404), its package lists are out of date: ${sudo}pacman -Syu --needed$wanted – that updates the whole system along with it."
    else
        # a freshly installed system has no package lists, and without them nothing is found
        add "${sudo}pacman -Syu --needed$noconfirm$wanted"
        say "This system has no package lists yet, so they are fetched first – and with them come the updates that are pending (-Syu). Installing from new lists without updating (-Sy alone) is what Arch does not support."
    fi
    if [ "$optional" -eq 1 ]; then
        say "Optional: ${sudo}pacman -S --needed pipewire-pulse v4l2loopback-dkms"
        say "  pipewire-pulse: sample-exact sound capture. v4l2loopback-dkms: the virtual camera for programs that do not use PipeWire (needs the headers of your kernel, e.g. linux-headers)."
    fi
    ;;
debian)
    packages="build-essential cmake pkg-config git curl libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-libav gstreamer1.0-pipewire gstreamer1.0-nice glib-networking pipewire xdg-desktop-portal fontconfig xdg-utils libvulkan1 mesa-vulkan-drivers"
    # (a name alone is not enough: Debian 12 knows "rustup" without having a package to install)
    available() { apt-cache policy "$1" 2> /dev/null | grep -q 'Candidate: [^(]'; }
    # Ubuntu 26.04 moved the VA-API plugin (hardware encoding) into a package of its own
    if available gstreamer1.0-plugins-extra; then packages="$packages gstreamer1.0-plugins-extra"; fi
    case "$portal" in gnome | kde | wlr | hyprland | cosmic) available "xdg-desktop-portal-$portal" && packages="$packages xdg-desktop-portal-$portal" ;; esac
    case "$gpus" in *intel*) packages="$packages intel-media-va-driver" ;; esac
    case "$gpus" in *amd*) packages="$packages mesa-va-drivers" ;; esac
    add "${sudo}apt-get update"
    if [ "$rust_ok" -eq 0 ]; then
        # the distributions' own Rust is older than what is needed; rustup brings the current one
        if have rustup; then
            add "${sudo}apt-get install -y $packages"
            add "rustup default stable"
        elif available rustup; then
            add "${sudo}apt-get install -y $packages rustup"
            add "rustup default stable"
        else
            add "${sudo}apt-get install -y $packages"
            add "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal"
            say "The last command downloads and runs the Rust project's installer (rustup.rs): this release has no rustup package, and its own Rust is too old."
        fi
    else
        add "${sudo}apt-get install -y $packages"
    fi
    if [ "$optional" -eq 1 ]; then
        say "Optional: ${sudo}apt-get install gstreamer1.0-fdkaac pipewire-pulse v4l2loopback-dkms"
        say "  gstreamer1.0-fdkaac: the best-sounding AAC encoder (Debian: non-free, Ubuntu: multiverse). v4l2loopback-dkms: the virtual camera for programs that do not use PipeWire."
    fi
    ;;
fedora)
    packages="gcc gcc-c++ make cmake pkgconf-pkg-config git-core gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-bad-free-devel gstreamer1 gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-plugin-libav gstreamer1-plugin-openh264 pipewire-gstreamer libnice-gstreamer1 glib-networking pipewire xdg-desktop-portal fontconfig xdg-utils vulkan-loader mesa-vulkan-drivers"
    [ "$rust_ok" -eq 0 ] && packages="$packages cargo"
    case "$portal" in gnome | kde | wlr | hyprland | cosmic) packages="$packages xdg-desktop-portal-$portal" ;; esac
    case "$gpus" in *intel*) packages="$packages libva-intel-media-driver" ;; esac
    add "${sudo}dnf install -y $packages"
    [ "$rust_ok" -eq 0 ] && say "If \`cargo --version\` is then older than $need_rust (Fedora 45 has 1.98): ${sudo}dnf install -y rustup && rustup-init -y --profile minimal"
    say "H.264 without the graphics card comes from OpenH264 here (gstreamer1-plugin-openh264, with the library from Fedora's Cisco repository, which is set up by default)."
    if [ "$optional" -eq 1 ]; then
        say "Optional, from RPM Fusion (https://rpmfusion.org/Configuration): gstreamer1-plugins-ugly (x264), mesa-va-drivers-freeworld (H.264 on AMD cards – Fedora's own driver leaves it out), intel-media-driver, akmod-v4l2loopback (virtual camera for programs that do not use PipeWire)."
    fi
    ;;
suse)
    packages="gcc gcc-c++ make cmake pkgconf-pkg-config git-core gstreamer-devel gstreamer-plugins-base-devel gstreamer-plugins-bad-devel gstreamer gstreamer-utils gstreamer-plugins-base gstreamer-plugins-good gstreamer-plugins-bad gstreamer-plugins-libav gstreamer-plugin-pipewire gstreamer-libnice glib-networking pipewire xdg-desktop-portal fontconfig xdg-utils libvulkan1"
    case "$gpus" in *intel*) packages="$packages libvulkan_intel intel-media-driver" ;; esac
    case "$gpus" in *amd*) packages="$packages libvulkan_radeon Mesa-libva" ;; esac
    # no graphics card to be seen (a virtual machine): Vulkan drawn by the CPU
    [ -z "$gpus" ] && packages="$packages libvulkan_lvp"
    case "$portal" in gnome | kde | wlr | hyprland | cosmic) packages="$packages xdg-desktop-portal-$portal" ;; esac
    if [ "$rust_ok" -eq 0 ]; then
        case "$ID" in
            opensuse-tumbleweed) packages="$packages cargo" ;;
            *) packages="$packages rustup" ;;
        esac
    fi
    add "${sudo}zypper --non-interactive install $packages"
    if [ "$rust_ok" -eq 0 ] && [ "$ID" != opensuse-tumbleweed ]; then add "rustup default stable"; fi
    say "H.264 without the graphics card comes from OpenH264 here (in gstreamer-plugins-bad, with the library from openSUSE's openh264 repository)."
    if [ "$optional" -eq 1 ]; then
        say "Optional: x264 and more codecs come from Packman (https://en.opensuse.org/Additional_package_repositories#Packman): gstreamer-plugins-ugly. v4l2loopback-kmp-default: the virtual camera for programs that do not use PipeWire."
    fi
    ;;
*)
    cat << EOF
This distribution (${PRETTY_NAME:-unknown}) is not one whose package names are known here.
What is needed, by what it is – look each up with the package manager's search for a file or name:

To build
  a C and a C++ compiler, make, cmake, pkg-config, git
  Rust $need_rust or newer (the distribution's own if it is new enough, otherwise rustup: https://rustup.rs)
  the development files (headers and .pc files) of GLib and of GStreamer 1.22 or newer:
    gstreamer-1.0, gstreamer-base-1.0                              – GStreamer itself
    gstreamer-app-1.0, gstreamer-video-1.0, gstreamer-sdp-1.0      – its "base" plugins
    gstreamer-webrtc-1.0                                           – its "bad" plugins

To run
  GStreamer's plugin sets base, good and bad, its FFmpeg plugin (libav) and its tools (gst-inspect-1.0)
  one H.264 encoder: the VA-API plugin (graphics card), x264 (plugin set "ugly") or OpenH264
  the GStreamer plugins of PipeWire (libgstpipewire.so) and of libnice (libgstnice.so)
  glib-networking, PipeWire, xdg-desktop-portal with the backend of the desktop, fontconfig, xdg-utils
  the Vulkan loader and the Vulkan driver of the graphics card (without them: OpenGL through XWayland)

tools/check-system.sh shows what is there and what is still missing.
EOF
    exit 3
    ;;
esac

case "$gpus" in *nvidia*) say "An NVIDIA card: its own driver brings Vulkan and the encoder (nvh264enc, in GStreamer's \"bad\" plugins). Nothing is installed for it here." ;; esac
[ -z "$portal" ] && say "The desktop (${XDG_CURRENT_DESKTOP:-not known here}) decides which portal backend captures screens: xdg-desktop-portal-gnome, -kde, -wlr, -hyprland or -cosmic. It usually comes with the desktop."

if [ "$run" -eq 1 ]; then
    # What there is to know about the commands comes before they run – a note about a command
    # that fails (stale package lists) or that fetches an installer is of no use afterwards.
    if [ -n "$notes" ]; then
        printf '%s' "$notes" | sed 's/^/# /'
        echo
    fi
    # (a loop over the lines, not a pipe: the commands keep the terminal for sudo's question)
    IFS='
'
    for command in $commands; do
        echo "+ $command"
        sh -c "$command" || { echo "install-deps: that command failed" >&2; exit 1; }
    done
    unset IFS
else
    printf '%s' "$commands"
    if [ -n "$notes" ]; then
        echo
        printf '%s' "$notes" | sed 's/^/# /'
    fi
fi
