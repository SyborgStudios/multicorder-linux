#!/bin/bash
# The Flatpak as somebody gets it who installs the bundle – tried inside its sandbox, where the
# app sees neither your folders nor the desktop's dialogs directly: the selftest; a first
# recording of two files at once into a folder that is asked for and lies outside the sandbox
# (it comes in through the document portal); snapshots, by the app's own button step and by the
# global shortcut; Save As, Open and Import; a screen through the share dialog; the virtual
# camera and microphone as seen from outside; an output that joins a running take, "Normalize
# Audio" and a new project with its folder. Runs on the throwaway desktop of
# capture-sandbox.sh, with a home folder of its own, so the installed app's projects and
# settings – yours – are neither read nor written, and it may run while your app is open.
# About four minutes:
#
#   flatpak install --user dist/multicorder.flatpak
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/flatpak-test.sh
#
# FLATPAK_USER_DIR, set for capture-sandbox.sh: the Flatpak installation to run from, if not
# yours (~/.local/share/flatpak) – a new, empty one that the bundle was installed into shows
# what somebody gets who never had the runtime. EXPECT_VERSION: the version the bundle has to
# name. FLATPAK_TEST_LOG: a file that gets everything the app says, to read after a failure.
#
# Needs: flatpak, ffprobe, pw-cli, pactl, and the trial programs built (for the project it
# starts on).
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
ID=com.syborgstudios.multicorder
for tool in flatpak ffprobe pw-cli pactl; do
    command -v "$tool" > /dev/null || { echo "flatpak-test: $tool is needed" >&2; exit 2; }
done
[ -e "$SANDBOX/dialog" ] || { echo "the sandbox has no file dialogs (python-dbus and PyGObject are needed)" >&2; exit 2; }
seed=$root/target/release/examples/seed_project
[ -x "$seed" ] || { echo "no $seed (cargo build --release --workspace --bins --examples)" >&2; exit 2; }

real_home=$(getent passwd "$(id -u)" | cut -d: -f6)
[ -n "$real_home" ] && [ -d "$real_home" ] || { echo "flatpak-test: no home folder found" >&2; exit 2; }
# (capture-sandbox.sh keeps the Flatpak installation the real one, or the one it was given)
installation=${FLATPAK_USER_DIR:?}
[ -d "$installation/app/$ID" ] || { echo "flatpak-test: $ID is not installed in $installation" >&2; exit 2; }
# A home of its own for the app: Flatpak keeps an app's data under ~/.var/app, and cannot be
# told another place. Not under /tmp or the runtime directory – the sandbox has its own of both.
work=$real_home/.cache/multicorder-flatpak-test
# (that folder is emptied here and at the end: an installation to try must not lie in it)
case "$installation/" in "$work"/*) echo "flatpak-test: FLATPAK_USER_DIR lies in $work, which this test empties – put the installation somewhere else" >&2; exit 2 ;; esac
rm -rf "$work"
home=$work/home
data=$home/.var/app/$ID/data
config=$home/.var/app/$ID/config
mkdir -p "$data/shots" "$home/projects"
# PipeWire's socket where a Flatpak looks for it (the sandbox itself is pointed at it by a variable)
[ -e "$XDG_RUNTIME_DIR/pipewire-0" ] || ln -s "${PIPEWIRE_RUNTIME_DIR:?}/pipewire-0" "$XDG_RUNTIME_DIR/pipewire-0"
export MULTICORDER_LANG=en
unset MULTICORDER_RECORDINGS

failures=0
check() { # what is expected, the text to look in, a pattern it must contain
    if echo "$2" | grep -qE -- "$3"; then
        echo "ok    $1"
    else
        echo "FAIL  $1"
        echo "$2" | tail -6 | sed 's/^/          /'
        failures=$((failures + 1))
    fi
}
same() { # what is expected, a value, the value it must have
    if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1 ($2, expected $3)"; failures=$((failures + 1)); fi
}
answer() { printf '%s\n' "$@" > "$SANDBOX/dialog"; }
last_asked() { tail -1 "$SANDBOX/dialog.log"; }
# On a real desktop the runtime directory is the same folder inside a Flatpak and outside it
# (/run/user/<uid>), and the portal counts on that: a folder chosen in the dialog comes to the
# app as <runtime>/doc/<id>/<name>. The throwaway desktop's runtime directory is somewhere else,
# so inside the Flatpak that same path is made to lead to the Flatpak's own, before the app
# starts – the app itself, its permissions and the portal are as installed.
inside='outside=$1; shift
mkdir -p "$outside" || exit 97
for entry in "$XDG_RUNTIME_DIR"/* "$XDG_RUNTIME_DIR"/.[!.]*; do
    name=${entry##*/}
    # (what Flatpak put there itself stays: it insists on its own next time)
    [ -e "$entry" ] && [ ! -e "$outside/$name" ] && [ ! -L "$outside/$name" ] && ln -s "$entry" "$outside/$name"
done
XDG_RUNTIME_DIR=$outside exec multicorder "$@"'
app() {
    { env HOME="$home" timeout 150 flatpak run --user --command=sh "$ID" -c "$inside" sh "$XDG_RUNTIME_DIR" "$@" 2>&1; echo "ended with $?"; } \
        | tee -a "${FLATPAK_TEST_LOG:-/dev/null}"
}
cameras() { pw-cli ls Node 2> /dev/null | grep -c 'node.name = "multicorder-camera"'; }
microphones() { pactl list short sources 2> /dev/null | grep -c 'multicorder-microphone'; }
seeded() { rm -rf "$data/multicorder"; "$seed" "$data" "$@" > /dev/null; }
no_crash() { # name
    if [ -n "$(find "$home/.var/app/$ID" -name crash.log 2> /dev/null)" ]; then
        echo "FAIL  $1: something panicked"
        find "$home/.var/app/$ID" -name crash.log -exec head -4 {} \; | sed 's/^/          /'
        find "$home/.var/app/$ID" -name crash.log -delete
        failures=$((failures + 1))
    else
        echo "ok    $1: nothing panicked"
    fi
}
picture() { ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height -of csv=p=0 "$1" 2> /dev/null; }
seconds() { ffprobe -v error -show_entries format=duration -of csv=p=0 "$1" 2> /dev/null; }

# Where the buttons are in the sandbox's window (1058 × 692 points)
record="click 453 49"; stop="click 529 49"
menu_file="click 18 13"; menu_open="click 33 112"; menu_save_as="click 42 168"
# "Save the changes?" before another project is opened: Save 529 362, Don't Save 529 390, Cancel 529 418
dont_save="click 529 390"

echo "== The bundle"
out=$(app --version)
check "it starts and names its version" "$out" "^Multicorder ${EXPECT_VERSION:-[0-9]+\.[0-9]+\.[0-9]+}\$"

echo "== Selftest"
out=$(app --selftest)
check "it ends well" "$out" "ended with 0"
check "the graphics card draws" "$out" "^Graphics: .*\((Vulkan|OpenGL)\)"
check "there is an encoder for H.264 and one for AAC" "$(echo "$out" | grep -c -E '^(H.264|AAC) encoder: [a-z0-9_]+')" "^2\$"
check "no picture is dropped" "$out" "\(6\.00 s, 0 dropped\)"
check "… and all of them arrive" "$out" "Pictures: 1(79|80) of 180"
same "nothing is missing for recording, capture, streaming or guests" "$(echo "$out" | grep -c 'Missing for')" "0"
worst=$(echo "$out" | sed -n 's/.*Median *\([+-][0-9]*\) ms.*/\1/p' | tr -d '+' | sed 's/^-//' | sort -n | tail -1)
check "picture and sound within 5 ms of each other" "three medians, the widest ${worst:-none} ms" "widest [0-5] ms"
echo "      $(echo "$out" | grep -E '^(Graphics|H.264 encoder|AAC encoder|Pictures):' | tr '\n' ' ')"

echo "== A first recording: two files at once, the folder asked for"
seeded 2
chosen="$home/Shows and Takes"
mkdir -p "$chosen"
answer "after 2" "$chosen"
out=$(app --script "dialogs on; wait 3; $record; wait 1; status; idle; wait 5; status; snapshot; idle; wait 1; $stop; idle; cut; quit")
check "the app ran to its end" "$out" "ended with 0"
check "Record asks for the recordings folder" "$out" "dialog: opened for RecordingsFolder\(Record\)"
check "the desktop's dialog is asked for a folder" "$(last_asked)" "open \| Choose the folder for your recordings.*folder True"
check "meanwhile the window says it is waiting" "$out" "a dialog is open: true"
check "the answer starts the recording" "$out" "status: recording true"
takes=$(find "$chosen" -name '*.mp4' | sort)
same "two films are in the chosen folder, outside the sandbox" "$(echo "$takes" | grep -c .)" "2"
check "the app names both, none with a dropped picture" "$(echo "$out" | grep -c -E '^take: .*\.mp4 \(.*, 0 dropped\)$')" "^2\$"
while IFS= read -r take; do
    [ -n "$take" ] || continue
    check "$(basename "$take"): H.264 in 1080p" "$(picture "$take")" "^h264,1920,1080"
    check "… five to seven seconds long" "$(seconds "$take")" "^[5-7]\."
done <<< "$takes"
check "the folder comes in through the document portal" "$out" "status: recordings folder Some\(\"$XDG_RUNTIME_DIR/doc/[^/]+/Shows and Takes\"\)"
check "… and is shown where it really is" "$out" "status: the recordings folder is shown as \"~/Shows and Takes\""
check "… and remembered" "$(cat "$config/multicorder/settings.json" 2> /dev/null)" "recordingsFolder"
snap=$(find "$chosen" -name '*.png' | head -1)
check "the snapshot taken while recording is next to the films" "$out" "^snapshot: .*\.png"
check "… a PNG in 1080p" "$(picture "${snap:-none}")" "^png,1920,1080"
no_crash "the first recording"

echo "== Record again"
before=$(wc -l < "$SANDBOX/dialog.log")
out=$(app --script "dialogs on; wait 3; $record; wait 3; status; $stop; idle; quit")
check "records at once" "$out" "status: recording true"
same "nobody is asked a second time" "$(wc -l < "$SANDBOX/dialog.log")" "$before"
same "four films now" "$(find "$chosen" -name '*.mp4' | wc -l)" "4"

echo "== A snapshot from any app (the global shortcut)"
shortcuts=
app --script "wait 12; status; quit" > "$SANDBOX/shortcut.out" &
for _ in $(seq 40); do
    shortcuts=$(hyprctl globalshortcuts 2> /dev/null)
    echo "$shortcuts" | grep -q "$ID:snapshot" && break
    sleep 0.25
done
check "the desktop knows the app's shortcuts" "$shortcuts" "$ID:snapshot"
check "… all eight of them" "$(echo "$shortcuts" | grep -c "^$ID:")" "^8\$"
sleep 3
before=$(find "$chosen" -name '*.png' | wc -l)
hyprctl dispatch "hl.dsp.global(\"$ID:snapshot\")" > /dev/null 2>&1 || hyprctl dispatch global "$ID:snapshot" > /dev/null 2>&1
wait
out=$(cat "$SANDBOX/shortcut.out")
check "the app ran to its end" "$out" "ended with 0"
check "pressed, it takes a snapshot" "$out" "^snapshot: .*\.png"
same "one more picture in the folder" "$(find "$chosen" -name '*.png' | wc -l)" "$((before + 1))"

echo "== Save As …, Open … and Import … (they ended the program up to 0.2.0)"
answer "$home/projects/My Show.multicorder"
out=$(app --script "dialogs on; wait 3; $menu_file; $menu_save_as; idle; wait 0.5; status; quit")
check "Save As asks for a file, suggesting the project's name" "$(last_asked)" "save \| Save the Project.*name Measuring.multicorder.*filters Multicorder"
check "the project is on the disk outside" "$(ls "$home/projects")" "^My Show.multicorder\$"
check "… and the app carries on under that name" "$out" "status: project “My Show”"
# The dialog hands a Flatpak the one file that was named, and next to it nothing can be kept.
# A name typed without the ending: the dialog comes once more, suggesting the name with it –
# and whoever sits there presses Save.
answer "after 2" "$home/projects/No Ending"
before=$(wc -l < "$SANDBOX/dialog.log")
app --script "dialogs on; wait 3; $menu_file; $menu_save_as; idle; wait 0.5; status; quit" > "$SANDBOX/ending.out" &
for _ in $(seq 120); do
    [ "$(wc -l < "$SANDBOX/dialog.log")" -gt "$before" ] && break
    sleep 0.25
done
answer "$home/projects/No Ending.multicorder"
wait
out=$(cat "$SANDBOX/ending.out")
check "a name typed without the ending: the dialog comes once more" "$out" "^saved: NOT yet, asking again for “No Ending.multicorder”"
check "… suggesting the name with its ending" "$(last_asked)" "save \| Save the Project.*name No Ending.multicorder"
check "saved under it, the project is on the disk outside – and nothing else is" "$(ls -A "$home/projects" | sort | tr '\n' '|')" "^My Show.multicorder\|No Ending.multicorder\|\$"
check "… and the app carries on under that name" "$out" "status: project “No Ending” in Some"
seeded 1
answer "$home/projects/My Show.multicorder"
out=$(app --script "dialogs on; wait 3; status; $menu_file; $menu_open; idle; wait 1; $dont_save; wait 1; status; quit")
check "Open asks for a project file" "$(last_asked)" "open \| Open a Project.*filters Multicorder"
check "… and what to do with the open project's work, which is in no file" "$out" "^open: asking what to do with the open project's unsaved work"
check "the project is the one opened" "$(echo "$out" | grep 'status: project' | tail -1)" "status: project “My Show”"
check "… with both its files" "$(echo "$out" | grep -c 'status: node “File 2” (FileRecorder)')" "^1\$"
answer cancel
out=$(app --script "dialogs on; wait 3; $menu_file; $menu_open; idle; wait 0.5; status; quit")
check "a dialog dismissed leaves the app as it was" "$out" "ended with 0"
seeded 1
answer "$(echo "$takes" | head -1)"
out=$(app --script "dialogs on; wait 3; mode edit; wait 0.7; click 205 143; idle; wait 1.5; quit")
check "Import asks for files" "$(last_asked)" "open \| Choose videos, sounds or pictures for the edit"
check "the film is in the edit's media" "$out" "edit: .* 1 media file\(s\)"
no_crash "the dialogs"

echo "== A screen through the share dialog"
seeded 1
echo screen > "$SANDBOX/pick"
before=$(wc -l < "$SANDBOX/picker.log")
out=$(app --script "wait 3; add screen; wait 6; status; quit")
check "the share dialog is asked" "$(( $(wc -l < "$SANDBOX/picker.log") - before ))" "^[1-9]"
check "the screen is picked and delivers pictures" "$out" 'Screen. Running, [1-9][0-9]* pictures'
no_crash "the screen"

echo "== The virtual camera and microphone, seen from outside"
seeded 1 camera
# (counted against what is there already: your own Multicorder may be offering its camera)
cameras_before=$(cameras); microphones_before=$(microphones)
app --script "wait 14; status; quit" > "$SANDBOX/camera.out" &
camera=; microphone=
for _ in $(seq 40); do
    camera=$(cameras); microphone=$(microphones)
    [ "$camera" -gt "$cameras_before" ] && [ "$microphone" -gt "$microphones_before" ] && break
    sleep 0.25
done
same "“Multicorder Camera” is a camera on the desktop" "$camera" "$((cameras_before + 1))"
same "“Multicorder Microphone” is a microphone on the desktop" "$microphone" "$((microphones_before + 1))"
wait
out=$(cat "$SANDBOX/camera.out")
check "the app ran to its end" "$out" "ended with 0"
check "the app offers its microphone" "$out" "status: virtual microphone Some"
sleep 1
same "both are gone with the app" "$(cameras) $(microphones)" "$cameras_before $microphones_before"
no_crash "the virtual camera"

echo "== An output joins the take, the take is normalized, a new project gets a folder of its own"
# (inside the sandbox the recordings folder is the document portal's: the file of an output that
# joins, the reading of a take to measure it and a new project's folder all go through it)
seeded 1
films_before=$(find "$chosen/Measuring" -name '*.mp4' | wc -l)
out=$(app --script "wait 3; record; wait 2; add filerecorder; connect testtone filerecorder#2; wait 1.2; connect testpattern filerecorder#2; wait 0.4; status; wait 2.5; stop; idle; cut; idle; normalize loudness -16 each; idle; status; newproject; wait 0.5; type Measuring; wait 0.3; key enter; wait 0.8; status; add testpattern; add filerecorder; connect testpattern filerecorder; wait 1; record; wait 2.5; stop; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "nothing was complained about" "$(echo "$out" | grep -c '^notice: ')" "0"
check "an output added while recording writes a file of its own, from where it joined" "$out" "^status: writing “Recording .*\.mp4” for “Recording” from [34]\.[0-9]+ s into the take"
joined=$(find "$chosen/Measuring" -name 'Recording *.mp4' | head -1)
check "… which is in the project's folder, outside the sandbox: H.264 in 1080p" "$(picture "${joined:-none}")" "^h264,1920,1080"
check "… two to four seconds long" "$(seconds "${joined:-none}")" "^[23]\."
same "… next to the take's first file and the sound it began with" "$(( $(find "$chosen/Measuring" -name '*.mp4' | wc -l) - films_before )) $(find "$chosen/Measuring" -name 'Recording *.m4a' | wc -l)" "2 1"
check "“Cut Now” puts it where it joined" "$out" "^status: edit track [0-9]+ Video “Recording” [34]\.[0-9]+–"
check "the take is read to be measured, and its clip set" "$out" "^normalized: 1 changed, 0 skipped, 0 limited, 0 over full scale"
check "… to −16 LUFS from about −25" "$out" "^status: edit track [0-9]+ Audio “File 1” .*, \+(8|9|10)\.[0-9] dB\$"
check "a new project under a name that has recordings gets a number, and a folder through the portal" "$out" "^newproject: “Measuring 2”, 0 node\(s\), recordings into Some\(\"$XDG_RUNTIME_DIR/doc/[^/]+/Shows and Takes/Measuring 2\"\)"
same "its first take is in that folder, outside the sandbox" "$(find "$chosen/Measuring 2" -name '*.mp4' 2> /dev/null | wc -l)" "1"
no_crash "joining, normalizing, a new project"

echo "== The icon in the panel"
# The sandbox lets the app talk to the panel's watcher and nothing more of org.kde: the icon has
# to answer under the app's own connection, not under a name it would need leave to own. A
# stand-in for the panel (tools/tray-watcher.py) notes who registers and asks the icon for its id.
: > "$SANDBOX/tray.log"
python3 "$root/tools/tray-watcher.py" > "$SANDBOX/tray-watcher.log" 2>&1 &
watcher=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do grep -q '^watching$' "$SANDBOX/tray.log" && break; sleep 0.3; done
if grep -q '^watching$' "$SANDBOX/tray.log"; then
    seeded 1
    out=$(app --script "wait 5; quit")
    check "the app ran to its end" "$out" "ended with 0"
    tray=$(grep '^registered ' "$SANDBOX/tray.log" | head -1)
    check "the icon is announced to the panel" "$tray" "^registered "
    check "… under the app's own connection, with no name of its own" "$tray" "^registered (:[0-9.]+|/[A-Za-z/]+) by :[0-9.]+ "
    check "… and answers the panel that asks for it" "$tray" " – id [A-Za-z0-9._-]+\$"
    same "the bundle may own no name on the session bus" "$(flatpak info --user --show-permissions "$ID" 2> /dev/null | grep -c '=own')" "0"
    echo "          ${tray:-nothing was registered}"
else
    echo "skipped: the stand-in panel did not start (python-dbus and PyGObject are needed)"
    sed 's/^/          /' "$SANDBOX/tray-watcher.log" | tail -3
fi
kill $watcher 2> /dev/null

[ -n "${FLATPAK_TEST_KEEP:-}" ] || rm -rf "$work"
echo
if [ "$failures" -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit "$failures"
