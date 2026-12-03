#!/bin/bash
# "Check Sync …" end to end, without a camera, a microphone or a sound in the room: on the
# throwaway desktop of capture-sandbox.sh the screen goes dark and flashes, a capture of that
# screen stands in for the camera, and the clicks go to a silent output made for the test whose
# monitor stands in for the microphone. About a minute:
#
#   cargo build --release && tools/capture-sandbox.sh tools/sync-test.sh
#
# What it shows: the screen goes dark and flashes, the desktop says when each flash was on screen,
# the clicks are played when they are due, both are found and compared, the result can be applied.
# What it cannot show is a real camera's and microphone's delay – there is none in here.
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
app=${MULTICORDER:-$(cd "$(dirname "$0")/.." && pwd)/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
command -v pactl > /dev/null || { echo "needs pactl for a silent output" >&2; exit 2; }
export MULTICORDER_LANG=en

failures=0
check() { # what is expected, the app's output, a pattern it must contain
    if echo "$2" | grep -qE "$3"; then
        echo "ok    $1"
    else
        echo "FAIL  $1"
        failures=$((failures + 1))
    fi
}

# A silent output; what is played on it comes back on its monitor.
sink=mc_sync_$$
module=$(pactl load-module module-null-sink sink_name=$sink sink_properties=device.description=$sink) || { echo "no silent output could be made" >&2; exit 2; }
trap 'pactl unload-module "$module" 2> /dev/null' EXIT
sleep 1

echo screen > "$SANDBOX/pick"
# The microphone node takes the default input: the silent output's monitor, for this run only.
run() { PULSE_SOURCE=$sink.monitor MULTICORDER_SYNC_SPEAKER=$sink timeout 120 "$app" "$@" 2>&1; echo "ended: $?"; }
show() { echo "$1" | grep -E '^(sync|status: (source|.* audio delay)|click|delay|ended)' | sed 's/^/      /'; }
out=$(run --script "wait 2; add screen; add microphone; wait 6; status; sync screen microphone; idle; wait 1; shot $SANDBOX/sync-result.png; quit")
show "$out"; [ -n "${SYNC_KEEP:-}" ] && echo "$out" >> "$SYNC_KEEP/sync-test.log"

check "the app ran to its end" "$out" '^ended: 0$'
check "the screen capture and the microphone run" "$out" 'Screen. Running, [1-9].*picture Some'
check "the check starts" "$out" '^sync: measuring Screen against Microphone'
check "the screen is covered and the desktop says when the flashes were on it" "$out" '^sync: [1-9][0-9]* screen\(s\) covered, [0-9]+ pictures handed to the desktop, [1-9][0-9]* of them reported on screen'
check "all six flashes were on screen" "$out" '^sync: on screen after it was due, ms:( [-+][0-9.]+){6}$'
check "all six were seen in the picture" "$out" '^sync: picture ms:( [-+][0-9.]+){6}$'
check "all six clicks were heard" "$out" '^sync: sound ms:( [-+][0-9.]+){6}$'
check "picture and sound are compared" "$out" '^sync: sound behind picture [-+][0-9.]+ ms, spread [0-9.]+ ms, 6 flashes'
# Nothing in here delays picture or sound: what is left is what desktop and sound server add –
# and the stand-in camera, which takes 30 snapshots a second and so places a flash to ±15 ms.
behind=$(echo "$out" | sed -nE 's/^sync: sound behind picture ([-+][0-9.]+) ms.*/\1/p')
spread=$(echo "$out" | sed -nE 's/^sync: sound behind picture .* spread ([0-9.]+) ms.*/\1/p')
if [ -n "$behind" ] && python3 -c "import sys; sys.exit(0 if abs(float('$behind')) < 60 and float('${spread:-99}') < 40 else 1)"; then
    echo "ok    within what desktop and sound server add ($behind ms, spread $spread ms)"
else
    echo "FAIL  sound behind picture ${behind:-?} ms, spread ${spread:-?} ms"
    failures=$((failures + 1))
fi

# A microphone set 120 ms late: found, and put right with a click on "Apply" – which sits a line
# lower when the result comes with the note that the flashes varied, so both places are clicked
# (the project of the first run
# is still there: screen and microphone). This time the microphone node names its device, as one
# from the library does, so the measured delay is remembered for it.
python3 -c '
import json, sys
project = json.load(open(sys.argv[1]))
for node in project["nodes"]:
    if node["kind"] == "microphone":
        node["settings"]["microphone"]["device"] = {"id": sys.argv[2], "name": "Test microphone"}
json.dump(project, open(sys.argv[1], "w"))
' "$XDG_DATA_HOME/multicorder/Projects/Current.multicorder" "$sink.monitor"
out=$(run --script "wait 6; select microphone; delay 120; wait 3; sync screen microphone; idle; wait 1; shot $SANDBOX/sync-late.png; click 724 436; click 724 419; wait 1; status; shot $SANDBOX/sync-applied.png; quit")
show "$out"; [ -n "${SYNC_KEEP:-}" ] && echo "$out" >> "$SYNC_KEEP/sync-test.log"
late=$(echo "$out" | sed -nE 's/^sync: sound behind picture ([-+][0-9.]+) ms.*/\1/p')
applied=$(echo "$out" | sed -nE 's/^status: .Microphone. audio delay ([-0-9.]+) ms/\1/p' | tail -1)
check "the app ran to its end" "$out" '^ended: 0$'
# (The stand-in camera places a flash to about ±15 ms and the sound server a stream to a few more:
# two runs can be 40 ms apart with nothing changed.)
if [ -n "$late" ] && python3 -c "import sys; sys.exit(0 if 80 < float('$late') < 170 else 1)"; then
    echo "ok    the late microphone is found ($late ms behind the picture)"
else
    echo "FAIL  the late microphone: ${late:-?} ms behind the picture, expected about 120"
    failures=$((failures + 1))
fi
if [ -n "$applied" ] && [ -n "$late" ] && python3 -c "import sys; sys.exit(0 if abs(float('$applied') - (120 - float('$late'))) <= 2.5 else 1)"; then
    echo "ok    Apply sets the delay that puts it right ($applied ms)"
else
    echo "FAIL  after Apply the delay is ${applied:-?} ms"
    failures=$((failures + 1))
fi
remembered=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$XDG_DATA_HOME/multicorder/sync-offsets.json" "$sink.monitor" 2> /dev/null)
if [ -n "$applied" ] && python3 -c "import sys; sys.exit(0 if float('${remembered:-nan}') == float('$applied') else 1)" 2> /dev/null; then
    echo "ok    … and it is remembered for that microphone ($remembered ms)"
else
    echo "FAIL  remembered for the microphone: ${remembered:-nothing}"
    failures=$((failures + 1))
fi
[ -n "${SYNC_KEEP:-}" ] && cp "$SANDBOX"/sync-*.png "$SYNC_KEEP"/ 2> /dev/null

if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
