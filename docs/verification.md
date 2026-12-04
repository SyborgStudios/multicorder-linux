# What was checked on Linux, and how

State of 2 December 2026. Every line under "Checked" was run on the machine below and measured
or looked at; nothing is listed there because it compiles. What could not be run is at the end.

**Machine:** Intel Core i3-8100T (4 cores), UHD Graphics 630, Logitech C270 webcam, RØDE NT1 5th
Gen. Omarchy 4.5 (Arch Linux, kernel 7.2), Hyprland 0.56.2 on Wayland, PipeWire 1.6.9, GStreamer
1.28.8, Mesa 26.2.5, xdg-desktop-portal 1.22.1 with the Hyprland backend 1.4.1, Rust 1.100.

Picture against sound was measured with ffmpeg as an independent witness: the test picture
flashes white on every full second, the test tone beeps on it; the frames' brightness and the
beeps' onsets are read from the finished file.

## Checked

### Tests

243 automated tests pass (`cargo test`): 139 of the project model (126 ported from the Mac's), 85
of the engine, 19 of the app. One engine test uploads pictures to the real graphics card and reads
them back (Vulkan and OpenGL).

One of the app's tests (4 December) plays 100 seconds of two captures that show the same
window – the second one the same, a few pictures late, a whole look late, or at a lower rate,
in either order – and Smart Cut has to stay with the capture it follows: it never changes (at
a lower rate once at most). With the margin taken out of that logic the test fails with 264
changes.

On 4 December, on the code of release 0.4.1 (the review's fixes, no new features), every test
tool of `tools/` ran once more, one after the other on the throwaway desktop – 391 checks, all
pass: screen capture 18, file dialogs 51 and 11 with the real GTK dialog, the live panel 55,
Smart Cut by microphone 24, Check Sync 13, joining a take, normalizing and new projects 63, the
walk through the interface 91, the review's scenarios 65 (the full disk is said while the take
runs, its file ends at 5.2 s, the app stays at 181 MB). Of the trial programs: the format run,
13 of 13; the stream key against two servers, 14 of 14; outputs joining a take – no picture
dropped, picture against sound at +1 ms in every file, beeps and flashes of all files on the
same moments of the take.

On 2 December, on the code of release 0.4.0, every test tool of `tools/` ran once more, one
after the other on the throwaway desktop – 324 checks, all pass: screen capture 18, file
dialogs 49 and 11 with the real GTK dialog, the live panel 55, Smart Cut by microphone 24,
Check Sync 13, joining a take, normalizing and new projects 63, the walk through the interface
91 – and the format run, 13 of 13. The first such run that day had two failures, neither in
the app's doing: see "What testing changed" (the empty line of Check Sync's result; a test that
expected a wording the build under test did not have yet).

### Recording

| | Result |
|---|---|
| Test picture and tone into MP4, H.264 on the graphics card (VA-API) | picture − sound **+0.1 ms**, three runs within ±0.3 ms |
| The same with x264, OpenH264, x265 (CPU) | −0.0, −0.1, +0.1 ms |
| MOV with HEVC (VA-API) | −0.0 ms |
| Pause in the middle | time removed, length exact (8.00 s of 10 s) |
| Formats: HEVC, PCM in MOV, mix / separate / both, portrait 1080×1920, 720p60, 1440p, M4A, WAV | all written and read back, sync within 1 ms (720p60: 7 ms, half a frame) |
| Three files at once, one fed by another (chained), with a pause | equal lengths to the millisecond, all three in sync (+1 ms, the chained one +1…+2 ms over four runs), every flash of the first file in the chained one |
| A file showing two other files side by side (720p each) | both halves within +0…+2 ms of the sound in two of three runs, −1…+10 ms in the third, where the two files it shows were at +0…+5 ms themselves (the machine was busy); no flash missing |
| Killed with SIGKILL after 16 s of recording | **14.98 s** readable by ffmpeg, all 420 pictures decode, still in sync |
| No frames dropped in any of these | |

The format run (`formats`) fails by itself when a flash is more than 12 ms from its beep or when
one is missing. All 13 of its cases pass, each at +1 ms (720p60: −7 ms).

(30 November, after the day's changes, which do not touch recording: the first full run had
one case fail – the file showing two other files, the case that is sensitive to what else the
machine does; its figures were not kept. Run alone three times it passed each time at +1…+2 ms
with every flash there, and a second full run passed all 13.)

### Several files at once

Three files with pictures at once is real work for this computer, and up to version 0.2.0 it did
not hold when something else was drawing on the same graphics card – Multicorder's own window
was enough. Measured on 27 November, old build against new in the same hour:

| | 0.2.0 | now |
|---|---|---|
| `formats`' three files (two of them 1080p, one chained), Multicorder's window open next to it, 8 s, two runs each | 4 to 7 of 8 flashes in the files, −18 to +15 ms | **all 8 in every file, +1 to +3 ms** |
| The app itself recording three 1080p files of test pictures, its window open, 15 s | 399, 420 and 428 of 455 pictures in the files | **454 or 455 of 455 in every file**, three runs |
| The same, 10 s | 253 to 286 of 305 (two runs) | 304 or 305 of 305 (two runs) |
| How often the interface draws (demo project) | 60.0 frames a second – the screen's rate | 29.9 |
| Processor time of the app showing the demo project for 17 s | 2.40 s | 1.37 s |

What made the difference, tried apart (`formats`' three files, window open): with the window at
30 frames a second but pictures still read back in the output's own thread, flashes were
missing and up to 23 ms off as before; with the window still at 60 but pictures read back on
the file's writer thread, all were there at +1 to +3 ms. The outputs then draw 33.3 ms apart
with none of 150 late, while a picture waits 15 to 23 ms for the graphics card
(`MULTICORDER_TIMING=1`) – a wait the output used to sit through itself.

Where the flashes lie in those files of the app: within +0 to +3 ms of their beeps in 10 of
the 15 files of five runs; in the other five, single flashes strayed – a picture early (−31 ms)
at worst, more often 10 to 20 ms. No picture was missing in any of them. Each of those outputs
has a test picture of its own; the likely reason is that a picture is stamped with a smoothed
time rather than with the time of what it shows, which is off by up to a picture when source
and output happen to tick at the same moment. That was so before (it shows in older runs as
"+1 to +4 ms" and "+1 to +9 ms") and is not followed up here.

### Sources

- Camera (C270): 1280×720 through Motion JPEG – the mode picker prefers it over the 7.5 fps the
  camera offers raw at that size. Through PipeWire, and through V4L2 directly.
- All four microphones at once, with the PulseAudio protocol and with PipeWire natively.
- System audio: a tone played into a virtual output is captured at the level it was played, with
  both audio back ends.
- Screen and window: see "Screen capture" below.
- A source switched off on its node: the engine no longer lists it as running and its picture is
  gone; switched on, it runs again (test picture, and the C270 from the script). Its cables and
  its place in the arrangement stay; the model's tests cover what a recording would be missing.
- Sound moved earlier (a negative audio delay): a tone played into a virtual output and recorded
  through a microphone node set to 0, −300, −400 and +250 ms is in the file at the same level
  (−13.5 dB each time), nothing dropped, picture and sound of the same length. Live, with
  `--selftest-sync-click --advance 200` and `400`: all six clicks reach the output's mix, 193.5
  and 391.9 ms early.

### Live picture and sound

- Compositor: side by side with spacing, rounded corners and background colour; picture in
  picture; text overlay with system fonts; mirror and filter looks – looked at as pictures.
- Colours of a recording against what was drawn: within 4 of 255.
- Monitoring on an output device, captured back through system audio: 200 ms round trip, of which
  150 ms is the mixer's own, deliberate delay.
- Clear Voice: the processed track stays on the sample with the direct one (0.0 ms); "light"
  lowers a tone by 11.6 dB, "strong" silences it.
- Background effect: segmentation runs at the camera's rate (24 fps in room light), blur and
  replacement both produce pictures.

### Snapshots, the mirrored preview, the eye (30 November)

`tools/live-panel-test.sh` does on the throwaway desktop what a hand would do, 55 checks, all
pass:

- **Snapshots.** The camera button of the live panel saves `<output> <date time>.png` into the
  project's folder inside the recordings folder: a PNG of 1920 × 1080 with the test picture's
  grey bar on the left and its blue one on the right. Recording › Take Snapshot and Ctrl+Alt+S do
  the same (and Ctrl+Alt+S is not taken for Ctrl+S: no project is saved, no dialog opens). Two in
  the same second get names of their own (" (2)"). One taken while recording lands next to the
  take, and the take is whole (0 pictures dropped). With no recordings folder chosen the button
  asks for it and takes the snapshot once the dialog is answered; the dialog dismissed, nothing
  is written and no folder is taken. An output with a folder of its own gets its snapshots
  there. An output with no picture connected has a button that does nothing.
- **Global shortcuts**, for the first time pressed by a machine: with the launcher entry in the
  throwaway desktop's data folder, its compositor lists all eight
  (`record-stop`, `pause`, `snapshot`, `layout-1` … `layout-5`); triggered through the
  compositor, `snapshot` saves a picture before and during a recording, `record-stop` starts
  and stops it, `pause` pauses and resumes.
- **A virtual camera is previewed mirrored**: in the live panel the test picture's blue bar is
  on the left; the snapshot of the same output – what the meeting gets – has it on the right.
  The button next to the output's tabs switches it off and on, and the choice comes back with
  the project. The Mini Control shows the picture unmirrored, as on the Mac.
- **Selecting and dragging follow the mirrored picture**: with two pictures side by side, a
  click on the right half selects the one that is the left half of the program; dragged 100
  points to the left on the screen it moves right in the program by 0.10 of its width (and with
  the mirror off the same click and drag select and move the other one, the other way). A
  corner dragged inwards takes its edge along while the opposite edge stays (frame 0.102, 0.204,
  0.398 × 0.796 from 0, 0, 0.5 × 1).
- **The eye**: a selected picture is hidden by it, stays selected with its settings in view,
  and the same button shows it again in the same place.
- **Whose microphone is whose**: chosen from the menu in the live panel's Smart Cut section and
  from the one in the camera's inspector, taken away again; the node then reads
  "Microphone: …". The two templates that follow whoever speaks are chosen from the live
  panel's menu and are saved with the project.

Looked at as pictures, in English and in German: the states of all of this, the notice "Snapshot saved · Show in
File Manager" on the program picture (on a small picture the link alone), the Recording menu,
the list of shortcuts, the Smart Cut sheet of the edit with its two groups of templates (a row
shorter for the templates that follow who speaks), the rows of cameras and microphones in the
live panel with the hint to link them, and the Mini Control: its whole transport row – five
buttons and the time – fits the window on Linux with room to spare, so the Mac's widening of
it had nothing to fix here.

### Smart Cut by microphone (30 November)

`tools/voices-test.sh` makes two people out of test signals: two cameras that show plain red
and plain blue (PipeWire video nodes the app lists as cameras), and two microphones (the
monitors of two silent sinks). When "Ben speaks", a tone goes into his microphone and, 12 dB
more quietly, into Anna's – as her microphone would hear him across a table. Four seconds of
silence, Ben for six, Anna for six, silence. 24 checks, all pass; in every run both cameras are
seen to keep delivering pictures (their counts rise from status to status):

| | Result |
|---|---|
| Levels the app measures while Ben speaks | his microphone −13 dB, Anna's −26 dB; both count as speaking |
| The voice taken to lead, looked at 2, 8, 14 and 18 s into the take | nobody, Ben's microphone, Anna's microphone, nobody |
| "Only Whoever Speaks", live | the program shows Anna, Ben, Anna, and stays with Anna in the silence |
| The recorded file at those moments | **red, blue, red, red** (Anna's camera is the red one); 0 pictures dropped |
| The take's log | Ben leads from about 5 s to 11 s, Anna to about 17 s; each camera with its microphone |
| "Smart Cut …" in the edit on two files, each camera in its own, both with both microphones | three scenes: Anna alone from 0 s, Ben alone from about 5 s, Anna alone from about 11 s |
| The exported film at those moments | **red, blue, red, red** |
| The same conversation with the cameras not given their microphones | nobody leads; the picture stays with the first camera throughout (red, red, red, red), as before |
| A camera's microphone taken away, changed and given back while it runs | the camera delivers on: 45, 109, 147, 211 pictures at 2, 4, 5 and 7 s. (The first build of this opened the camera anew each time – 108 pictures, then 1 – see "What testing changed".) |

The stand-ins are removed at the end; the default input and output of the desktop were the same
before and after.

### Outputs that join a running take (2 December)

A file output added or wired up while a take is recorded starts a file of its own right then;
the edit puts the file where it joined. Ported from the Mac's 1.1 (and the Windows port of it).

The engine by itself, `cargo run --release -p mc-engine --example join_take`: one output records
test picture and tone from the start; after 2 s a second one joins with sound only; after 3.5 s
it gets the picture too; after 5.5 s a third joins and is deleted again after 7 s; stop after
8.5 s. The trial fails by itself when any of this does not hold. Eleven runs, all pass:

| | Result |
|---|---|
| Files written | four: the first from 0.00 s of the take, the second output's sound file (M4A) from 2.00…2.01 s, its file with picture and sound from 3.51 s, the third output's from 5.51 s |
| How long joining holds up the caller | 2 to 10 ms (the encoder on the graphics card is ready in about 10 ms) |
| Pictures the running files lose while another one joins | **none**, in any run |
| Picture − sound inside each file | +0…+1 ms, in the joined ones too |
| Beeps of every joined file against the first file's, on the clock of the take (the file's own time plus where it joined) | **±0 ms** |
| Flashes, the same way | −1…+1 ms |
| The two files of the output that went on in a new one | the first one's sound reaches 5 to 13 ms past the beginning of the second one's – the padding of its last AAC frame (a frame is 21 ms), not sound that is there twice; in the edit the two lie one after the other on the same track |
| The deleted output's file | ends where it was deleted: picture to about 7.0 s, sound 0.15 s earlier (it is mixed that much behind real time and no longer arrives) |
| The first pictures of joined files | the test picture (brightness 113 in each of the first four pictures of six files), no black or stale picture |

(A beep that is sounding when a file begins is found where the file begins, not where the beep
began: the first version of the trial took that for 35 ms of error. It leaves such beeps out now.)

With the encoders on the processor instead (`MULTICORDER_H264_ENCODER=x264enc` and
`openh264enc`), two runs each, all pass with the same figures: joining takes 2 to 10 ms, no
picture dropped, picture − sound +0…+2 ms, beeps ±0 ms and flashes within 1 ms of the first
file's. (That the encoder asked for wrote the files: x264's carry its mark, OpenH264's are
"Constrained Baseline" where the graphics card writes "High".)

The Windows port had to let twelve pictures instead of four wait for a file's writer, because
starting another encoder there stalls the graphics card for 0.3 s. Nothing of the kind shows
here – an encoder is ready in 10 ms and the running files lose nothing –, so the four stay.

In the app, `tools/workflow-test.sh` (63 checks, all pass) does it with the real buttons'
doing – a file output added while recording, wired to the tone, then to the picture, a third
one added, wired to the picture and deleted – and asks ffprobe what is in the files:

| | Result |
|---|---|
| While only its sound is wired | the new output writes an M4A of its own, "from 2.27 s into the take" |
| Given the picture too | it goes on in an MP4 from 4.05 s; the M4A is 1.79 s long – it ends where the MP4 begins |
| The files | the first: picture and sound, 10.06 s, the length of the take; the joined output's second file: picture and sound, 6.02 s, to the end of the take; the output wired to the picture alone: a picture only, 1.80 s; no picture dropped in any |
| The first picture of the joined file | the program picture: grey bar on the left, blue on the right |
| Its flashes, counted on the take's clock | all six within 1 ms of one of the first file's ten |
| "Cut Now" | the first file at 0.00 s, the joined output's sound at 2.27 s and, on the same track, at 4.05 s, its picture at 4.05 s, the deleted output's file at 6.47 s – each where it joined. The joined output's sound is the first file's over again and is switched off, in both its files alike |
| The saved project | the take's log knows what all three outputs recorded, the deleted one's too; the edit keeps where each file joined |

Looked at as pictures: the canvas while three files are written, the banner after the take, the
edit with the joined files on tracks of their own, each beginning where it joined.

### Normalize Audio (2 December)

`tools/workflow-test.sh`, on a take of the test tone (a beep every second: the app measures it
at −25.0 LUFS with peaks at −17.1…−17.7 dBFS). ffmpeg's own meters (`ebur128`, `volumedetect`)
judge the rendered files:

| | Result |
|---|---|
| By loudness to −16 LUFS, each clip | the clip is set to +9.0 dB; the edit rendered to WAV measures **−16.0 LUFS** |
| Ctrl+Z | one step: back to 0 dB |
| The clip split in two, one half selected, by peak to −20 dBFS | only that half changes (−2.3 dB in one run, −3.2 dB in another: the beeps' peaks differ a little from take to take) |
| Nothing selected, by loudness to −16 LUFS, all together | both halves go up by the same amount (10.0 dB; 10.3 dB) and stay as far apart as they were (2.3 dB; 3.2 dB) |
| By peak to −6 dBFS, each clip | the highest sample of the rendered WAV is at **−6.0 dBFS** |
| To −5 LUFS (+20 dB) | the app says the peaks of both clips now go over full scale; rendered "as recorded" they stop at 0.0 dBFS |
| The ways in | Edit › Normalize Audio …, a clip's right-click menu and "Normalize …" in the inspector each open the sheet; its button measures, sets the clips and closes it; Escape closes it |

The clip's label on the timeline reads "· +10 dB", its volume in the inspector goes to +24 dB.
Looked at as pictures, in English and in German: the sheet, the clip's menu, the notice
"Normalized 1 clip(s)."

### New projects (2 December)

`tools/workflow-test.sh` and the File menu's entries in `tools/tour-test.sh`, the dialog's field
typed into and its buttons clicked:

- "New Project …" asks for a name and suggests the next "Untitled Project N" that is no folder
  yet, selected, so that typing replaces it. Escape, Cancel and a click outside leave the
  project as it was, the take on its timeline included.
- While a take is recorded, and after Stop until its files are closed, the entry is greyed out
  and asking by script is refused (asked two seconds into a take, and right after Stop).
- A name whose folder holds recordings already gets a number: "Measuring" becomes "Measuring 2",
  a notice says so, the folder is made at once, and the first take lands in it; the folder of
  the project before holds what it held.
- The new project starts with an empty edit and no take to cut ("Cut Now" is gone with the
  project it belonged to); the working copy saved at the end is the new, empty project.
- "New from Template" asks the same question and builds the template under that name (all five,
  with the real camera and microphones).
- A template chosen on an empty canvas builds its nodes in the open project: name and edit stay.
- Looked at as pictures, in English and in German: the question on a canvas with nodes and what
  it leaves behind, the notice about the name.

### Smaller things that came along (2 December)

- The toolbar begins with Record | Edit | Export, which stay in place in every mode; the record
  buttons follow them in Record, and elsewhere only while a recording runs. Each of the three
  modes and Record, Pause and Stop are clicked where they are now (`tour-test`).
- "Export Edit …" is "Render Edit …" (File menu, toolbar, sheet, its button "Render Video" or
  "Render Audio", the list of shortcuts); the hand-off to Loom is gone from the Export tab.
- The Mini Control is 376 × 322 points, as on the Mac (344 for its content, 16 around it), its
  preview 16:9 across that width – the compositor reports the window at that size, and the
  picture of it shows the whole transport row with room on both sides.
- A camera and a microphone of the same name are two rows of the library (from the Windows
  port's 1.1.1, where a webcam's two rows shared one id). Tried with a stand-in camera and a
  stand-in microphone, both called "Twin-Device", and the app built both ways: as it was, a
  double-click on the camera's row added nothing, and one on the microphone's row added a
  camera *and* a microphone; now each row adds its own node.
- Recording while in the edit, in German, in a window 1058 points wide: the toolbar's row –
  the three modes, the record buttons, "Schnitt rendern …", "Smart-Schnitt …" – is wider than
  the 640 points it was given and ran under the button at the window's right edge. The row now
  begins further left when it would not fit, and only then; everywhere else the three modes
  stay where they were (the tour clicks them at the same places in every mode).

### The review before the repository went public (3 December)

Before the repository was made public, every tracked file was read through once more: eight
readers, each with a share of the files, after a first pass over what 0.4.0 had changed. What
they found and what was plain enough to fix at once is fixed. Each fix that a test or a scripted
run can reach was first seen to fail on the build from before the fixes, kept aside for that.

- 14 new tests, each failing on the code as it was: the search for a new project's name that
  never ended for names of 119 characters and more; a project file whose folder name leads out
  of the recordings folder; "Cut Now" with a file in the other format, with a late file whose
  name sorts first, and with an output that went on in a new file; Normalize Audio and clips at
  −∞ dB; clips dragged onto each other; a cut-out range and what it leaves linked; Smart Cut and
  a second picture; the depth of a graph of 83 nodes; the checksum of a file.
- `tools/review-test.sh` does the rest in the real app, 65 checks, all pass. On the build from
  before, the same scenarios fail as they should:
  - two cables set during a pause left a third, empty file, an output that joined in a
    pause the take was stopped in a second one; now neither is there;
  - a file output whose folder is a file system of 64 kB, next to one that records elsewhere:
    the build from before said nothing until Stop, named "the file was not finished in time"
    instead of "No space left", and the app stood at 1,327 MB when the take was stopped after ten seconds; now the notice comes
    while the take runs, the full file ends where the disk did (5.2 s), the other file is whole
    (10.3 s), and the app stays at about 160 MB;
  - the only picture of an output deleted mid-take: the output goes on in a sound file, and the
    two files together are as long as the take; its resolution changed mid-take: a second film
    at 1280 points after the first at 1920, no picture left out in either; with separate tracks,
    a second tone wired in mid-take: a second film with two sound tracks after the first with
    one;
  - an output that joined a take before a recordings folder was chosen: told once, writes
    nothing, and has its file in the folder as soon as that is chosen through the menu (before:
    no file for the rest of the take);
  - Backspace typed behind the question for a new project's name took a node off the canvas (3
    nodes before, 2 after); now the canvas keeps them;
  - the edit went on playing after "New Project" (at 1.68 s a second later); now it stands at 0;
  - "Open …" answered during a take replaced the recording project; now it is refused with a
    notice. Over work that is in no project file it asks first: Cancel leaves the project,
    "Don't Save" opens the other one, "Save As …" saves into the file chosen and only then opens
    it, "Save" writes a changed project into its own file first – and an unchanged one is
    replaced without a question;
  - a node's name typed and ended with a click on the canvas was thrown away; now it is taken,
    and Escape leaves the name as it was;
  - a stream key typed for Twitch is Twitch's and not a typed-in server's; typed again with
    that server named it is that server's and not YouTube's. The key itself appears nowhere in
    what the app prints.
- `examples/stream_key`, 14 checks: two servers on this computer stand in. The key is sent to
  the one it was entered for; with the project pointed at the other, Record says why the stream
  does not start, nobody connects there and the key never arrives. A key stored before servers
  were kept with keys is used for a service's own server and not for a typed-in one.
- The model for the captions: started with a file of the model's length that was not the model
  (190,085,487 zero bytes), "Create Captions" threw it away, fetched the model from the commit
  it is pinned to and ended with the file whose SHA-256 the repository states; no partial file
  was left.
- A guest: `examples/guest` passes with only VP8 and Opus decoded (31.9 pictures a second from
  the guest, 240 of 240 recorded, sound both ways).
- Media files with made-up box sizes: six of them through `examples/probe`, none ends it. Two
  that play (and used to end in a panic and in an endless loop) are read like the good one.
- Every other test tool ran once more on this code, all pass: joining a take, normalizing and
  new projects 63, file dialogs 51 (two more: Open now asks about the demo project's work), the
  walk through the interface 91, the live panel 55, Smart Cut by microphone 24, screen capture
  18, Check Sync 13.
- The Flatpak, built from this code and installed into an installation of its own:
  `tools/flatpak-test.sh`, 74 checks, all pass. New among them: a stand-in for the panel (`tools/tray-watcher.py`) is told about the icon by the app's own connection, which has no name of its own, and gets the icon's id when it asks for it; the installed bundle may own no name on the session bus. "Open …" there asks about the open project's work first, too.

### Check Sync

- `--selftest-sync`: the whole measuring path on test picture and test tone – pictures read back
  from the graphics card, sound from the timeline, flashes and beeps found and compared –
  **+0.0 ms on all six flashes**, 223 pictures looked at.
- `--selftest-sync-click`, the clicks alone, without a sound in the room: played into a virtual
  output (`pactl load-module module-null-sink`), heard on its monitor as the microphone. All six
  clicks found in every run, each within a run at the same distance to the tenth of a
  millisecond – and that distance between **+5 and +16 ms** from run to run. Two captures of the
  same output, started 0.7 s apart, differ by up to 6 ms. That is the sound server lining a
  stream up when it starts, on the playing and on the capturing side; smaller capture buffers
  (5, 2, 1 ms) did not change it. It is what a microphone's timing is good for here.
- The whole check in the app (`tools/capture-sandbox.sh tools/sync-test.sh`, 13 checks): on the
  throwaway desktop a dark surface covers the screen and flashes; a capture of that screen stands
  in for the camera, the virtual output's monitor for the microphone. In eight runs the desktop
  reported 26 or 27 of the 27 pictures handed to it, each flash on screen within a frame of when
  it was due (−13 to +5 ms at 60 Hz); all six flashes and clicks were found every time; sound
  behind picture between −2 and +21 ms with nothing delaying either (the stand-in camera takes
  30 snapshots a second, so a flash is placed to about ±15 ms; spread 13–26 ms).
- The same with the microphone set 120 ms late: found at +116 to +142 ms behind the picture
  ("The sound comes 125 ms after the picture"), a click on Apply sets the delay that puts it
  right (between −20 and +5 ms), and it is kept in `sync-offsets.json` for that microphone.
- **Not settled:** in 1 of those 16 checks the app's window stopped drawing once the dark surface
  had gone, and stayed that way until the test's time limit; the measurement itself was complete
  and printed. The stack of such a stall has the main thread inside the graphics driver (Mesa's
  Vulkan `acquire`), waiting for the desktop to take the last picture. Covering the app 22 times
  with another program's full-screen window did not stall it. What stalls everything in the
  test desktop, every time, is its own window not being shown on the real desktop: in one
  session where that window was gone, no program inside drew a single picture. The real desktop
  was in use while these tests ran, so the test window being covered or closed at that moment
  is the likely cause – but what it was showing during the stalls was not recorded.
  Whether it is the nested test desktop or can happen on a real one is not known.
- A microphone with a remembered delay, added from the library by a double-click, starts with it
  (−85 ms); one without starts at 0.
- On the throwaway desktop's own screen (since 27 November it has one that nobody sees, see
  "What testing changed"): all 14 checks pass in three runs; in the two whose figures were
  noted, sound behind picture −8 and −10 ms, the microphone set 120 ms late found at +117 ms
  both times, with less spread than before (4 to 14 ms).
- Run again on 27 November, when the app's window had come down from 60 to 30 pictures a
  second: all 14 checks pass in four runs, but the figures sit lower – sound behind picture −17,
  −8, +1 and −3 ms; the microphone set 120 ms late found at +99 to +123 ms. That is the rig, not
  the measurement: its stand-in camera is a capture of the screen, which delivers a picture
  when the screen changes, and the window's redraws are most of what changes it. With the new
  engine and the window put back to 60 for three runs, the figures were where they had been
  (+18, −2, +1 ms; +124 to +140 ms), as were three runs of 0.2.0 in the same hour (+17, −2,
  +6 ms; +126 to +143 ms). The window stopped drawing after the check (see "Not settled" above)
  in one of three runs with 0.2.0 and one of three with the window at 60, and in none of the
  four at 30 – too few to say it is gone.
- The analysis has its tests from the Mac: a flash found within 4 ms from 30 pictures a second,
  a click to the millisecond – also a quiet one in room noise, by its pitch –, the part of the
  picture that answers, the median of the flashes, which of the two was missing, the suggested
  delay.

### Outputs

- **Livestream** to a local RTMP server: connect, publish, keyframe every 2 s, ping answered,
  timestamps rising. Picture − sound in what the server received: **−0.5 ms**. Server gone and
  back: "live" again after 3 s, in sync. RTMPS to a real ingest server with an invalid key: TLS
  and the RTMP handshake succeed, the server hangs up at `publish` as it should.
- **An output that shows other outputs** (the stream of what the file records, a second file,
  the camera output; a file showing two others): every picture of the outputs before arrives
  exactly once. Counted without recording (`chain`): same rate at 30 and 60 fps, twice and half
  the rate, three outputs in a row, a picture effect in between, two and three outputs into one,
  a 30 and a 60 fps output into one, an output and its follower into a third. With six runs of
  each on a busy machine: 0 shown twice, 0 left out in about 9700 pictures; twenty more runs of
  the 60 fps cases: 0 in 9000. One earlier pass of eight runs had a single picture left out in
  each of two 60 fps cases, which did not come back; since then the count tells an output that
  was waiting from one that was still busy with its last picture. A file with a stream of its
  picture, eight times: the server received picture − sound within **±1 ms** (ffmpeg), 240 of
  240 pictures once in each of the five runs counted.
- **Virtual camera** as a PipeWire node: listed as "Multicorder Camera", another program reads
  1920×1080 at 30 fps with the right picture; with "only while recording" and no recording, the
  standby picture. Not offered among Multicorder's own cameras. Read again on 27 November, now
  that its pictures come back from the graphics card on the camera's own thread: 270 pictures in
  8.9 s directly, 384 in 12.9 s while they were being held back for the microphone, the colour
  bars in place.
- **Virtual microphone** (`vmic`, test picture and test tone into a virtual camera output):
  - Listed as "Multicorder Microphone" (`multicorder-microphone`) by PipeWire and through the
    PulseAudio protocol, next to the camera. The system's default microphone stayed what it
    was. Not offered among Multicorder's own microphones. Gone when the program ends.
  - Four recorders, one after the other and two at once – `pw-record` and `parec` – each got
    the steady test tone for 5 to 6 s at the level it was mixed (−18 dB) without a single gap;
    the only silence is 10 to 63 ms at the very start, while the node wakes up.
  - The app notices a recorder within half a second ("Listening", pictures held back 170 ms)
    and its leaving as quickly (0 ms), every time.
  - Picture against sound as a program gets them that takes both devices: a GStreamer pipeline
    recorded "Multicorder Camera" (pictures stamped as they arrive) and "Multicorder
    Microphone" into one file, and the flashes were measured against the beeps. Four runs:
    **+4, −2, +1 and +2 ms** (median of 11 to 13 flashes each). The first flash of each run,
    shown before the app had noticed the listener, came 145 to 157 ms before its beep – that
    is what the camera would do without holding its pictures back.
  - Switched off in the camera's inspector, there is no such microphone. With "only while
    recording" and no recording it is there and silent: 5 s recorded from it, all zero.
- **Compositing** (test picture and tone into a compositing node, outputs behind it):
  - Two files at once (`formats`, 1080p and 720p): each **+0 to +2 ms** picture against sound,
    equal lengths, every flash in both, nothing dropped. A compositing with nothing behind it
    does not record; Record says what it needs.
  - A stream and a file at once (`stream … --compositing`): the server received picture − sound
    **−0.1 ms** (ffmpeg; min −1.1, max +0.9), the file −0.4 ms; 240 of 240 pictures once.
  - The virtual camera (`vcam … compositing`): another program reads the colour bars.
  - Every picture once (`chain`): a compositing into one output, into two, at 60 fps into a 30
    and a 60 fps output, and into an output that feeds a third – 0 shown twice, 0 left out in
    about 6500 pictures over nine runs of each.
- **Guests by link** (`guest`): a headless Chromium with a blinking camera and a beeping
  microphone joins through a local meeting point. It receives our picture (1280×720); its
  picture arrives at 32 fps. Colours the guest sees: within 4 of 255.
  - *What the guest hears*, from the browser's own statistics of the connection: the host's
    tone plugged in directly at **−23 dBFS**; the mix of a recording the guest is alone in at
    **−90 dBFS** with packets arriving all the while – nothing of their own voice comes back;
    that mix with the host's tone in it at −23 dBFS again.
  - *Brought into the picture* (`--compositing --720p`): "Conversation with …" shows the host's
    picture and the guest side by side and is recorded next to the file of the guest alone:
    240 and 239 of 240 pictures in the files; the recording behind the compositing showed no
    picture twice and left one of 1270 out, still busy with the one before. The guest's picture
    lies about 25 ms later against their sound than in the file of the guest alone – under one
    picture; a picture composed of several sources is stamped with the time of the freshest
    one.
  - *The guest's own lip sync is not measured by this.* The test browser plays a camera file
    and a microphone file that it starts independently of each other: picture − sound in the
    recorded guest was −7 ms on one day and +38 to +51 ms in seven runs on another.

### File dialogs

On the morning of 27 November the first recording with the new build ended the program: Record
asked for the recordings folder, and the dialog call brought the app down (see "What testing
changed"). Every file dialog of the app had done that since the Linux version began; none had
ever been opened by a test. They are opened now, on the throwaway desktop, whose portal hands
file dialogs to a script that answers them (`tools/dialog-test.sh`, 49 checks, all pass, run
five times in the course of the day). The buttons are pressed where a pointer would press them:

- **Record with no folder chosen** (the Record button itself): the desktop is asked for a
  folder, starting in the videos folder; while the dialog is open the window goes on drawing,
  says "Choose in your desktop's dialog …" and gives a picture of itself; the answer, two
  seconds later, starts the recording, the take is in the chosen folder, and the folder is
  remembered. A second recording asks nobody.
- The dialog dismissed: no recording, no folder, the app runs on. The dialog closed by its
  window instead of its Cancel button: the same. "Cancel" in the app's own waiting window while
  the dialog is still open: the app stops waiting.
- File › Choose Recordings Folder … and File › Show Recordings in File Manager (which asks first
  when there is no folder, then shows it).
- A file output's own folder from its inspector: it records there, without a recordings folder
  and without asking for one. A logo's picture from the logo's inspector.
- File › Save As … (the name typed without its ending gets one, the project takes the name) and
  File › Open … (the project and its nodes are the ones of the file).
- Import … in the edit: several files can be chosen, the file is in the edit's media.
- Export: "Choose …" sets where this export goes and Export writes there; an export with no
  folder at all asks for the recordings folder and goes on into it.
- **A desktop without a file dialog** (the answering script stopped, as on a bare compositor
  with no portal backend for files): the app is told so, says so, and records into
  `Videos/Multicorder` all the same. (The first run of the suite's setup did this by accident:
  the stand-in dialog was not registered yet.)

And with the desktop's real dialog instead of the stand-in – the GTK file chooser this machine
uses (`tools/dialog-gtk-test.sh`, 11 checks, pass three times in a row): Record, the dialog
opens next to the app, the app is still there behind it, the folder is typed into the dialog's
location bar, "Select" is pressed from the keyboard, the dialog closes, the app has the folder
and records into it; then the dialog closed the way a window is closed – nothing chosen,
nothing recorded, no folder taken in its place. (On a busy machine the keys of this test can
come too early for the dialog; it then fails on its own account, the app just goes on waiting.)

The project that was open when the program went down – the C270 through a filter and the RØDE
into one file, a test picture into a second – recorded the same way (Record, the dialog
answered, 20 s): 609 of 609 pictures in each of the two 1080p files, none dropped, the outputs
33.3 ms apart with none late, the first file with the microphone's sound, no crash log.

**The installed Flatpak on the real desktop**, started as the launcher starts it, Record
triggered as the global shortcut does: the GTK dialog "Choose the folder for your recordings"
came up and the app stayed; with the dialog's window closed again, no folder was set, nothing
recorded, no crash log. (The first try of this, with the build before, is how the "closed by
its window" fault was found – see "What testing changed". The app recorded the user's project
for 38 s then: 1143 pictures in each of the two files, 30.0 a second.)

### A walk through the whole interface

`tools/tour-test.sh` goes over the interface with the pointer to find whatever else might end
the program – judged only by this: the app does every step, ends by itself, and no thread
leaves last words in the crash log. 22 runs of the app, 91 checks, all pass (2 December; since
then some clicks are judged by what they do, too: the three modes, Record, Pause and Stop, the
question for a new project's name with its two buttons, "Normalize Audio …" and "Render Edit …"):
every kind of node added, each with its inspector drawn; every entry of the View, Help,
Window, Recording, File and Edit menus, the five templates with the real camera and
microphones among them; the toolbar's buttons, Record, Pause and Stop, the three modes, the
live panel's arrangements, zoom, mute and solo; a take thrown away and one restarted; the
banner after a take with "Cut Now"; the edit's tools, tabs and transport; Smart Cut with a
rough cut made, once more with "Only Whoever Speaks" chosen from the sheet's menu; the export
sheet; Recording › Take Snapshot, the camera and mirror buttons of the live panel and of the
picture across the whole window, the Smart Cut menu of the live panel and the microphone menu
of a camera. The keyboard as well, keys handed to the window as if
pressed: the shortcuts of the recording view, the question "Throw this take away?" answered
with each of its three buttons, and every key of the edit (play, step, jump, mark, trim,
blade, zoom, select all, split, duplicate, copy, paste, cut, undo, redo, transition, link,
delete). And a file dropped onto the edit, which lands in its media. Pictures of the states
were looked at: the clicks land on what they are meant for. Left out: monitoring on headphones and the start of Check Sync (both
would be heard and seen in the room), and inviting a guest (the network).

### Recordings folder

There is no pre-set folder any more; the app was driven through the cases by its script, with a
configuration folder of its own:

- Nothing chosen: Record does not start and says "Choose a folder for your recordings to start
  recording."; the file output's inspector and the export area say "Not chosen yet"; an export
  does not start either. (A script cannot answer the dialog, so the app does not open it for
  one; it would at this point.)
- A folder chosen (`folder PATH`, which does what the dialog does on OK): the recording lands in
  `<folder>/<project>/`, the export next to it, and `~/.config/multicorder/settings.json` holds
  the folder.
- After a restart the app records into it without asking.
- The folder moved away: Record asks again (refuses, in the script).
- With `MULTICORDER_RECORDINGS` set, nobody is asked and everything goes there – the trial runs
  and both suites on the throwaway desktop use that.

### Editing and export

- Takes in H.264 MP4, HEVC MOV, multi-track PCM MOV, M4A and WAV are read; a timeline with a
  split, a transition and a title renders at 73–82 pictures per second, a jump takes 0.13 s.
- Export as H.264, HEVC, AAC and WAV. Loudness measured by ffmpeg's EBU R128 meter: asked −16.0,
  got **−16.0 LUFS**; asked −14.0, got **−14.0 LUFS**. Exported MP4s are ordinary (not
  fragmented) files with the index in front.
- Picture against sound in an export: +4 to +21 ms. An export has a constant frame rate, so
  each picture lands on the next step of that grid – up to one frame after the moment it had in
  the take, which itself is within 1 ms.
- Captions: the model downloads (190 MB); 11 s of speech become the right words in 6.3 s, two
  balanced lines per caption, as SRT.

### The app

Driven by its script mode (`--script`), with a picture of the window at every stage:

- Record → pause → resume → stop → "Cut Now" → export → the export area with its file list.
- Discard a take, restart a take: the files are in the trash with their restore information.
- The templates "Screen with Camera" and "Podcast" with the real devices; the working copy is
  saved and comes back at the next start.
- German and English; the inspector for every Linux-specific node; the shortcuts window; the mini
  control as its own window.
- Tray: the item registers; "Record" and "Stop" from its menu start and stop a recording, the
  tooltip counts the time.
- While recording a sleep and idle lock is held with the login manager, and released at stop.
- Idle time is tracked (also while that lock is held).
- Keyring: a secret is stored, read back by a separate process and by `secret-tool`, replaced
  and deleted.
- Global shortcuts: with the desktop entry installed, the compositor lists them, and
  triggering `record-stop` through it starts and stops a recording. (Since 30 November this is
  run by `tools/live-panel-test.sh` on the throwaway desktop, with all eight – see "Snapshots".)
- Under X11 (XWayland) the app starts and records. With OpenGL forced, it switches to XWayland
  and works there. (Again on 27 November, with pictures now read back on the files' threads:
  the selftest with OpenGL writes 180 of 180 pictures at +1 ms; the app under X11 draws its 30
  frames a second, records, cuts and exports; with OpenGL it records 125 pictures in 4.2 s.)
- With only the plugins this system had before (no encoders, no muxers), the app starts, says
  what to install, and `--selftest` lists it per feature.
- Compositing, with the script clicking where a pointer would (`click`, `rightclick`): a
  compositing node between sources and a recording, with its inspector, its tab in the live
  panel and its mixer; "Add Recording" in its footer and "Send To → File Output" in its
  right-click menu each connect a new recording next to it, and the view moves to show it; two
  files recorded at once, one of them through the compositing; portrait chosen in the inspector
  turns its picture. A guest's tab shows what the guest sees and hears; "Bring Guest into the
  Picture" from the node's menu makes "Conversation with Guest" side by side with the guest's
  inputs, the tab then offers to show it, and asking again says the guest is in it already. In
  German and English.
- The power button: a click on it in the header of the test picture's node switches it off –
  grey symbol, "Off" in place of the picture, "Switched off" with "Turn On" in the inspector,
  "Test Pattern · Off" on its empty place in the live panel; "Turn On" in the node's right-click
  menu brings it back. Record with it off: the notice names it. In German and English.
- The virtual camera's inspector, with a recorder listening from outside meanwhile: "Ready –
  choose “Multicorder Microphone” …", then "A program is listening … the camera's picture waits
  for its sound" and a microphone sign in the node's footer, then – "Offer Sound as Microphone"
  unticked – neither, and the microphone gone from the system's list.
- The recordings folder: the notice when Record has no folder, "Not chosen yet" in the file
  output's inspector and in the export area with its button, "Choose Recordings Folder …" in
  the File menu (opened by a click), the list of the project's files once a folder is chosen.
- "Check Sync …": opened from the script with the C270 and its microphone from the template, it
  picks the camera and the microphone that go into the same recording, names the output the
  clicks will come from, and says why it cannot start (no camera yet, the camera switched off).
  Its buttons in the inspector of camera and microphone. In German and English. (The check
  itself: see "Check Sync" above.)

### Screen capture

Through the real path – xdg-desktop-portal, Hyprland's portal backend, PipeWire – on a throwaway
desktop: `tools/capture-sandbox.sh` starts a nested compositor with a private session bus and
portal, whose share picker is answered by a script instead of a person.
`tools/capture-test.sh` runs these on it (19 checks, all pass):

- A screen is picked and runs; the desktop asked once.
- After a restart of the app the same screen runs without asking again (restore token).
- Switched off on its node, the screen is no longer captured; switched on, the same screen runs
  again without the desktop asking.
- "Choose Another …" asks again and replaces the picture.
- A declined picker ends as "nothing was chosen" and is not shown a second time.
- A window is picked and runs, and follows two changes of its size (523×692 → 700×400 →
  900×500) without being asked again.
- When the desktop ends the capture (its stream disappears), the source says "ended" and does
  not ask by itself.

Also on that desktop:

- From the app, the template "Screen with Camera" with the picked screen, the real camera and
  microphone, recorded for 6 s: the file shows the screen with the camera in the corner.
- A screen on which nothing moves stays "running" at 0 pictures per second (the desktop sends
  pictures only when something changed).
- A captured window that is closed: its last picture stays and the source keeps saying
  "running" – Hyprland's portal does not report the end. Choosing another window works.
- While a screen is shared, the library lists the real camera only (the desktop's stream is a
  video source in PipeWire too).

With a PipeWire video stream standing in for the picked screen (`MULTICORDER_TEST_SCREEN`):
1080p and 1440p, held to the wanted 30 pictures per second from a 60 fps stream; pixel orders
BGRx, RGBx and BGRA arrive with their colours in place and opaque.

### Installing

A coding agent that had seen nothing of this work was given a clean copy of the repository and
the sentence "install Multicorder", and followed the skill in `.claude/skills/install-multicorder`:
system check, build (about 11 minutes on four cores with the crates already downloaded,
`target/` 1.7 GB), selftest (H.264 on the graphics card, 0 dropped, +0 / +1 / +1 ms), install
into a folder of its own, uninstall. Its first build failed on a `cmake` that was on `PATH` but
did not run – a version manager's stand-in – which the system check had called present. What it
found is fixed: the check starts every tool, the install script on Arch names only the packages
that are missing, removal leaves nothing behind, the launcher entry carries the full path, and
the selftest's report follows the desktop's language instead of always being German.

### Other distributions

In a container of each, on the same machine – its kernel and its Intel graphics, but the
distribution's own userland: Mesa, VA-API driver, GStreamer, compiler. The steps are the
README's: `tools/install-deps.sh --run`, `cargo build --release`, `multicorder --selftest`,
`tools/install.sh`, uninstall. All steps ran through on all six. That was on 24 November, with
version 0.1.0; it has not been repeated for the versions since.

| | GStreamer, Rust | Build | Encoders the selftest used | Picture − sound |
|---|---|---|---|---|
| Debian 13 | 1.26, rustup 1.100 | 11 min | graphics card (low-power VA-API), FFmpeg AAC | +1 ms, 0 dropped |
| Ubuntu 26.04 | 1.28, rustup 1.100 | 11 min | graphics card (low-power VA-API), FFmpeg AAC | +1 ms, 0 dropped |
| Fedora 45 | 1.28, its own 1.100 | 13.5 min | OpenH264 on the CPU, fdk-aac | +1 ms, 0 dropped |
| openSUSE Tumbleweed | 1.28, its own 1.99 | 16 min | graphics card (VA-API), fdk-aac | +1 ms, 0 dropped |
| Ubuntu 24.04 | 1.24, rustup 1.100 | 12 min | graphics card (low-power VA-API), FFmpeg AAC | +1 ms, 0 dropped (−6 ms throughout before the timestamp guard below) |
| Debian 12 | 1.22, rustup 1.100 | 11 min | graphics card (low-power VA-API), FFmpeg AAC | see below |

Debian 12 showed two things. Its graphics-card encoder renumbers the timestamps of the pictures
it is given (see "What testing changed"); with the guard against that, picture and sound stay
together. And its Vulkan driver (Mesa 22.3) is slow at handing pictures back: 141 to 150 of 180
pictures in six seconds at 1080p. With OpenGL (`WGPU_BACKEND=gl`) all 180 arrive, at +1 ms.

### Flatpak

**The bundle of release 0.4.1** (4 December, built from the commit the release is tagged at),
installed into a new, empty Flatpak installation and run there by `tools/flatpak-test.sh` – 74
checks, all pass, four minutes. The bundle names its version, the selftest is at 180 of 180
pictures and +0…+1 ms, and everything the rig did on 0.4.0 (below) holds. The six checks it got
with the review are among them: a stand-in for the panel is told about the icon by the app's
own connection and gets the icon's id when it asks, and the bundle owns no name on the session
bus; "Open …" over the demo project's work asks first.

**The bundle of release 0.4.0** (2 December, built from the commit the release is tagged at),
installed into a new, empty Flatpak installation and run there by `tools/flatpak-test.sh`,
which has a part for what is new in this version – 68 checks, all pass, four minutes. (A
bundle built from the same code before the version was set had passed the same 68 an hour
earlier.) Everything the rig did on 0.3.0 (below) holds: the bundle names its version, the
selftest is at 180 of 180 pictures and +0…+1 ms, the first recording goes into a folder that is
asked for, snapshots, the dialogs, a screen, the virtual camera and microphone. New, inside
the sandbox, where the recordings folder is the document portal's:

- a file output added 3.6 s into a take and wired to tone and picture writes its files into
  the project's folder outside the sandbox – an M4A for the moment it had sound only, then a
  1080p film of 3.2 s –, and "Cut Now" puts the film at 3.62 s;
- the take is read back through the portal to be measured: −25.0 LUFS, its clip set to +9.0 dB;
- "New Project …" with a name that has recordings: "Measuring 2", its folder made through the
  portal next to the first one, and its first take is in it.

**The bundle of release 0.3.0** (30 November, built from the commit the release is tagged at),
tried as somebody gets it who downloads the file:

- Installed into a new, empty Flatpak installation (`FLATPAK_USER_DIR` pointing at an empty
  folder, `flatpak install --user multicorder.flatpak`): the bundle adds Flathub by itself and
  fetches the runtime, the graphics drivers, the VA-API driver for Intel and the codecs – 1.4 GB
  on the disk, a minute or two on this line. Nothing else had to be installed or set up.
- `tools/capture-sandbox.sh tools/flatpak-test.sh` runs that installation on the throwaway
  desktop, inside the Flatpak's own sandbox and with a home folder of its own (56 checks, all
  pass, two minutes):
  - the selftest: the graphics card's encoder through the runtime's VA-API driver, 180 of 180
    pictures, none dropped, picture and sound at +0 and +1 ms;
  - a first recording of two files at once, Record pressed with no folder chosen: the desktop's
    dialog is asked, the folder it answers with lies outside the sandbox and reaches the app
    through the document portal; two 1080p films of 6.4 s with no picture dropped are where the
    folder really is, the app shows the folder as `~/Shows and Takes` and not as the portal's
    path, and after a restart it records there again without asking;
  - a snapshot while recording, and one by the global shortcut pressed through the compositor
    (the desktop lists all eight shortcuts of the sandboxed app): PNGs in 1080p next to the
    films;
  - Save As, Open, Import, and a dialog dismissed – the calls that ended the program up to
    0.2.0. A name typed without its ending brings the dialog once more, with the ending in the
    name it suggests (see "What testing changed");
  - a screen through the share dialog: picked, and delivering pictures (182 in six seconds);
  - the virtual camera and the virtual microphone, seen from outside the sandbox as a camera
    and a microphone of the desktop, and gone with the app.

  The dialogs are answered by the stand-in for the desktop's file chooser; the portal and the
  document portal between it and the app are the real ones.

On 27 November, with the bundle built from that day's code and installed: the selftest inside
the sandbox (180 of 180 pictures, +1 ms); three 1080p files at once from the app with its
window open, 10 s (304 of 304 pictures in each, every flash at +1 ms, the interface at 29.6
frames a second); the virtual microphone – listed on the host, a recorder outside the sandbox
gets its beeps, and the app notices the listener and holds the camera's pictures back (it
could not ask the sound server at first, see "What testing changed"); the folder dialog and a
folder from the document portal as described under "File dialogs" and "Not checked". A folder
that comes through the document portal is shown in the app where it really is.

`tools/build-flatpak.sh` builds a bundle of 22 MB on the freedesktop 26.08 runtime (a quarter of
an hour). Installed for the user and run inside the sandbox on the development machine: the
selftest (graphics-card encoder through the runtime's VA-API extension, 180 of 180 pictures,
+1 ms), and the app itself – record, pause, stop, cut, export of test signals (take 0.0 ms,
0 dropped).
The bundle of release 0.2.0, inside the sandbox: the selftest again (+1 ms, 180 of 180), Check
Sync on test signals (`--selftest-sync`, 0.0 ms on all six flashes), and the window by script –
the test picture switched off and on with its power button's step, the Check Sync dialog opened.
The window draws as outside the sandbox, the library lists the camera and the microphones, a
microphone delivers, the virtual camera comes up as a PipeWire node, and with the right to own a
name on the session bus the panel icon registers.

### Load

Screen (1080p, 30 fps) with camera and microphone, previewed and recorded as 1080p30 H.264: about
**1.35 cores** of the four (a third of this CPU), 160 MB of memory, no dropped frames. Without a
screen: camera, four microphones and test signals in 0.11 cores.

Where this computer (four cores, Intel UHD 630) stops keeping up:

- A guest – whose browser ran on the same machine in the trial – with two recordings at 1080p,
  one of them behind a compositing: 150 and 134 of 240 pictures arrived in the files. At 720p
  all of them did. The trial says so itself instead of passing.
- Three files at once (`formats`, two of them 1080p) while a browser was drawing on the same
  graphics card: flashes up to 38 ms off or missing in all three files, the directly fed ones
  included – with the builds up to 0.2.0. Since then pictures are read back on the files' own
  threads (see "Several files at once"), and with Multicorder's own window drawing next to it
  the case holds at +1 to +3 ms. It was not run again with a browser.

## Not checked

- **The desktop's own share picker with a person in front of it.** It is the desktop's question
  to whoever sits at the machine, and was left unanswered; on the real desktop it was only seen
  to open. The sandbox's stand-in answers in the same format, so what remains unchecked is the
  click itself. `cargo run --release -p mc-engine --example sources -- --screen --window` shows
  it in a few seconds.
- Screen capture through other desktops' portals (GNOME, KDE Plasma, wlroots): their pickers,
  their way of ending a capture, their cursor modes.
- **Check Sync with a real camera and a real microphone in a room.** It takes over the screen and
  clicks on the speakers, and somebody has to sit in front of it: `multicorder`, a camera and a
  microphone on the canvas, Recording → Check Sync …. What was run is everything around that
  (see "Check Sync"): the stand-ins have no delay of their own to find, and no light and no air
  in between. Whether a face lit by the screen is enough for this webcam, and how loud the
  clicks have to be, is not known.
- Check Sync's dark surfaces on a real desktop, and on more than one screen: they were only
  seen on the nested test desktop, which has one.
- Check Sync on other desktops (their presentation feedback), on a laptop (where the clicks go
  to the sound card's own speakers – this machine has none), and under X11, where the main
  window flashes where it is and the time on screen is assumed.
- **Virtual camera through v4l2loopback** (for Zoom, Teams, Chrome): the kernel module is not
  installed here and loading it needs administrator rights. So the pictures held back for the
  microphone were only seen on the PipeWire camera.
- **The virtual microphone in a real meeting** – Zoom, Teams, a call in a browser, with a person
  speaking: whether lips and voice fit on the far side, and what the meeting app's noise
  suppression and echo cancellation make of a mix. What was measured is what a recording program
  on this machine gets from the two devices. Nor was it tried on a system without the
  PulseAudio protocol (the app then cannot tell whether somebody listens, and holds the
  pictures back whenever the microphone is offered), or with two Multicorders running.
- **A folder chosen by hand in the Flatpak's dialog.** What was run: the dialog opening from
  the installed Flatpak on the real desktop (see "File dialogs"), and – in
  `tools/flatpak-test.sh` – the whole way from Record through the portal's file chooser and the
  document portal to two films in a folder outside the sandbox, with a stand-in giving the
  dialog's answer. A hand choosing the folder in the GTK dialog of a Flatpak, on the real
  desktop, was not.
- Dragging a file from a file manager onto the window: what the app does with dropped files is
  tried (the walk hands it one), the desktop's drag itself is not. (File dialogs used to be
  listed here as "need a hand", and with them a crash stayed unseen; see "File dialogs".) The file dialogs of
  other desktops – KDE's, GNOME's own – and a dialog parented to the app's window: here it is a
  window of its own, which a tiling desktop places next to the app.
- A guest sharing their screen; a full stream to Twitch or YouTube with a real key.
- A person as guest, on another computer and network: what was tried is a browser on this
  machine. Smart Cut following who speaks in a compositing (it runs the same code as for an
  output; no speech was fed to it).
- A livestream or the virtual camera chosen from "Send To" in the app: the menu was opened and
  "File Output" chosen; the other two were tried through the engine only.
- Smart Cut's guess at the window in use, with real windows (its logic has unit tests).
- **Smart Cut by microphone with people in a room**: real voices, real microphones a metre
  apart, a room that echoes. What was run are steady tones through stand-in microphones, 12 dB
  apart; whether 6 dB and half a second of smoothing suit two people at one table is the Mac's
  judgement, taken over as it is. Nor with more than two people, or a guest among them.
- **The camera button of the floating program window and of full screen**, pressed: a script's
  clicks only reach the main window. It is the same button as the live panel's, and what it
  draws there – the notice at the top of the picture – was looked at in a picture of the
  desktop. The flash itself lasts a third of a second and was not caught in a picture.
- "Show in File Manager" in the snapshot's notice, clicked (it asks the desktop's file manager,
  as the banner after a take does).
- The eye in the edit's scene inspector, clicked there: it is the same control as in the live
  panel, where it was.
- **An output joining a take with a real camera and microphone, by hand.** What was run uses
  the test picture and tone (they are what makes a millisecond visible), and a script that
  adds and wires the output. Dragging the cable while the red dot is on was not done by a hand.
- An output joining while three 1080p files are already being written – the load this computer
  just carries (see "Several files at once"). Joining with HEVC, and into MOV.
- Joining on a graphics card whose encoder takes long to start (the Windows port met 0.3 s on
  Quick Sync and lets twelve pictures wait instead of four): here an encoder is ready in 10 ms.
  `join_take` fails on any picture a running file loses, so it shows on such a machine.
- A stream added while a take runs: it does not go live by itself, as on the Mac – not tried.
- **Normalize Audio on speech and music.** The beeps of the test tone were measured; ffmpeg
  agrees with the app on them to a tenth of a decibel. Several takes of different loudness
  brought "all together", and a clip that needs more than +24 dB, are covered by the model's
  tests only.
- The question for a new project's name with a real keyboard – typed by a script here, the
  text handed to the field as the keyboard would – and with an input method (accents, CJK).
- Devices being unplugged and plugged back in.
- Everything else on other desktops (GNOME, KDE Plasma, Sway) and other graphics cards (AMD,
  NVIDIA).
- The Arch package build (`packaging/arch/PKGBUILD` builds from the repository's remote).
- **On the other distributions, everything that needs a desktop session.** The containers had
  none: no PipeWire, no portal, no window. Cameras, microphones, the share dialog, the interface
  itself were only ever seen on Arch. Nor was any of it tried on those distributions' own
  kernels, or with AMD or NVIDIA graphics.
- **In the Flatpak:** a window through the share dialog (a screen was), a camera's picture,
  guests, a livestream, stream keys in the keyring, the global shortcuts other than Snapshot, a
  compositing, Smart Cut by microphone, and Check Sync itself with its dark screens and clicks.
  All of these were run outside the sandbox, from the build folder. The kernel module for the
  virtual camera cannot be set up from inside a sandbox at all.
- **The bundle on another machine.** The new, empty Flatpak installation it was installed into
  was on the development machine: same kernel, same graphics card, same desktop. What the
  runtime brings for AMD or NVIDIA graphics, and other desktops' portals, were not tried.

- From the review of 3 December, fixed by reading and not provoked: what the export does when
  its disk is slow or full, when its encoder fails or its thread ends, and when the app quits
  while it renders; a project that cannot be saved because its disk is full; Hang Up with a
  guest connected; "Remove Rumble" with noise removal off, by ear; a picture larger than the
  graphics card's textures; a stream to a real server; a keyring that is locked; the selftest
  ending with a failing status.
- Once in about two hundred runs that day the app ended with a crash inside the Intel video
  driver (`iHD_drv_video.so`) while the process was exiting, after "Cut Now" and with all files
  written. Quitting right after "Cut Now" 44 more times, on this build and on the one from
  before, did not bring it back.

## What testing changed

Found by running, not by reading:

- **Save As did not save in the Flatpak when the name was typed without its ending** (30
  November, found in the bundle of 0.3.0 before it went out). The desktop's dialog hands a
  sandboxed app the one file that was named; the app added ".multicorder" and wrote a file next
  to it. In one run that failed ("Could not save"), in another the document portal took the
  file for a temporary one: the app said "Saved", and no file of that name was on the disk.
  Every test of Save As had passed – outside the sandbox, where the ending can simply be added.
  Now the dialog comes once more, suggesting the name with its ending; `tools/flatpak-test.sh`
  types the name without it and looks at what is on the disk, hidden files included.
- **The Flatpak had no test that a machine could run**, only what was tried by hand on the day
  of a release. Starting the installed app with a home folder of its own on the throwaway
  desktop took two things: the Flatpak installation has to stay the real one while the data
  folder moves, and the desktop's runtime directory has to be the same path inside the sandbox
  as outside – the portal hands out paths below it. On a real desktop both are
  `/run/user/<uid>`; the throwaway desktop's is elsewhere, and the first runs "chose" folders
  the app could not find.
- **An interrupted Flatpak build leaves a folder behind that stops the next one**
  (`state/rofiles/rofiles-…` in the build's cache, "fusermount3: failed to access mountpoint").
  Removing the empty folder is all it takes.
- **Giving a camera its microphone opened the camera anew** (30 November). The engine starts a
  source again when its settings change, and compares the camera's settings as a whole – which
  now include whose microphone belongs to the person in the picture. Linking a microphone in the
  middle of a conversation would have made that camera's picture stop and come back. Seen in the
  rig as a count of pictures that fell from 108 to 1; the link is left out of the comparison
  now, with a unit test and a check in `tools/voices-test.sh`. (The same comparison exists in
  the Windows port, for when it gets this feature.)
- **The same rig had been passing on frozen pictures.** Its stand-in cameras were started inside
  a subshell, the script lost track of them, and every later run of the app found two cameras of
  each name and opened the stale one, which delivers a dozen pictures and stops. Plain red stays
  plain red, so the colours still came out right. Now each run gets cameras of its own, and each
  run is checked for cameras that keep delivering. A check that cannot tell a still from a
  moving picture needs a second one that can.
- **A corner taken hold of a few points off its middle moved the picture instead of resizing
  it**, when pulled quickly: what was being dragged was decided where the pointer was when the
  drag was noticed, not where it was pressed. Older than the mirrored preview; found by its
  drag test, fixed, with a check of its own.
- The live panel's five arrangement buttons were 12 points wider than their column in a narrow
  window, and everything laid out against the right edge after them – the new rows of cameras
  and microphones – ran past it. The buttons share the column's width now.

- A dialog closed by its window – the close button, or the desktop's shortcut for closing
  windows – was taken for a desktop without dialogs: the app said so, set
  `Videos/Multicorder` as the recordings folder and started recording. Found on the real
  desktop, by the check of the installed Flatpak closing the dialog that way; the recording it
  started was stopped, its two files are in the trash, the settings as before. The portal
  says the same thing in both cases ("ended some other way"); they are told apart by time now:
  the answer of a missing dialog comes at once, a person takes longer.
- The throwaway desktop's window can lie under another window, and a desktop redraws a
  covered window once a second: every scripted run then crawled and timed out, and for a while
  it looked as if opening the Edit menu hung the app (`MULTICORDER_TIMING` showed 1.0 frames a
  second). The throwaway desktop now draws on a screen of its own that needs no window.
- **Every file dialog ended the program.** Found by the user, with the first recording on
  27 November – not by a test: file dialogs stood under "Not checked – they need a hand", and
  since that day the first recording opens one. The dialog library's waiting calls need the
  async runtime on the thread that calls them, and the interface's thread has none: "there is
  no reactor running", a panic, and the window is gone – no crash dump, nothing in the journal.
  Open, Save As, a file output's folder, a logo's picture and Import had done the same since the
  first version. Dialogs are now asked for on the runtime and their answers taken up frames
  later, with the window drawing meanwhile (waiting would also have kept it from answering the
  desktop); the portal is asked directly, which tells a dismissed dialog from a desktop that
  has none; a test fails if a waiting dialog call comes back into the code; and a panic now
  leaves its last words in `~/.local/state/multicorder/crash.log`.
- With no file dialog on the desktop at all, the new recordings folder could never have been
  chosen and nothing could have been recorded. Recordings then go to `Videos/Multicorder`.
- Inside the Flatpak the app could not ask whether somebody listens to the virtual microphone,
  and held the camera's pictures back all the time: the sound server refuses a greeting without
  the 256 bytes of a cookie, whatever they are, and the sandbox has no cookie file where it is
  looked for. The journal had it ("AUTH … Invalid argument", every five seconds).
- Three recordings at once lost pictures as soon as anything else drew on the graphics card,
  the app's own window included. Each output waited in its own thread until the graphics card
  had handed its picture back, and with three outputs and a window queueing there, that wait
  ate their 33 ms. The Windows version had met the same and moved the wait to a writer thread
  per file; done here, three files hold with the window open. (The second thing found on
  Windows – the window drawing at the screen's 60 Hz because its title was set with every
  frame, and because the toolkit takes a frame's length off any wait it is asked for – was true
  here to the digit, 60.0 frames a second, and is fixed too; alone it did not save the three
  files, but it halves what the window costs.)
- The third fix from Windows, files joining their outputs only once all are ready, guards
  against a file that begins with what was on before the recording. Here a file is ready in
  0.01 s, so it could have cost a single picture; it is in for encoders that take longer.
- A microphone made the way the camera is made (a PipeWire node that drives its listeners)
  was listed and delivered nothing: 88 bytes in three seconds. As an ordinary stream of class
  `Audio/Source`, run by the sound server's own clock, it delivers without a gap.
- A script asked for its next frame every 30 ms, which the toolkit turned into the screen's
  rate: every scripted check ran the window at 60 frames a second, and measurements with it.
- A microphone whose sound is moved earlier was silent in the recording (as on the Mac, where
  it was found): the mixer had read that stretch before the sound arrived. Readers now wait as
  much longer as the sound is moved. Put back for one run, the check reads "0 of 6 clicks in
  Mix"; with it, all six.
- Check Sync first assumed a frame is on screen 25 ms after it is drawn. On the nested desktop
  that was 38 ms off. It now asks the desktop for every flash (`wp_presentation`), and assumes
  only where nobody answers.
- Check Sync first turned the main window itself to full screen and back. In 3 of about 45
  checks the window's drawing then stalled – once for the length of the check, so no flash was
  shown and the camera was blamed, twice afterwards. The flashes now have surfaces of their own,
  one per screen as on the Mac, and the main window is left alone. That did not end it (see
  "Check Sync").
- The suggested delay could read "−0 ms".
- Sound was 43 ms behind the picture: AAC encoders lead in with one or two packets that nothing
  in GStreamer marks in the file. Those packets are now dropped behind the encoder.
- With x264 the picture was 96 ms late: B-frames shift a track's start, which a fragmented file
  cannot express. Recording now goes without B-frames.
- In a livestream, sound was 71 ms behind: the muxer waited 100 ms for audio that arrives 120 ms
  after its picture, and then had to push its timestamps forward. It waits longer now.
- A recording finished by GStreamer's "finalise" mode is unreadable after a crash for everything
  but GStreamer – and not dependably there. Recordings are standard fragmented MP4/MOV instead.
- Intel's Vulkan driver refuses a shader that indexes a locally built array with a computed
  value; the tone curve of the filter looks reads its points differently now.
- Guests saw greens too bright: VP8 is decoded as BT.601, the picture was converted as BT.709.
- A guest heard nothing at all from the host. Two faults, one behind the other. The mix that
  goes back to a guest was made from a mixer the guest node never had, so it was silence. And
  the offer did not say which packets are the host's sound (no `a=ssrc`): Chrome then finds the
  picture, but drops every packet of the sound ("Failed to demux RTP packet"). The mix is now
  made from the guest's inputs – an output or compositing as the channels of its mixer, without
  the guest – and the offer names both streams; an offer that does not is not sent out. Until
  then the trial had only looked at whether the guest's page had a sound track.
- A guest's tab in the live panel showed the picture coming from the guest, not the one going
  to them – with nobody connected, a hint to connect a picture that was connected.
- The PipeWire camera delivered under one picture per second when its pictures carried
  timestamps; they go out unstamped now.
- A screen cost 70 % of a core, most of it reordering and padding pixels on the CPU. The pixel
  order is now left to the texture format and the padding byte is overwritten by a small pass on
  the graphics card; the frame rate is limited by arrival time instead of stream timestamps.
- OpenGL does not come up on a Wayland window with this graphics library; without Vulkan the app
  now uses XWayland.
- The portal for global shortcuts only serves programs it can identify: the app registers itself
  with the desktop, which needs the desktop entry installed.
- In a window as narrow as tiled ones are, the program monitor ran over the arrangement column.
- Declining the share picker brought it up a second time and ended in an error: the answer to
  the selection was not read, and every failure was tried again without a restore token.
- A window that changed its size lost its capture: the capture element reports "disconnected"
  whenever its buffers are replaced, which a new size does. The source now watches for the end
  itself – the desktop closing the session, the stream failing, the element no longer asking
  for pictures.
- While a screen was shared, the desktop's stream for it showed up in the library as a camera
  called "unknown".
- An output that showed another output (a stream of the file's picture) showed some of its
  pictures twice and left others out, in some runs and not in others; in a file, a flash came a
  picture late or was missing. Each output drew by a clock of its own, and two clocks of the same
  rate keep their distance: started in the same moment, the second looked for the first one's
  new picture just when that was being drawn, and every tick was a race. With the old timing the
  count was 2 of 8 runs affected for two outputs and 8 of 8 for three in a row (112 of 1446
  pictures shown twice). Such an output now draws when the one it shows has a new picture, and
  stamps its picture with that one's time. Showing several outputs, it waits for the new picture
  of each: following only the first left the race with the others (an output and its follower
  into a third: 7 of 8 runs affected, a 30 and a 60 fps output into one: 4 of 8). The format run did not notice, because it judged
  files, lengths and dropped frames but only printed the sync; it judges that now.
- On Debian 12 the recorded picture ran ahead of the sound: flashes every 0.83 s instead of
  every second. GStreamer's VA-API encoders before 1.24 do not pass on the timestamps of the
  pictures they are given; they number their output evenly at the frame rate, so every picture
  that is missing on the way in pulls all later ones forward. (GStreamer's own tools show it:
  128 pictures with gaps come out ending at 4.23 s instead of 4.97 s.) The times of the pictures
  going into the encoder are now noted and put back on what comes out. The first attempt at
  that produced files with no picture at all, on every system: encoders shift all timestamps by
  a thousand hours and say so in their segment, so the comparison has to be made in running
  time. The selftest caught it. Ubuntu 24.04 (GStreamer 1.24) had a milder form of the same –
  sound a steady 6 ms behind – which the guard also removed.
- The same Debian drew only about 24 of 30 pictures a second, which is what made pictures go
  missing in the first place: Mesa 22.3's Vulkan is slow at handing a picture back. The selftest
  now counts the pictures it wrote and names OpenGL as the thing to try.
- The install script took a package name that Debian 12 merely knows for one it can install.
- In the Flatpak the panel icon failed: it answers under a bus name of its own, which a sandbox
  has to be told to allow.
- (2 December) The trial for outputs that join a take reported a beep 35 ms off in a file that
  joined: the file began while the beep was sounding, and the beep was found where the file
  begins. The trial was wrong, not the file; it leaves out beeps and flashes in a file's first
  150 ms now.
- A script asked "what came of the sync check?" in the very frame the check finished, and got
  the answer with the line about the screens empty – once in some dozen runs, and that run of
  `sync-test` failed. The result is printed a frame later now, when how it flashed is known.
- Two rows of the library with the same name – a webcam's camera and its microphone, on
  devices that name both alike – shared one id (found on Windows, in use). With stand-ins of
  one name it showed here as well: the camera's row did not react at all, and a double-click on
  the microphone's row added a camera and a microphone. A first comparison of old and new
  did not show it – it clicked both rows and only looked at the end, where both builds had a
  camera and a microphone on the canvas; it looks after each click now.
- With the three modes moved to the front of the toolbar, a row that is too wide lost its end
  under the buttons at the window's right edge – in German, while recording in the edit, in a
  narrow window: "Smart-Schnitt …" was half hidden. (Before, in the same case, it was the
  modes that ran out.) The row moves left when it has to.
- Not found by a test, but while writing it: "New Project …" would have been offered again as
  soon as Stop is pressed, while the take's files are still being closed – answered quickly, the
  take's "Cut Now" would have turned up in the new project. It waits until the files are closed,
  and `workflow-test` asks for a new project right after Stop to see that it does.
- The Flatpak's test empties its working folder, `~/.cache/multicorder-flatpak-test`, when it
  starts. On 4 December the new installation the bundle of 0.4.1 was to be tried in had been
  put into that very folder: the test removed it and then failed 60 of its checks with "not
  installed". It refuses such an installation now, before it removes anything.
