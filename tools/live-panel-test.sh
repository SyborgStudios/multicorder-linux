#!/bin/bash
# What the live panel got on 28 November 2026, end to end with the pointer and the keyboard:
# snapshots of the program picture (the camera button, Recording › Take Snapshot, Ctrl+Alt+S,
# while recording, with no folder chosen yet), the mirrored preview of a virtual camera (the
# picture, the button, and that selecting and dragging follow what is seen), the eye that hides a
# picture and shows it again, the two Smart Cut templates that follow whoever speaks, and the
# microphone of the person in a camera's picture. Runs on the throwaway desktop of
# capture-sandbox.sh, whose file dialogs are answered by tools/dialog-answers.py – two minutes:
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/live-panel-test.sh
#
# Also the desktop's global shortcuts, pressed "from another app" through the compositor.
# Needs ffmpeg and ffprobe, to look into the pictures. Who is shown when somebody speaks is
# tools/voices-test.sh.
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
for tool in ffmpeg ffprobe; do command -v $tool > /dev/null || { echo "$tool is needed to look into the pictures" >&2; exit 2; }; done
[ -e "$SANDBOX/dialog" ] || { echo "the sandbox has no file dialogs (python-dbus and PyGObject are needed)" >&2; exit 2; }
export MULTICORDER_LANG=en
# The folder comes from the settings, as on a desktop: none is given from outside.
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
same() { # what is expected, a value, the value it must have
    if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1 ($2, expected $3)"; failures=$((failures + 1)); fi
}
within() { # what is expected, a number, the least and the most it may be
    if awk -v v="$2" -v a="$3" -v b="$4" 'BEGIN { exit !(v != "" && v >= a && v <= b) }'; then echo "ok    $1 ($2)"; else echo "FAIL  $1 ($2, expected $3 … $4)"; failures=$((failures + 1)); fi
}
answer() { printf '%s\n' "$@" > "$SANDBOX/dialog"; }
folder_is() { mkdir -p "$SANDBOX/config/multicorder"; printf '{"recordingsFolder": "%s"}' "$1" > "$SANDBOX/config/multicorder/settings.json"; }
forget_folder() { rm -f "$SANDBOX/config/multicorder/settings.json"; }
run() { timeout 120 "$app" "$@" 2>&1; echo "ended with $?"; }
fresh() { rm -rf "$SANDBOX/data/multicorder"; }
# The colour of one point of a picture: "R G B"
pixel() { ffmpeg -loglevel error -i "$1" -vf "crop=1:1:$2:$3" -frames:v 1 -f rawvideo -pix_fmt rgb24 - 2> /dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //'; }
# What a colour of the test picture's bars is called
colour() {
    read -r r g b <<< "$1"
    if [ -z "${b:-}" ]; then echo none
    elif [ "$r" -gt 150 ] && [ "$g" -gt 150 ] && [ "$b" -gt 150 ]; then echo grey
    elif [ "$b" -gt 130 ] && [ "$r" -lt 70 ] && [ "$g" -lt 70 ]; then echo blue
    else echo "other($r $g $b)"; fi
}
size() { ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 "$1" 2> /dev/null; }
snapshots() { find "$1" -name '*.png' 2> /dev/null | sort; }
# The place of a picture in an arrangement, from a status line: x, or x + width
place() { echo "$1" | grep "status: “$2” places" | tail -1 | sed -n "s/.*[[;] *$3 \([0-9.]*\),\([0-9.]*\) \([0-9.]*\)×\([0-9.]*\).*/\1 \3/p" | awk -v what="$4" '{ print (what == "x") ? $1 : $1 + $2 }'; }

# Where things are in the sandbox's window (1058 × 692 points)
camera_button="click 328 421"; mirror_button="click 307 421"
menu_recording="click 185 13"; menu_snapshot="click 200 180"
# … and with the program picture across the whole window (it then spans 38…1020 × 124…676)
big_mirror="click 951 102"; big_camera="click 972 102"

mkdir -p "$SANDBOX/takes" "$SANDBOX/shots"
folder_is "$SANDBOX/takes"

echo "== A snapshot with the camera button of the live panel"
out=$(run --demo --script "wait 2.5; $camera_button; idle; wait 0.5; shot $SANDBOX/shots/notice.png; status; quit")
check "the app ran to its end" "$out" "ended with 0"
check "the button saves a picture" "$out" "^snapshot: $SANDBOX/takes/Example/Recording 20[0-9-]* [0-9-]*\.png"
first=$(snapshots "$SANDBOX/takes/Example" | head -1)
same "it is in the project's folder, next to where the takes go" "$(snapshots "$SANDBOX/takes" | wc -l)" "1"
same "it is a PNG the size of the output" "$(size "${first:-none}")" "1920,1080"
same "it shows the program picture: the test picture's grey bar on the left" "$(colour "$(pixel "${first:-none}" 130 300)")" grey
same "… and its blue bar on the right" "$(colour "$(pixel "${first:-none}" 1790 300)")" blue
check "the project remembers its folder" "$out" "the project's Some\(\"$SANDBOX/takes/Example\"\)"

echo "== The menu, the key, two at once, and while recording"
out=$(run --demo --script "dialogs on; wait 2.5; $menu_recording; $menu_snapshot; idle; key ctrl+alt+s; idle; snapshot; snapshot; idle; status; record; wait 2; key ctrl+alt+s; idle; wait 1.5; stop; idle; cut; quit")
check "the app ran to its end" "$out" "ended with 0"
same "Recording › Take Snapshot, Ctrl+Alt+S, two at once and one while recording: five more pictures" "$(snapshots "$SANDBOX/takes/Example" | wc -l)" "6"
same "none of them wrote over another" "$(echo "$out" | grep -c '^snapshot: /')" "5"
check "two in the same second have names of their own" "$(snapshots "$SANDBOX/takes/Example")" " \(2\)\.png"
same "Ctrl+Alt+S is not taken for Ctrl+S or Save As" "$(echo "$out" | grep -c 'dialog: opened')" "0"
check "the take recorded meanwhile is whole" "$out" "take: $SANDBOX/takes/Example/Recording .*mp4 \(.*, 0 dropped\)"
same "every picture is whole" "$(for f in $(snapshots "$SANDBOX/takes/Example" | tr ' ' '?'); do size "$f"; done | sort -u)" "1920,1080"

echo "== A snapshot with no folder chosen yet"
forget_folder
mkdir -p "$SANDBOX/snaps"
answer "after 1" "$SANDBOX/snaps"
out=$(run --demo --script "dialogs on; wait 2.5; $camera_button; idle; idle; wait 0.3; status; quit")
check "the camera button asks for the recordings folder" "$out" "dialog: opened for RecordingsFolder\(Snapshot\("
check "… and takes the snapshot once it is chosen" "$out" "^snapshot: $SANDBOX/snaps/Example/Recording .*\.png"
check "the folder is the recordings folder from then on" "$out" "status: recordings folder Some\(\"$SANDBOX/snaps\"\)"
forget_folder
answer cancel
out=$(run --demo --script "dialogs on; wait 2.5; $camera_button; idle; wait 0.5; status; quit")
check "the dialog dismissed: the app goes on" "$out" "ended with 0"
same "… without a picture" "$(echo "$out" | grep -c '^snapshot: /')" "0"
check "… and without a folder" "$out" "status: recordings folder None"

echo "== An output with a folder of its own, and one with nothing to show"
mkdir -p "$SANDBOX/own"
answer "$SANDBOX/own"
out=$(run --demo --script "dialogs on; wait 2; select filerecorder; wait 0.5; click 827 523; idle; wait 0.5; $camera_button; idle; add stream; live stream; wait 0.5; $camera_button; wait 0.5; snapshot; idle; quit")
check "the output's own folder is where its snapshot goes" "$out" "^snapshot: $SANDBOX/own/Example/Recording .*\.png"
same "… without the recordings folder being asked for" "$(echo "$out" | grep -c 'RecordingsFolder')" "0"
check "an output with no picture connected has nothing to take" "$out" "snapshot: “Live Stream” has NO picture"
same "… and its button does nothing" "$(echo "$out" | grep -c '^snapshot: /')" "1"
folder_is "$SANDBOX/takes"

echo "== From any other app: the desktop's global shortcuts"
# The desktop only takes shortcuts from a program whose launcher entry it knows.
mkdir -p "$SANDBOX/data/applications"
cp "$root/packaging/com.syborgstudios.multicorder.desktop" "$SANDBOX/data/applications/"
global() { hyprctl dispatch "hl.dsp.global(\"com.syborgstudios.multicorder:$1\")" > /dev/null 2>&1 || hyprctl dispatch global "com.syborgstudios.multicorder:$1" > /dev/null 2>&1; }
fresh
timeout 60 "$app" --demo --script "dialogs off; wait 6; status; wait 3; status; wait 3; status; idle; cut; quit" > "$SANDBOX/global.out" 2>&1 &
pid=$!
for _ in $(seq 100); do grep -q "^dialogs:" "$SANDBOX/global.out" 2> /dev/null && break; sleep 0.1; done
sleep 3
known=$(hyprctl globalshortcuts 2> /dev/null | grep -c "com.syborgstudios.multicorder:")
global snapshot      # 3 s in: a picture, nothing recording
sleep 1.5
global record-stop   # 4.5 s: recording
sleep 0.7
global snapshot      # … and a picture of it
sleep 2.3
global pause         # 7.5 s: paused
sleep 2.5
global pause         # 10 s: on again
sleep 0.7
global record-stop   # 10.7 s: stopped
wait $pid
out="$(cat "$SANDBOX/global.out")
ended with $?"
same "the desktop is told all eight: record, pause, snapshot, five layouts" "$known" "8"
check "the app ran to its end" "$out" "ended with 0"
same "“snapshot” saves the program picture, recording or not" "$(echo "$out" | grep -c "^snapshot: $SANDBOX/takes/Example/Recording .*png")" "2"
states=$(echo "$out" | grep 'status: recording [tf]' | sed 's/status: recording \([a-z]*\), paused \([a-z]*\).*/\1-\2/' | tr '\n' ' ')
same "“record-stop” and “pause”: recording, paused, stopped" "$states" "true-false true-true false-false "
check "the take they made is whole" "$out" "take: $SANDBOX/takes/Example/Recording .*mp4 \(.*, 0 dropped\)"

echo "== A virtual camera is previewed mirrored"
fresh
"$root/target/release/examples/seed_project" "$SANDBOX/data" 1 camera > /dev/null 2>&1
out=$(run --script "wait 2.5; live virtualcamera; enlarge; wait 1; shot $SANDBOX/shots/mirrored.png; status; snapshot; idle; wait 4.5; $big_mirror; wait 0.6; shot $SANDBOX/shots/plain.png; status; $big_mirror; wait 0.4; status; $big_mirror; wait 0.4; status; quit")
check "the app ran to its end" "$out" "ended with 0"
check "mirrored unless switched off" "$(echo "$out" | grep 'preview mirrored' | head -1)" "preview mirrored true"
same "the live panel shows the test picture's blue bar on the left" "$(colour "$(pixel "$SANDBOX/shots/mirrored.png" 100 300)")" blue
same "… and its grey bar on the right" "$(colour "$(pixel "$SANDBOX/shots/mirrored.png" 950 300)")" grey
vcam=$(snapshots "$SANDBOX/takes/Measuring" | head -1)
same "the snapshot is the picture the meeting gets: grey on the left" "$(colour "$(pixel "${vcam:-none}" 130 300)")" grey
same "… blue on the right" "$(colour "$(pixel "${vcam:-none}" 1790 300)")" blue
check "the button next to the output's tabs switches it off, on, off" "$(echo "$out" | grep 'preview mirrored' | sed 's/.*preview mirrored //' | tr '\n' ' ')" "^true false true false"
same "switched off, the panel shows the picture as the others see it" "$(colour "$(pixel "$SANDBOX/shots/plain.png" 100 300)")" grey
out=$(run --script "wait 2; status; quit")
check "the choice is saved with the project" "$out" "preview mirrored false"

echo "== Selecting and dragging follow the mirrored picture"
# (each run from the same project: the app saves what a run leaves behind)
seeded() { fresh; "$root/target/release/examples/seed_project" "$SANDBOX/data" 1 camera > /dev/null 2>&1; }
start="wait 2.5; add camera; connect camera virtualcamera; live virtualcamera; layout side-by-side; enlarge; wait 0.8"
# (side by side the test picture is the left half of what is sent, the camera the right half)
seeded
out=$(run --script "$start; click 800 400; status; drag 800 400 700 400; status; shot $SANDBOX/shots/dragged.png; quit")
check "a click on the right half selects the picture seen there: the left one of the program" "$(echo "$out" | grep 'selected in the live panel' | head -1)" "Some\(\"Test Pattern 2\"\)"
within "dragged 100 points to the left on the screen, it moves right in the program" "$(place "$out" "Virtual Camera" "Test Pattern 2" x)" 0.07 0.12
seeded
out=$(run --script "$start; mirror off; click 800 400; status; drag 800 400 700 400; status; quit")
check "unmirrored, the same click selects the right one of the program" "$(echo "$out" | grep 'selected in the live panel' | head -1)" "Some\(\"Camera\"\)"
within "… and the same drag moves it left" "$(place "$out" "Virtual Camera" "Camera" x)" 0.38 0.43
# The corner seen at the top right of the mirrored picture is the program's top left
seeded
out=$(run --script "$start; layer 1; wait 0.3; drag 1016 128 916 188; status; quit")
check "the preview is mirrored for this" "$out" "preview mirrored true"
within "a corner dragged inwards takes the picture's edge along" "$(place "$out" "Virtual Camera" "Test Pattern 2" x)" 0.07 0.12
within "… while the opposite edge stays where it was" "$(place "$out" "Virtual Camera" "Test Pattern 2" right)" 0.495 0.505
# A corner is taken hold of where the pointer was pressed, not where the drag was noticed: pressed
# 7 points off the corner and moved fast, it still resizes instead of moving the picture
seeded
out=$(run --script "$start; mirror off; layer 2; wait 0.3; drag 534 129 634 189; status; quit")
within "a corner pressed a few points off and pulled fast resizes the picture" "$(place "$out" "Virtual Camera" "Camera" x)" 0.57 0.62
within "… its far edge staying put" "$(place "$out" "Virtual Camera" "Camera" right)" 0.995 1.005

echo "== The eye hides a picture and shows it again"
fresh
"$root/target/release/examples/seed_voices" "$SANDBOX/data" live unlinked > /dev/null 2>&1
eye="click 564 669"
out=$(run --script "wait 2; live filerecorder; smartcut off; layout side-by-side; layer 2; wait 0.3; scroll 520 600 -600; wait 0.4; status; $eye; wait 0.4; shot $SANDBOX/shots/hidden.png; status; $eye; wait 0.4; status; quit")
check "the app ran to its end" "$out" "ended with 0"
hides=$(echo "$out" | grep 'status: “Podcast” arranges' | sed 's/.*hides \[\([^]]*\)\].*/[\1]/' | tr '\n' ' ')
same "shown, hidden by the eye, shown again by the same button" "$hides" "[] [Ben] [] "
same "the hidden picture stays selected, its settings in view" "$(echo "$out" | grep -c 'selected in the live panel Some("Ben")')" "3"
places=$(echo "$out" | grep 'status: “Podcast” places' | sort -u | wc -l)
same "it comes back where it was" "$places" "1"

echo "== Smart Cut that follows whoever speaks, and whose microphone is whose"
fresh
"$root/target/release/examples/seed_voices" "$SANDBOX/data" live unlinked > /dev/null 2>&1
out=$(run --script "wait 2; live filerecorder; smartcut off; wait 0.4; click 525 509; wait 0.5; click 562 480; wait 0.4; status; shot $SANDBOX/shots/unlinked.png; click 560 593; wait 0.5; click 575 535; wait 0.5; status; shot $SANDBOX/shots/linked.png; select camera; wait 0.4; click 960 423; wait 0.5; click 948 520; wait 0.4; status; click 960 423; wait 0.5; click 948 452; wait 0.4; status; quit")
check "the app ran to its end" "$out" "ended with 0"
check "the menu in the live panel offers “Whoever Speaks Big, Everyone Else Small”" "$out" "smart cut Some\(SpeakerWithEveryone\)"
voices=$(echo "$out" | grep 'status: “Anna” speaks with' | sed 's/.*speaks with //' | tr '\n' ' ')
same "Anna's microphone: none, hers from the live panel, Ben's from the inspector, none again" "$voices" 'None Some("Anna'"'"'s Microphone") Some("Ben'"'"'s Microphone") None '
out=$(run --script "wait 2; status; quit")
check "the template is saved with the project" "$out" "smart cut Some\(SpeakerWithEveryone\)"

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
