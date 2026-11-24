#!/bin/sh
# What this system has of what Multicorder needs – to build it and to run it. Changes nothing.
#
#   tools/check-system.sh            everything
#   tools/check-system.sh --build    only what the build needs
#   tools/check-system.sh --run      only what running needs
#
# Exit status: 0 if nothing required is missing, 1 if something is. What is missing is named by
# what it is (a tool, a library's development files, a GStreamer element), because package names
# differ between distributions – tools/install-deps.sh knows the names for the common ones.

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
what="${1:-all}"
case "$what" in
    all | --build | --run) ;;
    *) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
missing=0
optional=0

ok()   { printf '  ok       %s\n' "$1"; }
miss() { printf '  MISSING  %s\n' "$1"; missing=$((missing + 1)); }
opt()  { printf '  no       %s\n' "$1"; optional=$((optional + 1)); }
note() { printf '           %s\n' "$1"; }
have() { command -v "$1" > /dev/null 2>&1; }
# A tool that is found is not yet one that runs: version managers (mise, asdf) put stand-ins on
# PATH that fail when no version is chosen. So each one is started.
tool() { # what it is called here, why it is needed, then the commands that would do
    label=$1; why=$2; shift 2
    found=""
    for candidate in "$@"; do
        if have "$candidate"; then
            found=$candidate
            if "$candidate" --version > /dev/null 2>&1; then ok "$label"; return 0; fi
        fi
    done
    if [ -n "$found" ]; then
        miss "$label – \`$found\` is on PATH ($(command -v "$found")) but does not run${why:+; $why}"
    else
        miss "$label${why:+ – $why}"
    fi
}

# 1.96 >= 1.22 ? (numbers with dots, compared part by part)
at_least() {
    [ "$(printf '%s\n%s\n' "$2" "$1" | sort -t. -k1,1n -k2,2n -k3,3n | head -n 1)" = "$2" ]
}

if [ -r /etc/os-release ]; then . /etc/os-release; fi
printf 'System     %s, %s, %s session%s\n' "${PRETTY_NAME:-unknown distribution}" "$(uname -m)" \
    "${XDG_SESSION_TYPE:-no graphical}" "${XDG_CURRENT_DESKTOP:+ ($XDG_CURRENT_DESKTOP)}"

# ---------------------------------------------------------------------------------------------
if [ "$what" != "--run" ]; then
    echo
    echo "To build"
    tool "C compiler" "" cc gcc clang
    tool "C++ compiler" "builds whisper.cpp for the captions" c++ g++ clang++
    tool "cmake" "builds whisper.cpp for the captions" cmake
    tool "make or ninja" "" make ninja
    tool "pkg-config" "" pkg-config pkgconf

    # Rust: on PATH, or where rustup puts it
    need_rust=$(sed -n 's/^rust-version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" 2> /dev/null | head -n 1)
    need_rust=${need_rust:-1.96}
    cargo=""
    if have cargo; then cargo=cargo; elif [ -x "$HOME/.cargo/bin/cargo" ]; then cargo="$HOME/.cargo/bin/cargo"; fi
    if [ -z "$cargo" ]; then
        miss "Rust (cargo) $need_rust or newer"
    else
        rust=$("$cargo" --version 2> /dev/null | awk '{print $2}' | sed 's/-.*//')
        if [ -n "$rust" ] && at_least "$rust" "$need_rust"; then
            ok "Rust $rust"
            [ "$cargo" = cargo ] || note "in ~/.cargo/bin, which is not on PATH: export PATH=\"\$HOME/.cargo/bin:\$PATH\""
        else
            miss "Rust $need_rust or newer – this one is ${rust:-not working} (rustup has the current one)"
        fi
    fi

    # Development files: the build asks pkg-config for these
    pc() { if have pkg-config; then pkg-config "$@"; else pkgconf "$@"; fi; }
    if have pkg-config || have pkgconf; then
        for module in glib-2.0 gobject-2.0 gio-2.0 gstreamer-1.0 gstreamer-base-1.0 gstreamer-app-1.0 \
            gstreamer-video-1.0 gstreamer-sdp-1.0 gstreamer-webrtc-1.0; do
            if pc --exists "$module" 2> /dev/null; then
                version=$(pc --modversion "$module" 2> /dev/null)
                case "$module" in
                    gstreamer-*) if at_least "$version" 1.22; then ok "$module $version"; else miss "$module 1.22 or newer – this is $version"; fi ;;
                    *) ok "$module $version" ;;
                esac
            else
                case "$module" in
                    gstreamer-webrtc-1.0) miss "$module – development files of GStreamer's \"bad\" plugins" ;;
                    gstreamer-app-1.0 | gstreamer-video-1.0 | gstreamer-sdp-1.0) miss "$module – development files of GStreamer's \"base\" plugins" ;;
                    gstreamer-*) miss "$module – development files of GStreamer" ;;
                    *) miss "$module – development files of GLib" ;;
                esac
            fi
        done
    else
        note "without pkg-config the libraries' development files cannot be looked for"
    fi

    # Room for the build: about 2 GB in target/, and the largest compile steps take over 1 GB each
    free=$(df -Pk "$ROOT" 2> /dev/null | awk 'NR == 2 {print int($4 / 1048576)}')
    if [ -n "$free" ] && [ "$free" -lt 4 ]; then note "only $free GB free where the repository is: the build needs about 2 GB (CARGO_TARGET_DIR puts it elsewhere)"; fi
    memory=$(awk '/^MemAvailable:/ {print int($2 / 1048576)}' /proc/meminfo 2> /dev/null)
    if [ -n "$memory" ] && [ "$memory" -lt 3 ]; then note "only $memory GB of memory available: build with \`cargo build --release -j 2\` if it gets killed"; fi
fi

# ---------------------------------------------------------------------------------------------
if [ "$what" != "--build" ]; then
    echo
    echo "To run"
    if have gst-inspect-1.0; then
        has() { gst-inspect-1.0 --exists "$1" 2> /dev/null; }
        any() { for e in "$@"; do has "$e" && { echo "$e"; return 0; }; done; return 1; }
        all() { lacking=""; for e in "$@"; do has "$e" || lacking="$lacking $e"; done; [ -z "$lacking" ]; }
        feature() { # name, elements that all have to be there
            label=$1; shift
            if all "$@"; then ok "$label"; else miss "$label – GStreamer elements:$lacking"; fi
        }
        feature "the basics" appsrc appsink queue filesink audioconvert audioresample videoconvert decodebin
        feature "files: MP4, MOV, WAV" mp4mux qtmux qtdemux wavenc h264parse aacparse
        if found=$(any vah264enc vah264lpenc nvh264enc qsvh264enc x264enc openh264enc); then ok "an H.264 encoder ($found)"; else miss "an H.264 encoder – one of vah264enc (graphics card), x264enc, openh264enc"; fi
        if found=$(any fdkaacenc avenc_aac voaacenc faac); then ok "an AAC encoder ($found)"; else miss "an AAC encoder – one of fdkaacenc, avenc_aac, voaacenc, faac"; fi
        feature "cameras, screens, sound: PipeWire, V4L2, JPEG" pipewiresrc v4l2src jpegdec
        if any pulsesrc pipewiresrc > /dev/null; then :; else miss "sound capture – pulsesrc"; fi
        feature "livestream: FLV, RTMP" flvmux rtmp2sink
        feature "guests: WebRTC, VP8, Opus" webrtcbin dtlsdec srtpdec nicesrc opusenc opusdec vp8enc vp8dec rtpvp8pay rtpopuspay
        if found=$(any avdec_h264 vah264dec openh264dec nvh264dec); then ok "an H.264 decoder for the editor ($found)"; else miss "an H.264 decoder for the editor – one of avdec_h264, vah264dec, openh264dec"; fi
    else
        miss "gst-inspect-1.0 (GStreamer's tools) – without it the plugins cannot be looked at here"
        note "once the program is built, \`multicorder --selftest\` says what is missing"
    fi

    # TLS for rtmps:// and the guests' meeting point comes from a GIO module
    tls=""
    for dir in /usr/lib/gio/modules /usr/lib64/gio/modules /usr/lib/*/gio/modules; do
        for module in "$dir"/libgiognutls.so "$dir"/libgioopenssl.so; do [ -e "$module" ] && tls=$module; done
    done
    if [ -n "$tls" ]; then ok "TLS for streams and guests (glib-networking)"; else miss "glib-networking – TLS for rtmps:// streams and for guests"; fi

    if have fc-match; then ok "fc-match (fontconfig)"; else miss "fc-match (fontconfig) – finds the fonts for titles"; fi
    if have xdg-open; then ok "xdg-open"; else miss "xdg-open (xdg-utils) – opens folders and links"; fi

    # Graphics: Vulkan if there is a driver for it, otherwise OpenGL through XWayland
    icd=$(ls /usr/share/vulkan/icd.d/*.json /etc/vulkan/icd.d/*.json 2> /dev/null | head -n 1)
    if [ -n "$icd" ] && (ldconfig -p 2> /dev/null | grep -q 'libvulkan\.so\.1' || ls /usr/lib*/libvulkan.so.1 /usr/lib/*/libvulkan.so.1 > /dev/null 2>&1); then
        ok "Vulkan (loader and a driver)"
    else
        opt "Vulkan loader or driver – the program then draws with OpenGL through XWayland"
    fi

    if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -e "$XDG_RUNTIME_DIR/pipewire-0" ]; then
        ok "PipeWire is running"
    else
        miss "PipeWire is not running in this session – cameras, screens and the virtual camera go through it"
    fi

    # The portal answers on the session bus; asking starts it if it is installed
    if [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] && have busctl; then
        if busctl --user --timeout=5 introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast > /dev/null 2>&1; then
            ok "desktop portal with screen capture"
        else
            miss "desktop portal with screen capture – xdg-desktop-portal and the backend of this desktop"
        fi
        if busctl --user --timeout=5 introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.GlobalShortcuts > /dev/null 2>&1; then
            ok "desktop portal with global shortcuts"
        else
            opt "global shortcuts – this desktop's portal does not offer them"
        fi
    else
        note "no session bus here (or no busctl): the desktop portal was not looked at"
    fi

    echo
    echo "Optional"
    if have gst-inspect-1.0; then
        if any vah264enc vah264lpenc nvh264enc qsvh264enc > /dev/null; then ok "H.264 on the graphics card"; else opt "H.264 on the graphics card – recording then encodes on the CPU"; fi
        if any vah265enc vah265lpenc nvh265enc qsvh265enc x265enc > /dev/null; then ok "an HEVC encoder"; else opt "an HEVC encoder (vah265enc, x265enc) – files are H.264 only"; fi
        if has fdkaacenc; then ok "fdk-aac (the best-sounding AAC encoder)"; else opt "fdk-aac – AAC comes from another encoder"; fi
    fi
    if [ -e /sys/module/v4l2loopback ] || (have modinfo && modinfo v4l2loopback > /dev/null 2>&1); then
        ok "v4l2loopback (virtual camera for programs that do not use PipeWire)"
    else
        opt "v4l2loopback – the virtual camera then exists for PipeWire programs only (not Zoom, Teams, Chrome)"
    fi
    if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -e "$XDG_RUNTIME_DIR/pulse/native" ]; then ok "PulseAudio interface (pipewire-pulse)"; else opt "pipewire-pulse – sound is then captured through PipeWire directly"; fi

    # Is it installed, and can the desktop find it?
    echo
    echo "Installed"
    binary=""
    if have multicorder; then
        binary=$(command -v multicorder)
    else
        for dir in "$HOME/.local/bin" /usr/local/bin /usr/bin; do
            [ -z "$binary" ] && [ -x "$dir/multicorder" ] && binary="$dir/multicorder"
        done
    fi
    if [ -z "$binary" ]; then
        note "Multicorder is not installed (tools/install.sh), or somewhere this script does not look"
    else
        ok "$binary ($("$binary" --version 2> /dev/null | head -n 1))"
        have multicorder || note "its folder is not on PATH: in a terminal it starts by that full path only"
        entry=""
        prefix=$(dirname "$(dirname "$binary")")
        for dir in "$prefix/share" "${XDG_DATA_HOME:-$HOME/.local/share}" $(printf '%s' "${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" | tr ':' ' '); do
            [ -z "$entry" ] && [ -e "$dir/applications/com.syborgstudios.multicorder.desktop" ] && entry="$dir/applications/com.syborgstudios.multicorder.desktop"
        done
        if [ -n "$entry" ]; then
            ok "launcher entry: $entry"
        else
            note "no launcher entry found: the desktop gives global shortcuts only to programs that have one (tools/install.sh)"
        fi
    fi
fi

echo
if [ "$missing" -eq 0 ]; then
    echo "Nothing required is missing."
else
    echo "$missing required thing(s) missing. tools/install-deps.sh prints the packages for this distribution."
fi
[ "$missing" -eq 0 ]
