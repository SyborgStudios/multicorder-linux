#!/bin/bash
# Screen and window capture end to end, through the desktop portal: pick, restart without being
# asked again, switching the source off and on, a declined dialog, a window changing its size,
# choosing another, and the desktop ending the capture. Runs on the throwaway desktop of
# capture-sandbox.sh, about two minutes:
#
#   cargo build --release && tools/capture-sandbox.sh tools/capture-test.sh
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
app=${MULTICORDER:-$(cd "$(dirname "$0")/.." && pwd)/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
export MULTICORDER_LANG=en

failures=0
check() { # what is expected, the app's output, a pattern it must contain
    if echo "$2" | grep -qE "$3"; then
        echo "ok    $1"
    else
        echo "FAIL  $1"
        echo "$2" | tail -4 | sed 's/^/          /'
        failures=$((failures + 1))
    fi
}
same() { # what is expected, a value, the value it must have
    if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1 ($2, expected $3)"; failures=$((failures + 1)); fi
}
asked() { wc -l < "$SANDBOX/picker.log"; }
run() { timeout 90 "$app" "$@" 2>&1 | grep -E '^(status: source .(Screen|Window)|status: .* is switched off|choose|delete|add|power)'; }
# A window whose content keeps changing, with a class to pick it by
open_window() {
    local loop='while :; do date +%T.%N; sleep 0.05; done'
    if command -v foot > /dev/null; then foot -a "$1" -e sh -c "$loop" > /dev/null 2>&1 &
    elif command -v kitty > /dev/null; then kitty --class "$1" sh -c "$loop" > /dev/null 2>&1 &
    elif command -v alacritty > /dev/null; then alacritty --class "$1" -e sh -c "$loop" > /dev/null 2>&1 &
    else echo "needs foot, kitty or alacritty for a test window" >&2; exit 2; fi
    sleep 1.5
}
resize() { # class, width, height
    hyprctl dispatch "hl.dsp.window.resize({ x = $2, y = $3, window = \"class:$1\" })" > /dev/null 2>&1 ||
        hyprctl dispatch resizewindowpixel "exact $2 $3,class:$1" > /dev/null 2>&1
}
float() {
    hyprctl dispatch "hl.dsp.window.float({ action = \"toggle\", window = \"class:$1\" })" > /dev/null 2>&1 ||
        hyprctl dispatch togglefloating "class:$1" > /dev/null 2>&1
}

open_window mc-first

echo screen > "$SANDBOX/pick"
out=$(run --script "wait 2; add screen; wait 5; status; quit")
check "a screen is picked and runs" "$out" 'Screen. Running, [1-9][0-9]* pictures.*picture Some'
same "the desktop asked once" "$(asked)" 1

out=$(run --script "wait 6; status; quit")
check "after a restart the same screen runs" "$out" 'Screen. Running, [1-9]'
same "… without asking again" "$(asked)" 1

# Switched off on its node, the capture ends; switched on, the same screen is back.
out=$(run --script "wait 5; power screen off; wait 2; status; power screen on; wait 5; status; quit")
off=$(echo "$out" | sed -n '/^power: .Screen. off/,/^power: .Screen. on/p')
check "a screen switched off is not captured" "$off" 'Screen. is switched off'
same "… and is no running source" "$(echo "$off" | grep -c 'status: source')" 0
check "switched on, it runs again" "$(echo "$out" | sed -n '/^power: .Screen. on/,$p')" 'Screen. Running, [1-9]'
same "… without asking again" "$(asked)" 1

echo "window mc-first" > "$SANDBOX/pick"
out=$(run --script "wait 4; select screen; choose; wait 4; status; delete; wait 1; quit")
check "choosing another replaces the picture" "$out" 'Screen. Running, [1-9]'
same "… and asks once more" "$(asked)" 2

echo cancel > "$SANDBOX/pick"
out=$(run --demo --script "wait 2; add screen; wait 4; status; quit")
check "a declined dialog ends as nothing chosen" "$out" 'Screen. Ended\("Nothing was chosen"\)'
same "… and is not shown a second time" "$(asked)" 3

echo "window mc-first" > "$SANDBOX/pick"
run --demo --script "wait 2; add window; wait 5; status; wait 5; status; wait 5; status; quit" > "$SANDBOX/resize.out" &
runner=$!
sleep 9.5; float mc-first; resize mc-first 700 400
sleep 5; resize mc-first 900 500
wait $runner
out=$(cat "$SANDBOX/resize.out")
check "a window is picked and runs" "$out" 'Window. Running, [1-9]'
check "it follows a first change of size" "$out" 'Window. Running.*picture Some\(\(700, 400\)\)'
check "… and a second one" "$out" 'Window. Running.*picture Some\(\(900, 500\)\)'
same "… without asking again" "$(asked)" 4

echo screen > "$SANDBOX/pick"
run --demo --script "wait 2; add screen; wait 5; status; wait 7; status; quit" > "$SANDBOX/end.out" &
runner=$!
# (not asked to stop: Hyprland's portal backend crashes on that)
sleep 9.5; kill -9 "$SANDBOX_PORTAL_BACKEND"
wait $runner
out=$(cat "$SANDBOX/end.out")
check "a screen runs" "$out" 'Screen. Running, [1-9]'
check "when the desktop ends the capture, the source says so" "$out" 'Screen. Ended\("The capture was ended."\)'
same "… and does not ask by itself" "$(asked)" 5

if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
