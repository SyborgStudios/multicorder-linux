#!/bin/bash
# What the review before the repository went public (3 December 2026) found, end to end in the
# real app – each part is something that went wrong before:
#
# - Recording: cables set during a pause; an output that joins before a recordings folder is
#   chosen; an output whose picture is deleted, whose resolution is changed or whose separate
#   tracks change while it records (it goes on in a new file); a disk that runs full under one
#   file of a take (said at once, the other files whole, memory where it was).
# - Projects: "Open …" during a take; "Open …" over work that is in no project file (Save,
#   Don't Save, Cancel); "New Project" while the edit plays.
# - The interface: keys behind a dialog; renaming a node on the canvas; a stream key and the
#   server it was entered for.
# - The engine by itself: a stream key reaches only the server it was entered for.
#
# Runs on the throwaway desktop of capture-sandbox.sh, about five minutes. Nothing is heard.
# MULTICORDER=<another build> runs that one instead (one from before the fixes fails).
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/review-test.sh
#
# Needs ffprobe, python3 and unshare (util-linux; a file system of its own for the full disk).
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
examples=$root/target/release/examples
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
for tool in ffprobe python3 unshare; do command -v $tool > /dev/null || { echo "$tool is needed" >&2; exit 2; }; done
for example in seed_project stream_key; do [ -x "$examples/$example" ] || { echo "no $example (cargo build --release --examples)" >&2; exit 2; }; done
export MULTICORDER_LANG=en
mkdir -p "$SANDBOX/shots"
# Each part records into a folder of its own
recordings() { export MULTICORDER_RECORDINGS=$SANDBOX/$1; mkdir -p "$MULTICORDER_RECORDINGS"; }
failures=0
check() { # what is expected, the text to look in, a pattern it must contain
    if echo "$2" | grep -qE -- "$3"; then echo "ok    $1"; else echo "FAIL  $1"; echo "$2" | tail -6 | sed 's/^/          /'; failures=$((failures + 1)); fi
}
same() { # what is expected, a value, the value it must have
    if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1 ($2, expected $3)"; failures=$((failures + 1)); fi
}
run() { timeout 150 "$app" "$@" 2>&1; echo "ended with $?"; }
seed() { rm -rf "$SANDBOX/data/multicorder"; "$examples/seed_project" "$SANDBOX/data" 1 > /dev/null 2>&1; }
streams() { ffprobe -v error -show_entries stream=codec_type -of csv=p=0 "$1" 2> /dev/null | sort | tr '\n' ' '; }
answer() { printf '%s\n' "$@" > "$SANDBOX/dialog"; }
small_files() { find "$1" -type f -size -4k | wc -l; }

echo "== Two cables set one after the other while the take is paused"
recordings pausing
seed
out=$(run --script "wait 3; record; wait 2; pause; wait 0.4; add filerecorder; connect testpattern filerecorder#2; wait 0.6; connect testtone filerecorder#2; wait 0.6; status; pause; wait 2; stop; idle; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "the take has two files: the first output's and the joined one's" "$(echo "$out" | grep -c '^take: ')" "2"
same "no empty container is left in the folder" "$(small_files "$MULTICORDER_RECORDINGS")" "0"
joined=$(echo "$out" | sed -n 's/^take: \(.*Recording 20.*\.mp4\) (.*/\1/p' | tail -1)
same "the joined output's file has picture and sound" "$(streams "${joined:-none}")" "audio video "
echo "$out" | grep -E '^take: |^status: writing' | sed 's/^/          /'

echo "== An output that joined during a pause, the take stopped before it went on"
recordings paused-stop
seed
out=$(run --script "wait 3; record; wait 2; pause; wait 0.4; add filerecorder; connect testpattern filerecorder#2; wait 0.8; stop; idle; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "the take has the one file that recorded" "$(echo "$out" | grep -c '^take: ')" "1"
same "no empty container is left in the folder" "$(small_files "$MULTICORDER_RECORDINGS")" "0"
echo "$out" | grep -E '^take: ' | sed 's/^/          /'

echo "== Backspace behind the question for a new project's name"
recordings keys
seed
out=$(run --script "wait 3; select testpattern; status; newproject; wait 0.6; shot $SANDBOX/shots/question.png; click 450 ${TITLE_Y:-300}; wait 0.3; key backspace; wait 0.3; shot $SANDBOX/shots/question-after.png; key escape; wait 0.5; status; quit")
check "the app ran to its end" "$out" "ended with 0"
before=$(echo "$out" | grep '^status: node ' | sort -u | wc -l)
nodes_then=$(echo "$out" | awk '/^status: mode/ { n++ } n == 0 && /^status: node / { a++ } n == 1 && /^status: node / { b++ } END { print a "→" b }')
check "the canvas behind the question keeps its nodes" "$nodes_then" "^([0-9]+)→\1$"
echo "          nodes before → after: $nodes_then ($before different lines)"

echo "== A new project while the edit plays"
recordings playing
seed
out=$(run --script "wait 3; record; wait 4; stop; idle; cut; idle; wait 0.5; mode edit; wait 0.6; key space; wait 0.7; status; newproject; wait 0.5; type Next; wait 0.2; key enter; wait 1.5; status; quit")
check "the app ran to its end" "$out" "ended with 0"
players=$(echo "$out" | grep "^status: the edit's player" | tr '\n' '|')
check "the edit played before" "$players" "^status: the edit's player is playing"
check "… and stands still at the start in the new project" "$players" "\|status: the edit's player is standing at 0\.00 s\|$"
echo "          $players"

if [ -e "$SANDBOX/dialog" ]; then
    echo "== “Open …” answered while a take runs"
    recordings opening
    seed
    mkdir -p "$SANDBOX/other"
    cp "$SANDBOX/data/multicorder/Projects/Current.multicorder" "$SANDBOX/other/Other.multicorder"
    answer "after 1" "$SANDBOX/other/Other.multicorder"
    out=$(run --script "dialogs on; wait 3; status; record; wait 2; open; wait 3; status; wait 1; stop; idle; cut; idle; quit")
    check "the app ran to its end" "$out" "ended with 0"
    names=$(echo "$out" | sed -n 's/^status: project “\([^”]*\)”.*/\1/p' | tr '\n' '|')
    check "the project that records stays open" "$names" "^([^|]+)\|\1\|$"
    check "… and the app says why" "$out" "^opened: NOT, a take is in progress"
    same "the take's one file runs to the end" "$(echo "$out" | grep -c '^take: ')" "1"
    echo "          projects: $names"

    echo "== An output that joins a take with no recordings folder chosen yet"
    unset MULTICORDER_RECORDINGS
    rm -f "$SANDBOX/config/multicorder/settings.json"
    seed
    mkdir -p "$SANDBOX/own" "$SANDBOX/late"
    python3 - "$SANDBOX/data/multicorder/Projects/Current.multicorder" "$SANDBOX/own" << 'EOF'
import json, sys
path, folder = sys.argv[1], sys.argv[2]
project = json.load(open(path))
for node in project["nodes"]:
    if "file" in str(node.get("kind", "")).lower():
        node.setdefault("settings", {}).setdefault("fileRecorder", {})["folder"] = folder
json.dump(project, open(path, "w"))
EOF
    answer "after 1" "$SANDBOX/late"
    out=$(run --script "dialogs on; wait 3; record; wait 2; add filerecorder; connect testpattern filerecorder#2; wait 1; status; shot $SANDBOX/shots/waiting-for-folder.png; choosefolder; wait 3; status; shot $SANDBOX/shots/folder-chosen.png; wait 2; stop; idle; cut; idle; quit")
    check "the app ran to its end" "$out" "ended with 0"
    check "the first output records into its own folder" "$out" "^status: writing “File 1 .*” for “File 1” from 0\.00 s"
    check "the joined output is told to wait for a folder" "$out" "^notice: Recording: Choose a folder for your recordings"
    same "… told once" "$(echo "$out" | grep -c '^notice: ')" "1"
    writing=$(echo "$out" | awk '/^status: mode/ { n++ } /^status: writing/ { c[n + 0]++ } END { print c[0] + 0 "→" c[1] + 0 }')
    same "it writes nothing while it waits, and a file once the folder is chosen" "$writing" "1→2"
    same "the take has both files" "$(echo "$out" | grep -c '^take: ')" "2"
    check "the joined output's file is in the folder chosen during the take" "$out" "^take: $SANDBOX/late/.*Recording .*\.mp4 \("
    echo "$out" | grep -E '^take: |^notice: ' | sed 's/^/          /'
else
    echo "skipped: the sandbox has no file dialogs"
fi

video_width() { ffprobe -v error -select_streams v:0 -show_entries stream=width -of csv=p=0 "$1" 2> /dev/null; }
audio_streams() { ffprobe -v error -select_streams a -show_entries stream=index -of csv=p=0 "$1" 2> /dev/null | wc -l; }
length() { ffprobe -v error -show_entries format=duration -of csv=p=0 "$1" 2> /dev/null; }
take_files() { echo "$out" | sed -n 's/^take: \(.*\) ([0-9.]* s, .*/\1/p'; }

echo "== The only picture of an output is deleted while it records"
recordings picture-gone
seed
out=$(run --script "wait 3; record; wait 3; select testpattern; delete; wait 3; status; stop; idle; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "the output went on in a second file" "$(take_files | wc -l)" "2"
first=$(take_files | grep '\.mp4$' | head -1); second=$(take_files | grep -v '\.mp4$' | head -1)
same "the first file has picture and sound" "$(streams "${first:-none}")" "audio video "
same "the second has the sound that went on" "$(streams "${second:-none}")" "audio "
total=$(echo "$out" | sed -n 's/^stop: after \([0-9.]*\) s.*/\1/p')
check "together they are as long as the take" "$(python3 -c "print('ok' if abs(${total:-0} - $(length "${first:-none}" || echo 0) - $(length "${second:-none}" || echo 0)) < 0.4 else 'apart')" 2>&1)" "^ok$"
echo "$out" | grep -E '^take: |^stop: ' | sed 's/^/          /'

echo "== An output's resolution is changed while it records"
recordings resolution
seed
out=$(run --script "wait 3; record; wait 3; select filerecorder; resolution 720; wait 3; stop; idle; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "the output went on in a second file" "$(take_files | wc -l)" "2"
widths=$(take_files | while read -r f; do video_width "$f"; done | tr '\n' ' ')
same "each file has the size it was recorded in" "$widths" "1920 1280 "
same "no picture was left out" "$(echo "$out" | grep -c '^take: .* 0 dropped)$')" "2"
echo "$out" | grep -E '^take: ' | sed 's/^/          /'

echo "== Separate sound tracks, and a second sound joins while recording"
recordings separate
seed
python3 - "$SANDBOX/data/multicorder/Projects/Current.multicorder" << 'PYEOF'
import json, sys
project = json.load(open(sys.argv[1]))
for node in project["nodes"]:
    if "file" in str(node.get("kind", "")).lower():
        node.setdefault("settings", {}).setdefault("fileRecorder", {})["audioTracks"] = "separate"
json.dump(project, open(sys.argv[1], "w"))
PYEOF
out=$(run --script "wait 3; record; wait 3; add testtone; connect testtone#2 filerecorder#1; wait 3; stop; idle; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "the output went on in a second file" "$(take_files | wc -l)" "2"
tracks=$(take_files | while read -r f; do audio_streams "$f"; done | tr '\n' ' ')
same "the first file has one sound track, the second one for each sound" "$tracks" "1 2 "
echo "$out" | grep -E '^take: ' | sed 's/^/          /'

echo "== Renaming a node on the canvas"
recordings renaming
seed
out=$(run --script "wait 3; doubleclick 385 127; wait 0.4; type Voice; wait 0.3; click 262 330; wait 0.5; status; doubleclick 385 127; wait 0.4; type Zzz; wait 0.3; key escape; wait 0.5; status; quit")
check "the app ran to its end" "$out" "ended with 0"
names=$(echo "$out" | grep -o '^status: source “[^”]*Tone[^”]*”' | sed 's/status: source //' | tr '\n' ' ')
check "a click beside the field takes the name typed" "$names" "^“[^”]*Voice[^”]*” "
check "Escape leaves the name as it was" "$names" " “[^”Z]*Voice[^”Z]*” $"
echo "          the tone's name after each try: $names"

if [ -e "$SANDBOX/dialog" ]; then
    echo "== “Open …” over work that is in no project file"
    recordings unsaved
    seed
    mkdir -p "$SANDBOX/other" "$SANDBOX/saved"
    rm -f "$SANDBOX/saved/Mine.multicorder"
    cp "$SANDBOX/data/multicorder/Projects/Current.multicorder" "$SANDBOX/other/Other.multicorder"
    # Where the three buttons of the question are (1058 × 692): Save 529 362, Don't Save 529 390, Cancel 529 418
    answer "after 1" "$SANDBOX/other/Other.multicorder"
    out=$(run --script "dialogs on; wait 3; open; wait 3; status; shot $SANDBOX/shots/unsaved.png; click 529 418; wait 0.6; status; open; wait 3; click 529 390; wait 1; status; quit")
    check "the app ran to its end" "$out" "ended with 0"
    same "it asks each time before the open project goes" "$(echo "$out" | grep -c '^open: asking what to do')" "2"
    questions=$(echo "$out" | sed -n 's/^status: the question about unsaved work is //p' | tr '\n' ' ')
    same "the question is open, closed by Cancel, and closed by “Don't Save”" "$questions" "open closed closed "
    check "Cancel leaves the project open" "$out" "^open: cancelled, the open project stays"
    names=$(echo "$out" | sed -n 's/^status: project “\([^”]*\)”.*/\1/p' | tr '\n' '|')
    check "… and “Don't Save” opens the other one" "$names" "^([^|]+)\|\1\|Other\|$"
    check "the other project is the open one" "$out" "^opened: $SANDBOX/other/Other.multicorder"

    echo "== … “Save As …” first, for a project that has no file yet"
    seed
    rm -f "$SANDBOX/data/multicorder/Projects/Current.path"
    answer "after 1" "$SANDBOX/other/Other.multicorder"
    # the dialog that follows the question is the one for the file to save into
    asked=$(wc -l < "$SANDBOX/dialog.log")
    (until [ "$(wc -l < "$SANDBOX/dialog.log")" -gt "$asked" ]; do sleep 0.2; done; answer "after 1" "$SANDBOX/saved/Mine.multicorder") &
    switcher=$!
    out=$(run --script "dialogs on; wait 3; open; wait 3.5; click 529 362; wait 4; status; quit")
    kill $switcher 2> /dev/null
    check "the app ran to its end" "$out" "ended with 0"
    check "the open project is saved into the file chosen" "$out" "^saved: $SANDBOX/saved/Mine.multicorder"
    check "… and only then the other one opened" "$(echo "$out" | grep -E '^saved: |^opened: ' | tr '\n' '|')" "^saved: [^|]*Mine.multicorder\|opened: [^|]*Other.multicorder\|$"
    same "the saved file holds the project's three nodes" "$(python3 -c "import json,sys; print(len(json.load(open(sys.argv[1]))['nodes']))" "$SANDBOX/saved/Mine.multicorder" 2> /dev/null)" "3"

    echo "== … “Save” for a project that has a file, and no question when nothing changed"
    # (the app starts with the project opened last: Other, from its file)
    answer "after 1" "$SANDBOX/saved/Mine.multicorder"
    out=$(run --script "dialogs on; wait 3; open; wait 3; status; add testtone; wait 0.5; open; wait 3; click 529 362; wait 1.5; status; quit")
    check "the app ran to its end" "$out" "ended with 0"
    same "an unchanged project is replaced without a question, a changed one is asked about" "$(echo "$out" | grep -E '^open: asking|^opened: |^saved: ' | sed 's/:.*//' | tr '\n' ' ')" "opened open saved opened "
    # first Open: Other (unchanged) → Mine. Then a node is added to Mine, and Open asks; Save writes Mine.
    same "“Save” wrote the change into the project's own file" "$(python3 -c "import json,sys; print(len(json.load(open(sys.argv[1]))['nodes']))" "$SANDBOX/saved/Mine.multicorder" 2> /dev/null)" "4"
    echo "$out" | grep -E '^open: |^opened: |^saved: ' | sed 's/^/          /'
fi

echo "== A stream key and the server it was entered for (inspector)"
recordings stream-key
seed
# Where things are with a stream node selected: Service 960 180 (its list: Twitch 961 209, YouTube
# 961 237, Custom Server 946 265); the key field at 957 208, with a custom server one row lower
# (the server's field takes 957 208 then).
out=$(run --script "wait 3; add stream; wait 0.5; select stream; wait 0.8; status; click 957 208; wait 0.3; type abc123; wait 0.3; click 800 145; wait 0.6; status; click 960 180; wait 0.5; click 946 265; wait 0.6; status; shot $SANDBOX/shots/stream-other-server.png; click 957 208; wait 0.3; type rtmp://127.0.0.1:9/live; wait 0.3; click 957 236; wait 0.3; type xyz789; wait 0.3; click 800 145; wait 0.6; status; click 960 180; wait 0.5; click 961 237; wait 0.6; status; quit")
check "the app ran to its end" "$out" "ended with 0"
keys=$(echo "$out" | sed -n 's/^status: “Live Stream” streams to \("[^"]*"\), its key is \(.*\)$/\1 \2/p')
same "no key at first" "$(echo "$keys" | sed -n 1p)" '"rtmps://live.twitch.tv:443/app" missing'
same "typed in for Twitch, it is Twitch's" "$(echo "$keys" | sed -n 2p)" '"rtmps://live.twitch.tv:443/app" usable'
same "switched to a server of one's own, the key is not that server's" "$(echo "$keys" | sed -n 3p)" '"" for another server (Some("rtmps://live.twitch.tv:443/app"))'
same "typed in again with the server named, it is that server's" "$(echo "$keys" | sed -n 4p)" '"rtmp://127.0.0.1:9/live" usable'
same "… and not YouTube's" "$(echo "$keys" | sed -n 5p)" '"rtmps://a.rtmps.youtube.com:443/live2" for another server (Some("rtmp://127.0.0.1:9/live"))'
same "the key itself is never printed (but for the script's own “type” lines)" "$(echo "$out" | grep -v '^type: ' | grep -c 'abc123\|xyz789')" "0"
echo "$keys" | sed 's/^/          /'

echo "== The engine by itself: a stream key reaches only the server it was entered for"
out=$("$examples/stream_key" 2>&1; echo "ended with $?")
check "two servers stand in: the key is sent to the one it was entered for and never to the other" "$out" "^All in order\\.$"
check "the trial ended well" "$out" "ended with 0"
echo "$out" | grep -E "^FAIL" | sed 's/^/          /'

echo "== The disk of one file of a take runs full"
recordings write-error
other=$MULTICORDER_RECORDINGS
# (an output's own folder only counts when no folder is given from outside)
unset MULTICORDER_RECORDINGS
rm -f "$SANDBOX/config/multicorder/settings.json"
seed
# The first output records into a folder of its own, which – for the app alone – is a file system
# of a quarter megabyte: full after a few seconds. The second output records elsewhere.
mkdir -p "$SANDBOX/small"
python3 - "$SANDBOX/data/multicorder/Projects/Current.multicorder" "$SANDBOX/small" << 'PYEOF'
import json, sys
project = json.load(open(sys.argv[1]))
for node in project["nodes"]:
    if "file" in str(node.get("kind", "")).lower():
        node.setdefault("settings", {}).setdefault("fileRecorder", {})["folder"] = sys.argv[2]
json.dump(project, open(sys.argv[1], "w"))
PYEOF
log=$SANDBOX/write-error.log
unshare --user --map-user="$(id -u)" --map-group="$(id -g)" --mount --keep-caps -- sh -c "mount -t tmpfs -o size=${SMALL:-64k} none '$SANDBOX/small' && exec '$app' --script 'wait 3; folder $other; add filerecorder; connect testtone filerecorder#2; wait 1; record; wait ${AFTER:-10}; status; stop; idle; cut; idle; quit'" > "$log" 2>&1 &
pid=$!
(sleep 150; kill $pid 2> /dev/null) &
watchdog=$!
most=0
while kill -0 $pid 2> /dev/null; do
    now=$(ps -o rss= -p $pid 2> /dev/null | tr -d ' ')
    [ -n "$now" ] && [ "$now" -gt "$most" ] && most=$now
    sleep 0.3
done
wait $pid
echo "ended with $?" >> "$log"
kill $watchdog 2> /dev/null
out=$(cat "$log")
check "the app ran to its end" "$out" "ended with 0"
check "the file that broke off is named while the take runs" "$(echo "$out" | sed -n '/^record: /,/^stop: /p')" "^notice: File 1: the recording of this file broke off"
check "the other output's file is whole" "$out" "^take: .*Recording .*\.m4a \(([7-9]|1[0-9])\.[0-9]+ s, 0 dropped\)$"
check "the broken file is reported with its error" "$out" "^take: .*File 1 .*\.mp4 \(.* ERROR "
memory=$((most / 1024))
check "memory stays where it was (under 900 MB)" "$([ "$memory" -gt 50 ] && [ "$memory" -lt 900 ] && echo fine || echo "$memory MB")" "^fine$"
echo "$out" | grep -E '^take: |^notice: ' | cut -c1-200 | sed 's/^/          /'
echo "          most memory: $memory MB"

echo
if [ "$failures" -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit "$failures"
