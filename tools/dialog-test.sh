#!/bin/bash
# Every place of the app that opens a file dialog of the desktop, end to end through the portal:
# the recordings folder asked for by Record, by the File menu and by an export; a file output's
# own folder; a logo's picture; Open, Save As and Import; a dialog dismissed, the app's own
# "Cancel" while one is open, and a desktop that has no file dialog at all. The buttons are
# pressed where a pointer would press them. Runs on the throwaway desktop of capture-sandbox.sh,
# whose file dialogs are answered by tools/dialog-answers.py – about two minutes:
#
#   cargo build --release --workspace --bins --examples && tools/capture-sandbox.sh tools/dialog-test.sh
#
# (Up to 0.2.0 any of these dialogs ended the program, and no test had ever opened one.)
set -u
# (inside the sandbox for real: with only SANDBOX set – left over from looking into a kept one –
# the app would run on the real desktop, with the real project)
[ -n "${SANDBOX:-}" ] && [ "${XDG_RUNTIME_DIR:-}" = "$SANDBOX/rt" ] || { echo "run me through tools/capture-sandbox.sh" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
app=${MULTICORDER:-$root/target/release/multicorder}
[ -x "$app" ] || { echo "no app at $app (cargo build --release, or set MULTICORDER)" >&2; exit 2; }
[ -e "$SANDBOX/dialog" ] || { echo "the sandbox has no file dialogs (python-dbus and PyGObject are needed)" >&2; exit 2; }
export MULTICORDER_LANG=en
# Here the app asks for its folder: none is given from outside.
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
answer() { printf '%s\n' "$@" > "$SANDBOX/dialog"; }
asked() { wc -l < "$SANDBOX/dialog.log"; }
last_asked() { tail -1 "$SANDBOX/dialog.log"; }
forget_folder() { rm -f "$SANDBOX/config/multicorder/settings.json"; }
run() { timeout 120 "$app" "$@" 2>&1; echo "ended with $?"; }
# The file manager is not opened for real: what would be shown is noted instead.
mkdir -p "$SANDBOX/bin"
printf '#!/bin/sh\necho "$@" >> "$SANDBOX/opened.log"\n' > "$SANDBOX/bin/xdg-open"
chmod +x "$SANDBOX/bin/xdg-open"
: > "$SANDBOX/opened.log"
PATH=$SANDBOX/bin:$PATH

# Where the buttons are in the sandbox's window (1058 × 692 points)
record="click 453 49"; stop="click 529 49"
menu_file="click 18 13"; menu_open="click 33 112"; menu_save_as="click 42 168"
menu_choose_folder="click 95 248"; menu_show_recordings="click 107 276"
waiting_cancel="click 660 376"
# "Save the changes?" before another project is opened: Save 529 362, Don't Save 529 390, Cancel 529 418
dont_save="click 529 390"

echo "== Record with no folder chosen"
mkdir -p "$SANDBOX/takes"
answer "after 2" "$SANDBOX/takes"
out=$(run --demo --script "dialogs on; wait 2; $record; wait 1; status; shot $SANDBOX/waiting.png; idle; wait 3; status; $stop; idle; cut; quit")
check "the app ran to its end" "$out" "ended with 0"
check "Record asks for the recordings folder" "$out" "dialog: opened for RecordingsFolder\(Record\)"
check "the desktop is asked for a folder, starting in the videos folder" "$(last_asked)" "open \| Choose the folder for your recordings.*folder True.*from $SANDBOX/videos"
check "meanwhile the window draws and says it is waiting" "$out" "a dialog is open: true"
check "… and gives a picture of itself" "$out" "shot: $SANDBOX/waiting.png"
check "the answer starts the recording" "$out" "status: recording true"
check "the take is in the chosen folder" "$out" "take: $SANDBOX/takes/Example/Recording .*mp4 \(.*, 0 dropped\)"
check "the folder is remembered" "$(cat "$SANDBOX/config/multicorder/settings.json" 2> /dev/null)" "\"recordingsFolder\": \"$SANDBOX/takes\""
take=$(echo "$out" | sed -n 's/^take: \(.*\.mp4\) (.*/\1/p' | head -1)

echo "== Record again"
before=$(asked)
out=$(run --demo --script "dialogs on; wait 2; $record; wait 2.5; status; $stop; idle; quit")
check "records at once" "$out" "status: recording true"
same "nobody is asked a second time" "$(asked)" "$before"

echo "== The dialog dismissed"
forget_folder
answer cancel
out=$(run --demo --script "dialogs on; wait 2; $record; idle; wait 0.5; status; quit")
check "the app ran to its end" "$out" "ended with 0"
check "nothing chosen" "$out" "dialog: answered for RecordingsFolder\(Record\): nothing chosen"
check "no recording" "$out" "status: recording false"
check "no folder" "$out" "status: recordings folder None"

echo "== The dialog closed by its window"
forget_folder
answer "after 2" closed
out=$(run --demo --script "dialogs on; wait 2; $record; idle; wait 2; status; quit")
check "counts as nothing chosen" "$out" "dialog: answered for RecordingsFolder\(Record\): nothing chosen"
check "no recording" "$(echo "$out" | grep 'status: recording [ft]' | tail -1)" "recording false"
check "no folder taken in its place" "$out" "status: recordings folder None"

echo "== “Cancel” in the app while the dialog is open"
answer "after 30" "$SANDBOX/takes"
out=$(run --demo --script "dialogs on; wait 2; $record; wait 1; status; $waiting_cancel; wait 0.5; status; quit")
check "the app waits for the dialog" "$out" "a dialog is open: true"
check "… and stops waiting on Cancel" "$out" "a dialog is open: false"
check "no recording" "$(echo "$out" | grep 'status: recording [ft]' | tail -1)" "recording false"

echo "== File › Choose Recordings Folder …"
mkdir -p "$SANDBOX/other"
answer "$SANDBOX/other"
out=$(run --demo --script "dialogs on; wait 2; $menu_file; $menu_choose_folder; idle; wait 0.5; status; quit")
check "the menu entry asks" "$out" "dialog: opened for RecordingsFolder\(Nothing\)"
check "the chosen folder is the recordings folder" "$out" "status: recordings folder Some\(\"$SANDBOX/other\"\)"
check "nothing is recorded by that" "$out" "status: recording false"

echo "== File › Show Recordings in File Manager, no folder chosen"
forget_folder
mkdir -p "$SANDBOX/shown"
answer "$SANDBOX/shown"
out=$(run --demo --script "dialogs on; wait 2; $menu_file; $menu_show_recordings; idle; wait 0.5; status; quit")
check "asks for the folder first" "$out" "dialog: opened for RecordingsFolder\(Show\)"
check "then shows it" "$(cat "$SANDBOX/opened.log")" "^$SANDBOX/shown$"

echo "== A file output's own folder (inspector)"
forget_folder
mkdir -p "$SANDBOX/own"
answer "$SANDBOX/own"
out=$(run --demo --script "dialogs on; wait 2; select filerecorder; wait 0.5; click 827 523; idle; wait 0.5; status; $record; wait 2.5; $stop; idle; cut; quit")
check "“Choose …” asks for a folder" "$out" "dialog: opened for OutputFolder"
check "the output records into it" "$out" "status: “Recording” records into Some\(\"$SANDBOX/own\"\)"
check "… without a recordings folder" "$out" "take: $SANDBOX/own/Example/Recording .*mp4"
same "… and without asking for one" "$(grep -c 'RecordingsFolder' <<< "$out")" "0"

echo "== A logo's picture (inspector)"
answer "$root/packaging/icons/256.png"
out=$(run --demo --script "dialogs on; wait 2; add logooverlay; wait 0.7; click 872 208; idle; wait 0.5; status; quit")
check "“Choose …” asks for a picture" "$(last_asked)" "open \| Choose the picture for the logo.*folder False.*filters Images"
check "the logo shows it" "$out" "status: “Logo” shows the logo Some\(\"256.png\"\)"
same "the picture is among the app's logos" "$(find "$SANDBOX/data" -name 256.png | wc -l)" "1"

echo "== Save As … and Open …"
mkdir -p "$SANDBOX/projects"
answer "$SANDBOX/projects/My Show"
out=$(run --demo --script "dialogs on; wait 2; $menu_file; $menu_save_as; idle; wait 0.5; status; quit")
check "Save As asks for a file, suggesting the project's name" "$(last_asked)" "save \| Save the Project.*name Example.multicorder.*filters Multicorder"
check "the project is saved under the name given, with its ending" "$(ls "$SANDBOX/projects")" "^My Show.multicorder$"
check "… and carries that name" "$out" "status: project “My Show” in Some\(\"$SANDBOX/projects/My Show.multicorder\"\)"
"$root/target/release/examples/seed_project" "$SANDBOX/seed" 3 > /dev/null 2>&1
cp "$SANDBOX/seed/multicorder/Projects/Current.multicorder" "$SANDBOX/projects/Three Files.multicorder"
answer "$SANDBOX/projects/Three Files.multicorder"
out=$(run --demo --script "dialogs on; wait 2; $menu_file; $menu_open; idle; wait 1; status; $dont_save; wait 1; status; quit")
check "Open asks for a project file" "$(last_asked)" "open \| Open a Project.*folder False.*filters Multicorder"
check "the open project has work that is in no file: the app asks what to do with it" "$out" "^open: asking what to do with the open project's unsaved work"
check "… and waits for the answer" "$(echo "$out" | grep 'status: project' | head -1)" "status: project “Example”"
check "“Don't Save”: the project is the one opened" "$(echo "$out" | grep 'status: project' | tail -1)" "status: project “Three Files”"
check "… with its nodes" "$out" "status: node “File 3” \(FileRecorder\)"

echo "== Import … (edit)"
answer "${take:-$SANDBOX/none.mp4}"
out=$(run --demo --script "dialogs on; wait 2; mode edit; wait 0.7; click 205 143; idle; wait 1; quit")
check "Import asks for files, several at once" "$(last_asked)" "open \| Choose videos, sounds or pictures for the edit.*several True.*filters Media"
check "the file is in the edit's media" "$out" "edit: .* 1 media file\(s\)"

echo "== Export"
mkdir -p "$SANDBOX/exports" "$SANDBOX/takes2"
answer "$SANDBOX/takes2"
# (the folder is forgotten after the take: the export then has none to go to)
printf '{"recordingsFolder": "%s"}' "$SANDBOX/takes" > "$SANDBOX/config/multicorder/settings.json"
out=$(run --demo --script "dialogs on; wait 2; record; wait 2; stop; idle; cut; idle; folder none; export h264; idle; wait 0.5; idle; quit")
check "an export with no folder asks for the recordings folder" "$out" "dialog: opened for RecordingsFolder\(Export\)"
check "… and goes on into it" "$out" "exported: $SANDBOX/takes2/Example/Example.mp4"
answer "$SANDBOX/exports"
out=$(run --demo --script "dialogs on; wait 2; record; wait 2; stop; idle; cut; idle; mode export; wait 0.7; click 205 332; idle; wait 0.5; status; click 215 411; wait 0.5; idle; quit")
check "“Choose …” asks where this export goes" "$out" "dialog: opened for ExportFolder"
check "the export goes there" "$out" "status: .*export goes to Some\(\"$SANDBOX/exports\"\)"
check "… when Export is pressed" "$out" "exported: $SANDBOX/exports/Example.mp4"

echo "== A desktop without a file dialog"
forget_folder
# (the sandbox's own one, by its number: a name would also match an editor that has the file open)
kill "${SANDBOX_DIALOG_ANSWERS:-}" 2> /dev/null
sleep 0.5
out=$(run --demo --script "dialogs on; wait 2; $record; idle; wait 3; status; $stop; idle; cut; quit")
check "the app ran to its end" "$out" "ended with 0"
check "the app is told there is none" "$out" "dialog: answered for RecordingsFolder\(Record\): NO dialog on this desktop"
check "it records all the same" "$out" "status: recording true"
check "… into Multicorder in the videos folder" "$out" "take: $SANDBOX/videos/Multicorder/Example/Recording .*mp4"

echo
if [ $failures -eq 0 ]; then echo "all passed"; else echo "$failures failed"; fi
exit $failures
