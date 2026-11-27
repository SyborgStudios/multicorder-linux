#!/bin/bash
# Runs a command on a throwaway desktop, to try screen and window capture end to end without a
# person answering the share dialog – and without touching the real desktop's portal:
#
#   tools/capture-sandbox.sh tools/capture-test.sh
#   tools/capture-sandbox.sh ./target/release/examples/sources --screen
#
# It starts a nested Hyprland (a window on your desktop), a private session bus and, on that
# bus, xdg-desktop-portal with Hyprland's backend, whose share picker is replaced by a script
# that answers by itself. What it answers is read from $SANDBOX/pick each time it is asked:
#
#   screen          the sandbox's only screen (the default)
#   window          the first window – "window CLASS": one whose class contains CLASS
#   cancel          nothing, as if the dialog had been dismissed
#
# Every question is noted in $SANDBOX/picker.log. Sound and PipeWire are the real ones. Runtime,
# configuration, data, state and video folders are the sandbox's, so projects, recordings and
# restore tokens written inside never reach yours. SANDBOX_KEEP=1 keeps the folder afterwards.
#
# Needs: Hyprland, xdg-desktop-portal, xdg-desktop-portal-hyprland, dbus-run-session, python3.
#
# The order matters: the whole environment is the sandbox's *before* the bus is started, because
# whatever the bus starts by itself later (document portal, permission store, the portal backend
# after a crash) inherits the bus's environment. With the bus started first, those services run
# against the real session – they take over its document mount, write into its permission store
# and show its real share dialog.
set -u

find_portal() {
    for dir in /usr/lib /usr/libexec /usr/lib/xdg-desktop-portal /usr/lib64; do
        [ -x "$dir/$1" ] && { echo "$dir/$1"; return; }
    done
}

if [ "${1:-}" != "--inside" ]; then
    [ $# -gt 0 ] || { sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
    for tool in Hyprland hyprctl dbus-run-session python3; do
        command -v "$tool" > /dev/null || { echo "capture-sandbox: $tool is needed" >&2; exit 2; }
    done
    for portal in xdg-desktop-portal xdg-desktop-portal-hyprland; do
        [ -n "$(find_portal $portal)" ] || { echo "capture-sandbox: $portal is needed" >&2; exit 2; }
    done
    real_runtime=${XDG_RUNTIME_DIR:?}
    real_wayland=${WAYLAND_DISPLAY:?capture-sandbox opens its window in a Wayland session}
    case "$real_wayland" in /*) ;; *) real_wayland=$real_runtime/$real_wayland ;; esac

    # Socket paths end at 108 bytes, and the compositor's go below this folder: where the
    # temporary folder is too deep for that, the sandbox lives in the runtime directory instead.
    base=${TMPDIR:-/tmp}
    [ ${#base} -le 70 ] || base=$real_runtime
    [ ${#base} -le 70 ] || { echo "capture-sandbox: no folder with a short enough path (TMPDIR)" >&2; exit 2; }
    SANDBOX=$(mktemp -d "$base/mc-sandbox.XXXXXX") || exit 2
    export SANDBOX
    mkdir -m 700 "$SANDBOX/rt"
    mkdir -p "$SANDBOX"/config/hypr "$SANDBOX"/config/xdg-desktop-portal "$SANDBOX"/data "$SANDBOX"/state "$SANDBOX"/cache "$SANDBOX"/videos
    echo screen > "$SANDBOX/pick"
    : > "$SANDBOX/picker.log"

    # One small screen, nothing started, no XWayland. Hyprland 0.56 reads Lua, older ones hyprlang.
    if [ -e /usr/share/hypr/hyprland.lua ]; then
        config=$SANDBOX/config/hypr/hyprland.lua
        cat > "$config" << 'EOF'
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })
hl.config({
    xwayland = { enabled = false },
    animations = { enabled = false },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true, force_default_wallpaper = 0 },
})
EOF
    else
        config=$SANDBOX/config/hypr/hyprland.conf
        cat > "$config" << 'EOF'
monitor = , preferred, auto, 1
xwayland { enabled = false }
animations { enabled = false }
misc { disable_hyprland_logo = true
    disable_splash_rendering = true
    force_default_wallpaper = 0 }
EOF
    fi
    cat > "$SANDBOX/config/hypr/xdph.conf" << EOF
screencopy {
    allow_token_by_default = true
    custom_picker_binary = $SANDBOX/picker
}
EOF
    printf '[preferred]\ndefault=hyprland\n' > "$SANDBOX/config/xdg-desktop-portal/portals.conf"
    # The picker's answer, in the format Hyprland's portal backend reads from its picker.
    cat > "$SANDBOX/picker" << 'EOF'
#!/bin/bash
read -r mode class < "$SANDBOX/pick"
echo "$(date +%T) asked -> ${mode:-screen} $class" >> "$SANDBOX/picker.log"
case "$mode" in
    cancel) exit 1 ;;
    window)
        id=$(python3 -c '
import os, sys
for entry in os.environ.get("XDPH_WINDOW_SHARING_LIST", "").split("[HA>]"):
    if "[HC>]" in entry:
        ident, rest = entry.split("[HC>]", 1)
        if sys.argv[1] in rest.split("[HT>]")[0]:
            print(ident)
            break
' "$class")
        echo "[SELECTION]r/window:$id" ;;
    *) echo "[SELECTION]r/screen:$(cat "$SANDBOX/output")" ;;
esac
EOF
    chmod +x "$SANDBOX/picker"

    export XDG_RUNTIME_DIR=$SANDBOX/rt XDG_CONFIG_HOME=$SANDBOX/config XDG_DATA_HOME=$SANDBOX/data
    export XDG_STATE_HOME=$SANDBOX/state XDG_CACHE_HOME=$SANDBOX/cache XDG_VIDEOS_DIR=$SANDBOX/videos
    export MULTICORDER_RECORDINGS=$SANDBOX/videos
    export PIPEWIRE_RUNTIME_DIR=$real_runtime PULSE_SERVER=unix:$real_runtime/pulse/native
    export XDG_CURRENT_DESKTOP=Hyprland
    unset DISPLAY HYPRLAND_INSTANCE_SIGNATURE DBUS_SESSION_BUS_ADDRESS

    WAYLAND_DISPLAY=$real_wayland Hyprland --config "$config" > "$SANDBOX/hyprland.log" 2>&1 &
    compositor=$!
    for _ in $(seq 50); do
        ls "$SANDBOX"/rt/hypr/*/.socket.sock > /dev/null 2>&1 && ls "$SANDBOX"/rt/wayland-*[0-9] > /dev/null 2>&1 && break
        sleep 0.2
    done
    HYPRLAND_INSTANCE_SIGNATURE=$(ls "$SANDBOX/rt/hypr" 2> /dev/null | head -1)
    WAYLAND_DISPLAY=$(cd "$SANDBOX/rt" && ls -d wayland-*[0-9] 2> /dev/null | head -1)
    export HYPRLAND_INSTANCE_SIGNATURE WAYLAND_DISPLAY
    if [ -z "$HYPRLAND_INSTANCE_SIGNATURE" ] || [ -z "$WAYLAND_DISPLAY" ]; then
        echo "capture-sandbox: the nested compositor did not start, see $SANDBOX/hyprland.log" >&2
        kill $compositor 2> /dev/null
        exit 2
    fi
    sleep 1
    hyprctl monitors -j | python3 -c 'import json, sys; print(json.load(sys.stdin)[0]["name"])' > "$SANDBOX/output"

    dbus-run-session -- "$0" --inside "$@"
    status=$?

    # The compositor by its own exit, then whatever is left: every process that has the sandbox's
    # runtime directory, and nothing else.
    hyprctl dispatch 'hl.dsp.exit()' > /dev/null 2>&1 || hyprctl dispatch exit > /dev/null 2>&1
    for _ in $(seq 20); do kill -0 $compositor 2> /dev/null || break; sleep 0.2; done
    kill $compositor 2> /dev/null
    for environ in /proc/[0-9]*/environ; do
        if grep -qsaxz "XDG_RUNTIME_DIR=$SANDBOX/rt" "$environ"; then
            pid=${environ#/proc/}; pid=${pid%/environ}
            [ "$pid" != "$$" ] && kill "$pid" 2> /dev/null
        fi
    done
    sleep 0.3
    for mount in doc gvfs; do
        mountpoint -q "$SANDBOX/rt/$mount" && fusermount3 -u "$SANDBOX/rt/$mount" 2> /dev/null
    done
    if [ -n "${SANDBOX_KEEP:-}" ]; then
        echo "capture-sandbox: kept $SANDBOX"
    elif findmnt -rn -o TARGET | grep -q "^$SANDBOX/"; then
        echo "capture-sandbox: something is still mounted under $SANDBOX, left in place" >&2
    else
        rm -rf "$SANDBOX"
    fi
    exit $status
fi

# ---- inside the sandbox's session bus: the portal, then the command, then its windows closed ----
shift
case "$XDG_RUNTIME_DIR" in "$SANDBOX/rt") ;; *) echo "capture-sandbox: not inside the sandbox" >&2; exit 99 ;; esac
"$(find_portal xdg-desktop-portal-hyprland)" > "$SANDBOX/portal-backend.log" 2>&1 &
export SANDBOX_PORTAL_BACKEND=$!
sleep 1
"$(find_portal xdg-desktop-portal)" > "$SANDBOX/portal.log" 2>&1 &
frontend=$!
sleep 1.5
"$@"
status=$?
for environ in /proc/[0-9]*/environ; do
    if grep -qsaxz "WAYLAND_DISPLAY=$WAYLAND_DISPLAY" "$environ" && grep -qsaxz "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" "$environ"; then
        pid=${environ#/proc/}; pid=${pid%/environ}
        case "$(cat "/proc/$pid/comm" 2> /dev/null)" in
            foot | kitty | alacritty | multicorder | sources) kill "$pid" 2> /dev/null ;;
        esac
    fi
done
sleep 0.5
kill $frontend 2> /dev/null
# Hyprland's portal backend does not take being asked to stop well (it crashes in its Wayland
# clean-up and leaves a crash dump each time), so it is taken down without notice – the one
# started here and any the bus started again after a test stopped the first.
for environ in /proc/[0-9]*/environ; do
    if grep -qsaxz "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" "$environ"; then
        pid=${environ#/proc/}; pid=${pid%/environ}
        case "$(tr '\0' ' ' < "/proc/$pid/cmdline" 2> /dev/null)" in
            *xdg-desktop-portal-hyprland*) kill -9 "$pid" 2> /dev/null ;;
        esac
    fi
done
sleep 0.3
exit $status
