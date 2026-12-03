#!/bin/bash
# A walk through the whole interface with the pointer, to find what ends the program: every kind
# of node with its inspector, every entry of every menu, the transport, the modes, the live
# panel's arrangements, the edit's tools, the windows the app opens. Nothing is judged but
# this: the app does every step, ends by itself, and no thread of it leaves last words in
# crash.log. Runs on the throwaway desktop of capture-sandbox.sh, about three minutes:
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/tour-test.sh
#
# Left out on purpose: monitoring on headphones and the start of "Check Sync" (both would be
# heard and seen in the room), and inviting a guest (it calls the meeting point on the network).
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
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
# One run of the app: it has to do all its steps (the last one prints "edit: …"), end with 0 and
# leave no crash log.
tour() { # name, script
    local out
    rm -f "$SANDBOX/state/multicorder/crash.log"
    out=$(timeout 150 "$app" "${@:3}" --script "$2" 2>&1; echo "ended with $?")
    check "$1: every step done" "$out" "^edit: "
    check "$1: the app ended by itself" "$out" "ended with 0"
    if echo "$out" | grep -q "FAILED"; then
        echo "FAIL  $1: a step failed"
        echo "$out" | grep "FAILED" | head -3 | sed 's/^/          /'
        failures=$((failures + 1))
    fi
    if [ -e "$SANDBOX/state/multicorder/crash.log" ]; then
        echo "FAIL  $1: something panicked"
        head -4 "$SANDBOX/state/multicorder/crash.log" | sed 's/^/          /'
        failures=$((failures + 1))
    else
        echo "ok    $1: nothing panicked"
    fi
    last=$out
}
# The file manager and the browser are not opened for real, and file dialogs are answered
mkdir -p "$SANDBOX/bin" "$SANDBOX/takes" "$SANDBOX/projects"
printf '#!/bin/sh\necho "$@" >> "$SANDBOX/opened.log"\n' > "$SANDBOX/bin/xdg-open"
chmod +x "$SANDBOX/bin/xdg-open"
: > "$SANDBOX/opened.log"
PATH=$SANDBOX/bin:$PATH
mkdir -p "$SANDBOX/config/multicorder"
printf '{"recordingsFolder": "%s"}' "$SANDBOX/takes" > "$SANDBOX/config/multicorder/settings.json"
[ -e "$SANDBOX/dialog" ] && printf '%s\n' "$SANDBOX/projects/Tour" > "$SANDBOX/dialog"

# Where things are in the sandbox's window (1058 × 692 points)
file="click 18 13"; edit="click 52 13"; view="click 90 13"; help="click 130 13"; recording="click 185 13"; window="click 251 13"
aside="click 520 180"

echo "== Every kind of node, each with its inspector"
kinds="camera microphone screen window systemaudio testpattern testtone guest guestscreen audioeffect voicecleanup backgroundeffect mirroreffect filtereffect logooverlay textoverlay compositing filerecorder virtualcamera stream"
steps="dialogs on; wait 2"
for kind in $kinds; do steps="$steps; add $kind; wait 0.7"; done
tour "nodes" "$steps; rearrange; wait 1; status; shot $SANDBOX/tour-nodes.png; select guest; wait 0.5; select stream; wait 0.5; select virtualcamera; wait 0.5; select compositing; wait 0.5; quit" --demo
check "nodes: all twenty kinds are on the canvas" "$(echo "$last" | grep -c '^status: node ')" "^2[3-9]$"

echo "== The menus"
tour "View menu" "wait 2; $view; click 112 44; $view; click 112 44; $view; click 122 72; $view; click 122 72; $view; click 119 100; $view; click 119 100; $view; click 175 140; wait 0.5; $view; click 175 140; $view; click 127 236; wait 1; $view; click 180 168; wait 1; $view; click 158 196; wait 1; shot $SANDBOX/tour-view.png; quit" --demo
tour "Help and Window menus" "wait 2; $help; click 165 44; $help; click 174 72; wait 0.7; shot $SANDBOX/tour-shortcuts.png; shortcuts off; $window; click 263 44; wait 1; $window; click 263 44; wait 0.5; compact; wait 0.7; compact off; quit" --demo
check "Help opens the help page" "$(cat "$SANDBOX/opened.log")" "multicorder.net/help"
tour "Recording menu" "wait 2; $recording; click 177 44; wait 2; status; $recording; click 175 72; wait 1; $recording; click 175 72; wait 1; $recording; click 200 180; idle; $recording; click 177 44; idle; wait 0.5; status; $recording; click 200 180; idle; $recording; click 200 220; wait 1; shot $SANDBOX/tour-sync.png; quit" --demo
check "Recording › Record records, and stops again" "$(echo "$last" | grep 'status: recording [tf]' | tr '\n' ' ')" "recording true.*recording false"
check "Recording › Take Snapshot saves a picture, while recording and after" "$(echo "$last" | grep -c "^snapshot: $SANDBOX/takes/Example/Recording .*png")" "^2$"
# ("New Project …" asks for the name: Cancel at 607 413, Create at 671 413 – a row lower than on an
# empty canvas, where the dialog has a paragraph less)
tour "File menu" "dialogs on; wait 2; $file; click 45 140; idle; wait 0.5; $file; click 45 140; wait 0.5; status; $file; click 36 208; wait 0.7; status; mode record; $file; click 45 44; wait 0.7; status; shot $SANDBOX/tour-new-project.png; click 607 413; wait 0.5; status; $file; click 45 44; wait 0.7; click 671 413; wait 1; status; quit" --demo
check "Save Project asks for a file the first time and saves into it after" "$(ls "$SANDBOX/projects")" "^Tour.multicorder$"
check "Render Edit … leads to the Export tab from the canvas" "$(echo "$last" | grep 'status: mode' | sed -n 2p)" "mode Export"
check "New Project … asks for the name" "$(echo "$last" | grep 'status: mode' | sed -n 3p)" "a new project's name is open"
check "… Cancel leaves the project as it was" "$(echo "$last" | grep 'status: project' | sed -n 4p)" "project “Tour” in Some"
check "… Create starts an empty one under the suggested name" "$(echo "$last" | grep 'status: project' | tail -1)" "project “(Untitled Project|Unbenanntes Projekt) [0-9]+” in None"
check "… which has no nodes" "$(echo "$last" | grep '^newproject: “' | tail -1)" "0 node\(s\)"
for template in "267 72" "277 100" "249 128" "255 156" "248 184"; do
    tour "template at $template" "wait 2; $file; click 66 72; wait 0.4; click $template; wait 0.7; key enter; wait 4; status; shot $SANDBOX/tour-template.png; quit" --demo
    check "template at $template: a new project with the template's nodes" "$(echo "$last" | grep '^newproject: “' | tail -1)" "[2-9] node\(s\)"
done

echo "== Transport, modes and the live panel"
# (the three modes come first and stay where they are in every mode: 248, 313, 378; the transport
# follows them: Record 453, Pause 491, Stop 529)
tour "toolbar" "wait 2; click 27 49; click 27 49; click 955 49; wait 0.7; click 955 49; click 993 49; click 993 49; click 1030 49; click 1030 49; click 442 443; click 486 443; click 530 443; click 574 443; click 618 443; click 442 443; wait 0.5; click 620 372; click 681 372; click 704 372; click 673 640; click 673 640; click 699 640; click 699 640; click 453 49; wait 1.5; status; click 491 49; wait 0.7; status; click 491 49; wait 0.7; click 529 49; idle; status; click 313 49; wait 1; status; click 378 49; wait 1; status; click 248 49; wait 0.5; status; enlarge; wait 0.7; enlarge off; shot $SANDBOX/tour-toolbar.png; quit" --demo
check "toolbar: Record, Pause and Stop of the toolbar made a take" "$(ls "$SANDBOX/takes/Example" 2> /dev/null | wc -l)" "^[1-9]"
check "toolbar: … recording, paused, stopped" "$(echo "$last" | grep 'status: recording [tf]' | sed 's/, time.*//' | tr '\n' ';')" "recording true, paused false;status: recording true, paused true;status: recording false, paused false;"
check "toolbar: the three modes, each where it always is" "$(echo "$last" | grep 'status: mode' | sed 's/status: mode \([A-Za-z]*\).*/\1/' | tr '\n' ' ')" "Record Record Record Edit Export Record $"
tour "a take thrown away, and one restarted" "wait 2; record; wait 1.5; discard; idle; wait 0.5; record; wait 1.5; restart; idle; wait 2; stop; idle; status; quit" --demo
# The banner over the canvas after a take: its file in the file manager, and "Cut Now"
tour "the banner after a take" "wait 2; record; wait 2; stop; idle; wait 0.5; click 547 107; wait 0.5; click 675 107; idle; wait 0.7; shot $SANDBOX/tour-cut-now.png; quit" --demo
check "“Cut Now” puts the take on the timeline" "$last" "^edit: [1-9].* 1 media file"

# The buttons next to the output's tabs – the camera, and for a virtual camera the mirror –, the
# camera of the picture across the whole window, the Smart Cut menu with its two groups, and the
# microphone of a camera in the inspector
tour "the live panel's new buttons" "wait 2; click 328 421; idle; add virtualcamera; connect testpattern virtualcamera; live virtualcamera; wait 1; click 307 421; wait 0.4; click 307 421; click 328 421; idle; enlarge; wait 0.6; click 951 102; click 972 102; idle; enlarge off; wait 0.4; click 525 509; wait 0.4; click 502 452; wait 0.5; click 525 509; wait 0.4; key escape; add camera; add microphone; select camera; wait 0.5; click 960 423; wait 0.4; key escape; status; shot $SANDBOX/tour-live.png; quit" --demo
check "the camera button made three pictures" "$(echo "$last" | grep -c "^snapshot: $SANDBOX/takes/Example/.*png")" "^3$"
check "the Smart Cut menu chose “Only Whoever Speaks”" "$last" "smart cut Some\(SpeakerOnly\)"

echo "== The keyboard, and the question before a take is thrown away"
# (the question's three buttons: Discard at 528 348, Stop and Save Instead at 528 376, Keep Recording at 528 404)
tour "keys while recording" "wait 2; key ctrl+shift+m; wait 0.5; key ctrl+shift+m; key ctrl+alt+p; wait 0.5; key ctrl+alt+p; key ctrl+alt+s; idle; rearrange; wait 0.7; key ctrl+z; record; wait 1.5; key ctrl+alt+.; wait 0.5; shot $SANDBOX/tour-question.png; click 528 404; wait 1; status; key ctrl+alt+r; wait 0.5; click 528 376; idle; wait 0.5; status; record; wait 1.5; key ctrl+alt+.; wait 0.5; click 528 348; idle; wait 0.5; status; key ctrl+e; wait 0.5; key ctrl+shift+e; wait 0.5; quit" --demo
check "“Keep Recording” keeps recording, “Stop and Save Instead” stops, “Discard Take” ends it too" "$(echo "$last" | grep 'status: recording [tf]' | tr '\n' ' ')" "recording true.*recording false.*recording false"

echo "== The edit"
edit_start="wait 2; record; wait 2.5; stop; idle; cut; idle; wait 0.7"
tour "Edit menu" "$edit_start; $edit; click 90 236; $edit; click 68 196; $edit; click 56 140; $edit; click 57 168; $edit; click 55 112; $edit; click 58 44; $edit; click 58 44; $edit; click 58 72; $edit; click 83 264; $edit; click 58 292; $edit; click 58 292; wait 0.5; shot $SANDBOX/tour-edit.png; $edit; click 90 320; wait 0.7; status; shot $SANDBOX/tour-normalize.png; key escape; wait 0.4; status; quit" --demo
check "Edit › Normalize Audio … opens its sheet, Escape closes it" "$(echo "$last" | grep 'status: mode' | sed 's/.*“Normalize Audio” is //' | tr '\n' ' ')" "^open closed $"
tour "the edit's tools" "$edit_start; click 73 95; click 107 95; wait 0.4; click 142 95; wait 0.4; click 176 95; wait 0.4; click 73 95; click 478 459; wait 1.5; click 478 459; click 395 459; click 561 459; click 433 459; click 523 459; click 300 508; click 270 508; click 337 508; click 337 508; click 375 508; click 403 508; click 403 508; click 431 508; click 459 508; click 526 508; click 553 508; click 709 508; click 737 508; click 455 600; click 487 508; wait 0.5; click 58 44; shot $SANDBOX/tour-tools.png; quit" --demo
tour "keys in the edit" "$edit_start; key space; wait 1; key space; key left; key shift+left; key right; key shift+right; key up; key down; key home; key end; key home; key i; key o; key x; key b; key a; key n; key n; key shift+z; key plus; key minus; key [; key ]; key ctrl+a; key ctrl+b; key ctrl+d; key ctrl+c; key ctrl+v; key ctrl+x; key ctrl+z; key ctrl+shift+z; key ctrl+y; key ctrl+t; key ctrl+l; key ctrl+l; key delete; key ctrl+z; key shift+delete; key escape; key ctrl+e; wait 0.7; shot $SANDBOX/tour-keys.png; quit" --demo
other=$(ls "$SANDBOX/takes/Example"/*.mp4 2> /dev/null | head -1)
tour "a file dropped onto the edit" "$edit_start; drop ${other:-$SANDBOX/none.mp4}; idle; wait 0.7; quit" --demo
check "the dropped file is in the edit's media, next to the take" "$last" "^edit: .* 2 media file"
tour "Smart Cut" "$edit_start; click 600 50; wait 1; shot $SANDBOX/tour-smart-cut.png; click 688 472; wait 1; shot $SANDBOX/tour-rough-cut.png; quit" --demo
# … and with the template that follows whoever speaks, chosen from the sheet's menu (the sheet is
# a row shorter then: "Create Rough Cut" sits higher)
tour "Smart Cut by who speaks" "$edit_start; click 600 50; wait 1; click 525 324; wait 0.5; click 525 449; wait 0.5; shot $SANDBOX/tour-smart-cut-speaker.png; click 687 456; wait 1; quit" --demo
tour "the render sheet" "$edit_start; click 491 50; wait 1; status; shot $SANDBOX/tour-export-sheet.png; quit" --demo
check "“Render Edit …” in the toolbar opens its sheet" "$(echo "$last" | grep 'status: mode')" "mode Edit.*the render sheet is open"

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
