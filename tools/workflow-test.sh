#!/bin/bash
# What came over from the Mac's 1.1, end to end in the real app:
#
# - Outputs that join a running take: a file output added and wired up while recording starts a
#   file of its own right then; one that gets a picture after its sound goes on in a new file; one
#   that is deleted keeps its file with the take. "Cut Now" puts every file where it joined. Judged
#   by what ffprobe finds in the files, by where flashes fall in them, and by the saved project.
# - "Normalize Audio …" in the edit: by loudness and by peak, each clip and all together, the
#   selected clips or all, undone with one Ctrl+Z – judged by ffmpeg's own loudness and peak
#   meters on rendered files.
# - "New Project …": asks for a name, waits for a take to be done, gives a name that has recordings
#   already a number, starts with an empty edit and no take to cut; a template on the empty canvas
#   keeps the project's name and edit.
# - The Mini Control is wide enough for its transport row.
#
# Runs on the throwaway desktop of capture-sandbox.sh, about three minutes. Nothing is heard.
# The template of the last part opens the first camera and microphone of this computer for a
# few seconds, as choosing it by hand would.
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/workflow-test.sh
#
# Needs ffmpeg, ffprobe and python3.
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
examples=$root/target/release/examples
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
for tool in ffmpeg ffprobe python3; do command -v $tool > /dev/null || { echo "$tool is needed" >&2; exit 2; }; done
for example in join_take seed_project sync; do [ -x "$examples/$example" ] || { echo "no $example (cargo build --release --examples)" >&2; exit 2; }; done
export MULTICORDER_LANG=en
mkdir -p "$SANDBOX/shots"
# Each part records into a folder of its own
recordings() { export MULTICORDER_RECORDINGS=$SANDBOX/$1; mkdir -p "$MULTICORDER_RECORDINGS"; }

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
within() { # what is expected, a number, the lowest and the highest it may be
    if python3 -c "import sys; v = float(sys.argv[1]); sys.exit(0 if float(sys.argv[2]) <= v <= float(sys.argv[3]) else 1)" "$2" "$3" "$4" 2> /dev/null; then
        echo "ok    $1 ($2)"
    else
        echo "FAIL  $1 ($2, expected $3 … $4)"
        failures=$((failures + 1))
    fi
}
run() { timeout 150 "$app" "$@" 2>&1; echo "ended with $?"; }
seed() { rm -rf "$SANDBOX/data/multicorder"; "$examples/seed_project" "$SANDBOX/data" 1 > /dev/null 2>&1; }
# What ffprobe finds in a file: its kinds of streams, and how long it is
streams() { ffprobe -v error -show_entries stream=codec_type -of csv=p=0 "$1" 2> /dev/null | sort | tr '\n' ' '; }
length() { ffprobe -v error -show_entries format=duration -of csv=p=0 "$1" 2> /dev/null; }
# The colour of a place in a film at a moment: "grey", "blue" or the numbers
colour_at() { # file, second, x, y
    read -r r g b <<< "$(ffmpeg -loglevel error -ss "$2" -i "$1" -frames:v 1 -vf "crop=4:4:$3:$4,scale=1:1" -f rawvideo -pix_fmt rgb24 - 2> /dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //')"
    if [ -z "${b:-}" ]; then echo nothing
    elif [ "$r" -gt 150 ] && [ "$g" -gt 150 ] && [ "$b" -gt 150 ]; then echo grey
    elif [ "$b" -gt 140 ] && [ "$r" -lt 60 ] && [ "$g" -lt 60 ]; then echo blue
    else echo "other($r $g $b)"; fi
}
# ffmpeg's own meters on a sound file: integrated loudness (LUFS), and the highest sample (dBFS)
loudness() { ffmpeg -nostats -i "$1" -af ebur128 -f null - 2>&1 | sed -n 's/^ *I: *\(-\{0,1\}[0-9.]*\) LUFS.*/\1/p' | tail -1; }
peak() { ffmpeg -nostats -i "$1" -af volumedetect -f null - 2>&1 | sed -n 's/.*max_volume: \(-\{0,1\}[0-9.]*\) dB.*/\1/p' | tail -1; }
# When the picture of a file flashes, in seconds of the file (the test picture flashes once a
# second, on the second of the engine's clock – in every file at the same moments)
flashes() { "$examples/sync" events "$1" 2> /dev/null | sed -n 's/^events Bildschirm: //p' | head -1; }
gains() { echo "$1" | grep 'status: edit track [0-9]* Audio' | sed 's/.*take, \([^,]*\).*/\1/' | tr '\n' ';'; }
nth_status() { # the app's lines, a pattern, which of the matching lines
    echo "$1" | grep -E -- "$2" | sed -n "$3p"
}

echo "== The engine by itself: three outputs join a take, one is deleted again"
recordings trial
out=$("$examples/join_take" 2>&1; echo "ended with $?")
check "four files where they joined, the two of one output meeting, flashes and beeps of all files on the same moments" "$out" "^All in order\.$"
check "the trial ended well" "$out" "ended with 0"
echo "$out" | grep -E "from .* into the take|against|picture − sound|ends .* before" | sed 's/^/          /'

echo "== In the app: outputs join the take that is running"
recordings joining
seed
out=$(run --script "wait 3; record; wait 2; add filerecorder; connect testtone filerecorder#2; wait 0.4; status; wait 1.1; connect testpattern filerecorder#2; wait 0.4; status; wait 1.6; add filerecorder; connect testpattern filerecorder#3; wait 1.5; shot $SANDBOX/shots/joined.png; delete; wait 1.5; status; stop; idle; shot $SANDBOX/shots/stopped.png; cut; idle; wait 0.5; status; shot $SANDBOX/shots/cut.png; quit")
check "the app ran to its end" "$out" "ended with 0"
same "nothing was complained about" "$(echo "$out" | grep -c '^notice: ')" "0"
writing() { nth_status "$out" '^status: writing' "$1"; }
check "with only sound wired up, the new output writes a sound file of its own, from where it joined" "$(echo "$out" | grep '^status: writing' | sed -n '1,2p' | tr '\n' ' ')" "writing “File 1 .*\.mp4” for “File 1” from 0\.00 s.*writing “Recording .*\.m4a” for “Recording” from [12]\.[0-9]+ s"
check "given a picture too, it goes on in a new file" "$(writing 4)" "writing “Recording .*\.mp4” for “Recording” from [34]\.[0-9]+ s"
same "the deleted output's file is closed, the others go on" "$(echo "$out" | grep '^status: writing' | sed -n '5,$p' | sed 's/.*for “\([^”]*\)”.*/\1/' | tr '\n' ' ')" "File 1 Recording "
total=$(echo "$out" | sed -n 's/^stop: after \([0-9.]*\) s.*/\1/p')
joined_sound=$(writing 2 | sed 's/.*from \([0-9.]*\) s.*/\1/')
joined_picture=$(writing 4 | sed 's/.*from \([0-9.]*\) s.*/\1/')
same "the take has four files, none with a picture left out" "$(echo "$out" | grep -c '^take: .* 0 dropped)$')" "4"
first=$(echo "$out" | sed -n 's/^take: \(.*File 1 .*\.mp4\) (.*/\1/p')
sound=$(echo "$out" | sed -n 's/^take: \(.*Recording 20.*\.m4a\) (.*/\1/p')
picture=$(echo "$out" | sed -n 's/^take: \(.*Recording 20.*\.mp4\) (.*/\1/p')
third=$(echo "$out" | sed -n 's/^take: \(.*Recording 2 20.*\.mp4\) (.*/\1/p')
same "the first file has picture and sound" "$(streams "${first:-none}")" "audio video "
same "the joined output's first file has sound only" "$(streams "${sound:-none}")" "audio "
same "… its second one picture and sound" "$(streams "${picture:-none}")" "audio video "
same "the output wired to the picture alone has a picture only" "$(streams "${third:-none}")" "video "
within "the first file is as long as the take" "$(length "${first:-none}")" "$(python3 -c "print(${total:-0} - 0.15)")" "$(python3 -c "print(${total:-0} + 0.15)")"
within "the sound file ends where the output went on with a picture" "$(length "${sound:-none}")" "$(python3 -c "print(${joined_picture:-0} - ${joined_sound:-0} - 0.1)")" "$(python3 -c "print(${joined_picture:-0} - ${joined_sound:-0} + 0.1)")"
within "the file it went on in reaches the end of the take" "$(length "${picture:-none}")" "$(python3 -c "print(${total:-0} - ${joined_picture:-0} - 0.15)")" "$(python3 -c "print(${total:-0} - ${joined_picture:-0} + 0.15)")"
within "the deleted output's file holds the second and a half it existed" "$(length "${third:-none}")" 1.2 2.2
same "a joined file begins with the program picture: the grey bar on the left, the blue one on the right" "$(colour_at "${picture:-none}" 0 130 300) $(colour_at "${picture:-none}" 0 1790 300)" "grey blue"
# Flashes come on the clock's seconds: counted on the take's clock, a joined file's are the first file's
agree=$(python3 - "$(flashes "${first:-none}")" "$(flashes "${picture:-none}")" "${joined_picture:-0}" << 'EOF'
import sys
first = [float(t) for t in sys.argv[1].split()]
late = [float(t) + float(sys.argv[3]) for t in sys.argv[2].split() if float(t) > 0.15]
apart = [min((abs(l - f) for f in first), default=9) for l in late]
print("%d flashes of %d, at most %.0f ms from the first file's" % (len(apart), len(first), max(apart, default=9) * 1000))
EOF
)
check "flashes in the joined file fall on the same moments of the take as in the first file" "$agree" "^[3-9] flashes of ([89]|1[0-2]), at most ([0-9]|1[0-2]) ms"
echo "          $agree"
# "Cut Now"
edit=$(echo "$out" | grep '^status: edit track')
at() { echo "$edit" | grep -E -- "$1" | sed -n "${2:-1}p" | sed 's/.*” \([0-9.]*\)–.*/\1/'; }
within "in the edit the first file begins the take" "$(at 'Video “File 1”')" 0 0.01
within "the joined output's picture lies where it joined" "$(at 'Video “Recording”')" "$(python3 -c "print(${joined_picture:-0} - 0.1)")" "$(python3 -c "print(${joined_picture:-0} + 0.1)")"
within "its first sound lies where the output joined with sound" "$(at 'Audio “Recording”' 1)" "$(python3 -c "print(${joined_sound:-0} - 0.1)")" "$(python3 -c "print(${joined_sound:-0} + 0.1)")"
within "… and the sound of its second file follows it" "$(at 'Audio “Recording”' 2)" "$(python3 -c "print(${joined_picture:-0} - 0.1)")" "$(python3 -c "print(${joined_picture:-0} + 0.1)")"
same "… on the same track" "$(echo "$edit" | grep 'Audio “Recording”' | sed 's/status: edit track \([0-9]*\).*/\1/' | sort -u | wc -l)" "1"
same "its sound is the first file's over again: switched off, both files alike" "$(echo "$edit" | grep -c 'Audio “Recording”.*, off$')" "2"
check "the first file's sound plays" "$(echo "$edit" | grep 'Audio “File 1”')" "dB$"
within "the deleted output's file lies where it joined" "$(at 'Video “Recording 2”')" "$(python3 -c "print(${joined_picture:-0} + 1.5)")" "$(python3 -c "print(${joined_picture:-0} + 2.8)")"
saved=$(python3 - "$SANDBOX/data/multicorder/Projects/Current.multicorder" << 'EOF'
import json, sys
project = json.load(open(sys.argv[1]))
log = project["takeActivity"][-1]
print("log: %d outputs with pictures, %d with sounds" % (len([o for o in log["pictures"].values() if o]), len([o for o in log["sounds"].values() if o])))
print("offsets:", " ".join("%.1f" % (m.get("takeOffset", 0) / 600) for m in sorted(project["edit"]["media"], key=lambda m: m.get("takeOffset", 0))))
print("nodes:", len(project["nodes"]))
EOF
)
check "the take's log knows what every output recorded – the deleted one's too" "$saved" "^log: 3 outputs with pictures, 2 with sounds$"
check "the saved edit keeps where each file joined" "$saved" "^offsets: 0\.0 [12]\.[0-9] [34]\.[0-9] [5-7]\.[0-9]$"

echo "== In the app: “Normalize Audio …”"
# The test tone beeps once a second: about −25 LUFS, peaks about −17 dBFS. Where things are in the
# edit of a take of 6.5 s (1058 × 692 points): the ruler at 533, the sound clips at 663 – the
# first half at 450 –, an empty stretch of the timeline at 900 600; "Normalize Audio …" in a
# clip's menu at 514 470, the sheet's "Normalize" at 731 476, "Normalize …" in the inspector at
# 824 326.
recordings normalizing
script="wait 2; record; wait 6.5; stop; idle; cut; idle; wait 0.5"
script="$script; normalize loudness -16 each; idle; status; export wav; idle"
script="$script; key ctrl+z; wait 0.5; status"
script="$script; click 560 533; wait 0.4; key ctrl+b; wait 0.4; key escape; click 450 663; wait 0.4; normalize peak -20 each; idle; status"
script="$script; key escape; click 900 600; wait 0.3; normalize loudness -16 together; idle; status"
script="$script; normalize peak -6 each; idle; status; export wav; idle"
script="$script; normalize loudness -5 each; idle; status; export wav; idle"
script="$script; click 450 663; wait 0.3; rightclick 450 663; wait 0.5; shot $SANDBOX/shots/clip-menu.png; click 514 470; wait 0.6; status; shot $SANDBOX/shots/normalize-sheet.png; click 731 476; idle; wait 0.3; status; shot $SANDBOX/shots/normalized.png"
script="$script; click 824 326; wait 0.6; status; key escape; wait 0.4; status; quit"
out=$(run --demo --script "$script")
check "the app ran to its end" "$out" "ended with 0"
measured=$(echo "$out" | grep '^normalized: ' | sed -n 1p)
check "the app finds the test tone at about −25 LUFS with peaks at about −17 dBFS" "$measured" "\| -2[4-6]\.[0-9] LUFS/-1[6-8]\.[0-9] dBFS at 0 dB"
same "by loudness, each clip: the one clip is turned up" "$(echo "$measured" | sed 's/ |.*//')" "normalized: 1 changed, 0 skipped, 0 limited, 0 over full scale"
rendered=$(echo "$out" | sed -n 's/^exported: \(.*\.wav\) (.*/\1/p')
file() { echo "$rendered" | sed -n "$1p"; }
within "ffmpeg measures the rendered file at −16 LUFS" "$(loudness "$(file 1)")" -16.7 -15.3
check "Ctrl+Z takes it back in one step" "$(gains "$(echo "$out" | awk '/^key: Ctrl \+ Z/ { seen = 1 } seen' | grep '^status: edit track' | head -2)")" "^0\.0 dB;$"
by_peak=$(echo "$out" | grep '^normalized: ' | sed -n 2p)
check "split in two and one half selected: by peak, only that half changes" "$by_peak" "^normalized: 1 changed"
halves=$(gains "$(echo "$out" | awk '/^normalize: Peak to -20/ { seen = 1 } seen' | grep '^status: edit track' | head -4)")
check "… down to −20 dBFS, the other half stays" "$halves" "^−[1-4]\.[0-9] dB;0\.0 dB;$"
together=$(gains "$(echo "$out" | awk '/^normalize: Loudness to -16 LUFS, Together/ { seen = 1 } seen' | grep '^status: edit track' | head -4)")
balance=$(python3 - "$halves" "$together" << 'EOF'
import sys
def values(text): return [float(v.replace("−", "-").replace(" dB", "")) for v in text.split(";") if v]
before, after = values(sys.argv[1]), values(sys.argv[2])
print("both up by %.1f and %.1f dB, %.1f dB apart before and %.1f after" % (after[0] - before[0], after[1] - before[1], before[1] - before[0], after[1] - after[0]))
EOF
)
check "nothing selected, all together: both halves get the same change, their balance stays" "$balance" "^both up by ([0-9.]+) and \1 dB, ([0-9.]+) dB apart before and \2 after$"
echo "          $balance"
within "by peak, each clip, to −6 dBFS: ffmpeg finds the highest sample of the rendered file there" "$(peak "$(file 2)")" -6.4 -5.6
loud=$(echo "$out" | grep '^normalized: ' | sed -n 5p)
check "to −5 LUFS the peaks go over full scale, and the app says so" "$loud" "^normalized: 2 changed, 0 skipped, 0 limited, 2 over full scale"
within "… rendered “as recorded”, they stop at full scale" "$(peak "$(file 3)")" -0.1 0.0
check "a clip's menu has “Normalize Audio …”, which opens the sheet" "$(nth_status "$out" '^status: mode' 7)" "“Normalize Audio” is open"
check "… whose button measures and sets the clip" "$(echo "$out" | grep '^normalized: ' | sed -n 6p)" "^normalized: [01] changed, 0 skipped"
check "… and closes the sheet" "$(nth_status "$out" '^status: mode' 8)" "“Normalize Audio” is closed"
check "“Normalize …” in the inspector opens it too, Escape closes it" "$(echo "$out" | grep '^status: mode' | sed -n '9,10p' | sed 's/.*“Normalize Audio” is //' | tr '\n' ' ')" "^open closed $"

echo "== In the app: “New Project …”"
# The question's field has the keyboard; on a canvas with nodes: Cancel at 607 413, Create at
# 671 413. The first template of the empty canvas, "Camera & Mic", at 498 254.
recordings projects
takes=$MULTICORDER_RECORDINGS
seed
script="wait 3; record; wait 2; newproject; wait 0.3; status; stop; newproject; idle; cut; idle; mode record; wait 0.3"
script="$script; newproject; wait 0.5; status; shot $SANDBOX/shots/new-project.png; key escape; wait 0.3; status"
script="$script; select testtone; delete; select testpattern; delete; select filerecorder; delete; wait 0.5; shot $SANDBOX/shots/empty.png; click 498 254; wait 3; status"
script="$script; newproject; wait 0.5; type Measuring; wait 0.3; shot $SANDBOX/shots/typed.png; key enter; wait 0.6; status; shot $SANDBOX/shots/created.png; cut"
script="$script; add testpattern; add filerecorder; connect testpattern filerecorder; wait 1; record; wait 2; stop; idle; cut; idle; wait 0.3; mode record"
script="$script; newproject; wait 0.5; click 671 413; wait 0.6; status; newproject; wait 0.5; key enter; wait 0.6; status; quit"
out=$(run --script "$script")
check "the app ran to its end" "$out" "ended with 0"
same "while recording a new project is not offered, nor while the take's files are being closed" "$(echo "$out" | grep -c '^newproject: NOT asked (a take is running or being closed)')" "2"
check "… and the project stays" "$(nth_status "$out" '^status: project' 1)" "project “Measuring”"
check "the question suggests the next untitled name" "$out" "^newproject: asking for the name, suggesting “Untitled Project 1”"
check "the question is open" "$(nth_status "$out" '^status: mode' 2)" "new project's name is open"
check "Escape leaves everything as it was" "$(nth_status "$out" '^status: (project|mode)' '5,6' | tr '\n' ' ')" "project “Measuring” .*new project's name is closed"
same "… the take on the timeline included" "$(echo "$out" | awk '/^newproject: cancelled/ { seen = 1 } seen' | awk '/^status: project/ { exit } { print }' | grep -c '^status: edit track')" "2"
built=$(echo "$out" | awk '/^click: at 498, 254/ { seen = 1 } seen')
check "a template on the emptied canvas builds its nodes" "$(echo "$built" | grep -c '^status: node ' )" "^[2-9]$"
check "… in the open project: its name stays" "$(echo "$built" | grep '^status: project' | head -1)" "project “Measuring”"
check "… and so does its edit" "$(echo "$built" | grep '^status: edit track' | head -1)" "“File 1” 0\.00"
check "a name that has recordings already gets a number" "$out" "^newproject: “Measuring 2”, 0 node\(s\), recordings into Some\(\"$takes/Measuring 2\"\)"
created=$(echo "$out" | awk '/^newproject: “Measuring 2”/ { seen = 1 } seen')
same "the new project starts with an empty edit" "$(echo "$created" | awk '/^status: project/ { exit } { print }' | grep -c '^status: edit track')" "0"
check "… and with no take to cut" "$created" "^cut: NO take to cut"
check "its first take goes into its own folder" "$created" "^take: $takes/Measuring 2/Recording .*\.mp4"
same "the folder of the project before holds what it held" "$(ls "$takes/Measuring" | wc -l)" "1"
check "Create under the suggested name: a project with a folder of its own" "$out" "^newproject: “Untitled Project 1”, 0 node\(s\), recordings into Some\(\"$takes/Untitled Project 1\"\)"
check "the next one is suggested the next number" "$out" "^newproject: “Untitled Project 2”, 0 node\(s\), recordings into Some\(\"$takes/Untitled Project 2\"\)"
same "every project has its folder" "$(ls "$takes" | tr '\n' ';')" "Measuring;Measuring 2;Untitled Project 1;Untitled Project 2;"
saved=$(python3 -c "
import json, sys
p = json.load(open(sys.argv[1]))
print('%s: %d nodes, %d clips, %d logs' % (p['name'], len(p['nodes']), len(p['edit'].get('clips', [])), len(p.get('takeActivity', []))))" "$SANDBOX/data/multicorder/Projects/Current.multicorder")
same "the working copy is the new, empty project" "$saved" "Untitled Project 2: 0 nodes, 0 clips, 0 logs"

echo "== The Mini Control"
recordings mini
"$app" --demo --script "wait 2; compact; wait 6; quit" > "$SANDBOX/compact.out" 2>&1 &
mini=$!
size=""
for _ in $(seq 60); do
    size=$(hyprctl clients -j 2> /dev/null | python3 -c "
import json, sys
for c in json.load(sys.stdin):
    if 'Mini' in c.get('title', ''): print('%d %d' % tuple(c['size']))" 2> /dev/null)
    [ -n "$size" ] && break
    sleep 0.1
done
sleep 1
command -v grim > /dev/null && grim "$SANDBOX/shots/mini-control.png" 2> /dev/null
wait $mini
check "the Mini Control is 376 points wide: 344 for its transport row and 16 around it" "${size:-no such window}" "^376 [0-9]+$"

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
