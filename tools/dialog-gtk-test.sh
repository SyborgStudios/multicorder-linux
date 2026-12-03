#!/bin/bash
# The recordings folder chosen in the desktop's real file dialog – the GTK one of
# xdg-desktop-portal-gtk – instead of the stand-in that tools/dialog-test.sh answers with:
# Record is pressed, the dialog opens on the throwaway desktop, the folder is typed into its
# location bar and "Select" pressed from the keyboard, and the recording has to start in that
# folder. Half a minute:
#
#   SANDBOX_DIALOGS=gtk tools/capture-sandbox.sh tools/dialog-gtk-test.sh
#
# Needs xdg-desktop-portal-gtk and wtype, and a Hyprland that can send a key to a window
# (0.56: send_shortcut). The dialog's English button is pressed by its letter (Alt+S).
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
[ "${SANDBOX_DIALOGS:-}" = gtk ] || { echo "run me with SANDBOX_DIALOGS=gtk" >&2; exit 2; }
command -v wtype > /dev/null || { echo "wtype is needed to type into the dialog" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
export MULTICORDER_LANG=en LANGUAGE=en LC_ALL=C.UTF-8
unset MULTICORDER_RECORDINGS

failures=0
check() { # what is expected, the text to look in, a pattern it must contain
    if echo "$2" | grep -qE -- "$3"; then
        echo "ok    $1"
    else
        echo "FAIL  $1"
        echo "$2" | tail -5 | sed 's/^/          /'
        failures=$((failures + 1))
    fi
}
dialog_open() { hyprctl clients -j | grep -q 'xdg-desktop-portal-gtk'; }
# The dialog's window – the newest, should an earlier one still be listed
dialog() {
    hyprctl clients -j | python3 -c '
import json, sys
found = [c["address"] for c in json.load(sys.stdin) if c["class"] == "xdg-desktop-portal-gtk" and c.get("mapped", True)]
print("address:" + found[-1] if found else "class:xdg-desktop-portal-gtk")'
}
press() { hyprctl dispatch "hl.dsp.send_shortcut({ mods = \"$1\", key = \"$2\", window = \"$(dialog)\" })" > /dev/null 2>&1; }

mkdir -p "$SANDBOX/takes"
timeout 90 "$app" --demo --script "dialogs on; wait 2; click 453 49; idle; wait 4; status; click 529 49; idle; cut; quit" > "$SANDBOX/app.out" 2>&1 &
pid=$!
for _ in $(seq 40); do dialog_open && break; sleep 0.25; done
if dialog_open; then echo "ok    the desktop's own dialog opens"; else echo "FAIL  the desktop's own dialog opens"; failures=$((failures + 1)); fi
sleep 1.5
kill -0 $pid 2> /dev/null && echo "ok    the app is still there behind it" || { echo "FAIL  the app is still there behind it"; failures=$((failures + 1)); }
# The location bar, the folder, and the dialog's "Select"
wtype -M ctrl l -m ctrl
sleep 0.8
wtype "$SANDBOX/takes"
sleep 1
# (pressed again if the dialog was not ready for it: on a busy machine a key can come too early)
for _ in 1 2 3; do
    press ALT s
    for _ in $(seq 12); do dialog_open || break; sleep 0.25; done
    dialog_open || break
done
if dialog_open; then echo "FAIL  the dialog closes on Select"; failures=$((failures + 1)); else echo "ok    the dialog closes on Select"; fi
wait $pid
out="$(cat "$SANDBOX/app.out")
ended with $?"
check "the app ran to its end" "$out" "ended with 0"
check "the app has the folder that was typed" "$out" "dialog: answered for RecordingsFolder\(Record\): $SANDBOX/takes"
check "… and records" "$out" "status: recording true"
check "the take is in that folder" "$out" "take: $SANDBOX/takes/Example/Recording .*mp4 \(.*, 0 dropped\)"


# Then the dialog closed the way a window is closed: nothing is chosen, nothing recorded, and no
# folder taken in its place (the app once took that for a desktop without dialogs). The folder
# chosen above is forgotten first.
rm -f "$SANDBOX/config/multicorder/settings.json"
timeout 60 "$app" --demo --script "dialogs on; wait 2; click 453 49; wait 9; status; quit" > "$SANDBOX/app.out" 2>&1 &
pid=$!
for _ in $(seq 40); do dialog_open && break; sleep 0.25; done
sleep 2
hyprctl dispatch "hl.dsp.window.close({ window = \"$(dialog)\" })" > /dev/null 2>&1
for _ in $(seq 12); do dialog_open || break; sleep 0.25; done
dialog_open && hyprctl dispatch "hl.dsp.window.close({ window = \"$(dialog)\" })" > /dev/null 2>&1
wait $pid
out="$(cat "$SANDBOX/app.out")
ended with $?"
check "the dialog closed by its window: the app ran to its end" "$out" "ended with 0"
check "… nothing is chosen" "$out" "dialog: answered for RecordingsFolder\(Record\): nothing chosen"
check "… nothing is recorded" "$out" "status: recording false"
check "… and no folder taken in its place" "$out" "status: recordings folder None"

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
