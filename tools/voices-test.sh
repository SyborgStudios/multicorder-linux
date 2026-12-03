#!/bin/bash
# Smart Cut by microphone, end to end: two people in one room, Anna and Ben, each with a camera
# and a microphone of their own – stand-ins made here: two cameras that show plain red and plain
# blue (PipeWire nodes), two microphones (the monitors of two silent sinks) into which a tone is
# played when "they speak", and 12 dB more quietly into the other one's microphone at the same
# time, as a microphone in the same room would hear it. Checked:
#
# - live, "Only Whoever Speaks": the levels the app measures, the voice it takes to lead, the
#   arrangement it chooses, and the colour of the recorded picture second by second
# - what the take's log says, and "Smart Cut …" in the edit cutting two files – each camera in
#   its own – by it, down to the colours of the exported film
# - cameras that are not given their microphones: the picture stays, as it did before
# - giving a camera its microphone while it runs does not open the camera anew
#
# Runs on the throwaway desktop of capture-sandbox.sh, a minute and a half. Nothing is heard: the
# tones go into sinks nobody listens to. The two sinks and two cameras exist on your sound and
# video server while this runs and are removed at the end.
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/voices-test.sh
#
# Needs pactl, pw-cli, gst-launch-1.0 (with the PipeWire and PulseAudio plugins), ffmpeg and
# python3.
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
for tool in pactl pw-cli gst-launch-1.0 ffmpeg python3; do command -v $tool > /dev/null || { echo "$tool is needed" >&2; exit 2; }; done
export MULTICORDER_LANG=en
export MULTICORDER_RECORDINGS=$SANDBOX/videos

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

# ---- The stand-ins
default_sink=$(pactl get-default-sink 2> /dev/null)
default_source=$(pactl get-default-source 2> /dev/null)
modules=()
helpers=()
cleanup() {
    for pid in "${helpers[@]:-}"; do [ -n "$pid" ] && kill "$pid" 2> /dev/null; done
    pkill -f "pulsesink device=mc_voice_" 2> /dev/null
    for module in "${modules[@]:-}"; do [ -n "$module" ] && pactl unload-module "$module" 2> /dev/null; done
    # Should the desktop have moved to one of the stand-ins: back to what it was
    [ -n "$default_sink" ] && [ "$(pactl get-default-sink 2> /dev/null)" != "$default_sink" ] && pactl set-default-sink "$default_sink"
    [ -n "$default_source" ] && [ "$(pactl get-default-source 2> /dev/null)" != "$default_source" ] && pactl set-default-source "$default_source"
}
trap cleanup EXIT
for who in a b; do
    module=$(pactl load-module module-null-sink sink_name=mc_voice_$who "sink_properties=device.description=Multicorder-Test-Voice-$who") || { echo "no stand-in microphone: pactl could not make a sink" >&2; exit 2; }
    modules+=("$module")
done
camera() { # letter, the colour it shows
    gst-launch-1.0 -q videotestsrc "pattern=$2" is-live=true ! video/x-raw,format=BGRx,width=640,height=360,framerate=30/1 ! \
        pipewiresink mode=provide "stream-properties=props,media.class=Video/Source,media.role=Camera,node.name=mc_cam_$1,node.description=Multicorder-Test-Camera-$1" > "$SANDBOX/camera-$1.log" 2>&1 &
    helpers+=($!)
}
# Such a camera serves the first program that opens it reliably, a later one only a few
# pictures: new ones for every run of the app, the old ones gone first – of two cameras with one
# name the app would open the stale one. (To be called here, not inside `$(…)`: a subshell
# would keep the list of what it started to itself.)
listed() { pw-cli ls Node 2> /dev/null | grep -c 'node.name = "mc_cam_'; }
cameras() {
    for pid in "${helpers[@]:-}"; do [ -n "$pid" ] && kill "$pid" 2> /dev/null; done
    helpers=()
    for _ in $(seq 30); do [ "$(listed)" = 0 ] && break; sleep 0.1; done
    camera a red
    camera b blue
    for _ in $(seq 50); do [ "$(listed)" = 2 ] && break; sleep 0.1; done
    sleep 1
}
# Whether both cameras kept delivering over a run: their counts of pictures, status by status
delivering() { # the app's lines
    for who in Anna Ben; do
        echo "$1" | sed -n "s/^status: source “$who” Running, \([0-9]*\) pictures.*/\1/p" | tr '\n' ' ' | awk -v who=$who '{ ok = NF >= 2; for (i = 2; i <= NF; i++) if ($i < $(i - 1) + 30) ok = 0; printf "%s %s; ", who, ok ? "delivers" : "STALLS (" $0 ")" }'
    done
}
[ "$(pactl get-default-sink 2> /dev/null)" = "$default_sink" ] || pactl set-default-sink "$default_sink"

# Somebody speaks for a while: a tone into their own microphone, and 12 dB more quietly into the
# other's.
says() { # who, the other one, seconds
    timeout "$3" gst-launch-1.0 -q audiotestsrc wave=sine freq=220 volume=0.3 ! audio/x-raw,rate=48000,channels=2 ! pulsesink "device=mc_voice_$1" > /dev/null 2>&1 &
    timeout "$3" gst-launch-1.0 -q audiotestsrc wave=sine freq=220 volume=0.075 ! audio/x-raw,rate=48000,channels=2 ! pulsesink "device=mc_voice_$2" > /dev/null 2>&1 &
    sleep "$3"
}
# The conversation, from the moment the recording starts: 4 s nobody, Ben for 6 s, Anna for 6 s,
# then nobody.
conversation() { # the file the app writes its lines into
    for _ in $(seq 300); do grep -q "^record: recording" "$1" 2> /dev/null && break; sleep 0.1; done
    sleep 4
    says b a 6
    says a b 6
}
# One run of the app with the conversation going on beside it
run() { # name, script
    : > "$SANDBOX/$1.out"
    conversation "$SANDBOX/$1.out" &
    talk=$!
    timeout 120 "$app" --script "$2" > "$SANDBOX/$1.out" 2>&1
    echo "ended with $?" >> "$SANDBOX/$1.out"
    kill $talk 2> /dev/null
    wait $talk 2> /dev/null
    cat "$SANDBOX/$1.out"
}
# The colour a film shows at a moment: red, blue or what else
shows() { # file, second
    read -r r g b <<< "$(ffmpeg -loglevel error -ss "$2" -i "$1" -frames:v 1 -vf scale=1:1 -f rawvideo -pix_fmt rgb24 - 2> /dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //')"
    if [ -z "${b:-}" ]; then echo nothing
    elif [ "$r" -gt 140 ] && [ "$b" -lt 90 ]; then echo red
    elif [ "$b" -gt 140 ] && [ "$r" -lt 90 ]; then echo blue
    else echo "other($r $g $b)"; fi
}
colours() { # file, seconds …
    local file=$1 line=""
    shift
    for second in "$@"; do line="$line$(shows "$file" "$second") "; done
    echo "$line"
}
seed() { rm -rf "$SANDBOX/data/multicorder"; "$root/target/release/examples/seed_voices" "$SANDBOX/data" "$@" > /dev/null 2>&1; }
# Looked at 2, 8, 14 and 18 s into the take: before anybody speaks, in the middle of Ben's turn,
# in the middle of Anna's, and in the silence after it
watch="record; wait 2; status; wait 6; status; shot $SANDBOX/ben-speaks.png; wait 6; status; wait 4; status; wait 1.5; stop; idle"

echo "== Live: only whoever speaks"
seed live
cameras
out=$(run live "wait 4; live filerecorder; $watch; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "both stand-in cameras deliver pictures all the while" "$(delivering "$out")" "Anna delivers; Ben delivers; "
leading=$(echo "$out" | grep 'status: speaking' | sed 's/.*leading voice //' | tr '\n' ' ')
same "nobody leads, then Ben's microphone, then Anna's, then nobody" "$leading" 'None Some("Ben'"'"'s Microphone") Some("Anna'"'"'s Microphone") None '
check "while Ben speaks, Anna's microphone hears him too – both count as speaking" "$(echo "$out" | grep 'status: speaking' | sed -n 2p)" "speaking \[Anna's Microphone -[0-9]+ dB, Ben's Microphone -[0-9]+ dB\]"
levels=$(echo "$out" | grep 'status: speaking' | sed -n 2p | sed "s/.*Anna's Microphone \(-[0-9]*\) dB, Ben's Microphone \(-[0-9]*\) dB.*/\1 \2/")
check "… his own about 12 dB louder" "$(echo "$levels" | awk '{ print $2 - $1 }')" "^1[0-4]$"
shown=$(echo "$out" | grep 'status: “Podcast” arranges' | sed 's/.*main \(Some("[^"]*")\|None\), shows \[\([^]]*\)\].*/\2/' | tr '\n' ' ')
same "the program shows Anna, Ben, Anna, and stays with Anna" "$shown" "Anna Ben Anna Anna "
take=$(echo "$out" | sed -n 's/^take: \(.*\.mp4\) (.*/\1/p' | head -1)
check "the take is whole" "$out" "take: .*Podcast .*mp4 \(.*, 0 dropped\)"
same "the recorded picture is red, blue, red, red (Anna's camera is the red one)" "$(colours "${take:-none}" 2 8 14 18)" "red blue red red "
log=$(python3 - "$SANDBOX/data/multicorder/Projects/Current.multicorder" << 'EOF'
import json, sys
project = json.load(open(sys.argv[1]))
names = {n["id"]: n["name"] for n in project["nodes"]}
log = project["takeActivity"][-1]
print("lead:", " ".join("%s %.0f-%.0f" % (names.get(s["source"], "?").split("'")[0], s["start"], s["end"]) for s in log.get("lead", [])))
print("voices:", ", ".join(sorted("%s=%s" % (names.get(k, "?"), names.get(v, "?")) for k, v in log.get("voices", {}).items())))
EOF
)
check "the take's log names who led when: Ben from about 5 s to 11 s, then Anna to about 17 s" "$log" "^lead: Ben [45]-1[01] Anna 1[01]-1[678]$"
check "… and whose microphone is whose" "$log" "^voices: Anna=Anna's Microphone, Ben=Ben's Microphone$"

echo "== Giving a camera its microphone leaves the camera running"
# (the engine opens a source anew when its settings change; whose microphone is whose is not one
# of them. The pictures a camera has delivered are counted from when it was opened.)
seed live
cameras
out=$(timeout 60 "$app" --script "wait 4; status; voice 1 none; wait 1; status; voice 1 2; wait 1; status; voice 1 1; wait 1; status; quit" 2>&1; echo "ended with $?")
check "the app ran to its end" "$out" "ended with 0"
counts=$(echo "$out" | sed -n 's/^status: source “Anna” Running, \([0-9]*\) pictures.*/\1/p' | tr '\n' ' ')
check "its microphone taken away, changed and given back: the camera delivers on, never starting over" "$(echo "$counts" | awk '{ print (NF == 4 && $1 > 60 && $2 > $1 + 15 && $3 > $2 + 15 && $4 > $3 + 15) ? "rising" : "NOT rising: " $0 }')" "^rising$"
same "… and so does the other one" "$(delivering "$out")" "Anna delivers; Ben delivers; "

echo "== In the edit: “Smart Cut …” on two files, each camera in its own"
seed files
cameras
out=$(run files "wait 4; $watch; cut; idle; roughcut speaker; export h264; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "both cameras deliver all the while" "$(delivering "$out")" "Anna delivers; Ben delivers; "
check "two files, both whole" "$(echo "$out" | grep -c '^take: .*Camera .*mp4 (.*, 0 dropped)')" "^2$"
check "the rough cut has three scenes" "$out" "^roughcut: SpeakerOnly, 3 scene\(s\)"
scenes=$(echo "$out" | grep '^roughcut: from' | sed "s/roughcut: from \([0-9]*\)\.[0-9] s Some(Single), main Some(\"\([A-Za-z]*\)'s Camera.*shows \[\([A-Za-z]*\)'s Camera[^,]*\]/\1 \2 \3/" | tr '\n' ';')
check "Anna alone from the start, Ben alone from about 5 s, Anna alone from about 11 s" "$scenes" "^0 Anna Anna;[45] Ben Ben;1[01] Anna Anna;$"
film=$(echo "$out" | sed -n 's/^exported: \(.*\.mp4\) (.*/\1/p' | head -1)
same "the exported film is red, blue, red, red" "$(colours "${film:-none}" 2 8 14 18)" "red blue red red "

echo "== Cameras without their microphones: as it was before"
seed live unlinked
cameras
out=$(run unlinked "wait 4; live filerecorder; $watch; cut; idle; quit")
check "the app ran to its end" "$out" "ended with 0"
same "both cameras deliver all the while" "$(delivering "$out")" "Anna delivers; Ben delivers; "
same "no voice is anybody's own, nobody leads" "$(echo "$out" | grep 'status: speaking' | sed 's/.*leading voice //' | sort -u | tr '\n' ' ')" "None "
check "the microphones are heard all the same" "$(echo "$out" | grep 'status: speaking' | sed -n 2p)" "Ben's Microphone -[0-9]+ dB"
take=$(echo "$out" | sed -n 's/^take: \(.*\.mp4\) (.*/\1/p' | head -1)
same "whoever speaks, the picture stays with the first camera" "$(colours "${take:-none}" 2 8 14 18)" "red red red red "

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
