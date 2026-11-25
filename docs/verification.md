# What was checked on Linux, and how

State of 23 November 2026. Every line under "Checked" was run on the machine below and measured
or looked at; nothing is listed there because it compiles. What could not be run is at the end.

**Machine:** Intel Core i3-8100T (4 cores), UHD Graphics 630, Logitech C270 webcam, RØDE NT1 5th
Gen. Omarchy 4.5 (Arch Linux, kernel 7.2), Hyprland 0.56.2 on Wayland, PipeWire 1.6.9, GStreamer
1.28.8, Mesa 26.2.5, xdg-desktop-portal 1.22.1 with the Hyprland backend 1.4.1, Rust 1.100.

Picture against sound was measured with ffmpeg as an independent witness: the test picture
flashes white on every full second, the test tone beeps on it; the frames' brightness and the
beeps' onsets are read from the finished file.

## Checked

### Tests

154 automated tests pass (`cargo test`): 98 of the project model (ported from the Mac's), 48 of
the engine, 8 of the app. One engine test uploads pictures to the real graphics card and reads
them back (Vulkan and OpenGL).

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
one is missing. Its case with three files at once is real work for this computer: with another
program drawing all the time (a browser, Multicorder's own window), flashes came up to 20 ms
late and went missing in all three files, the directly fed ones included; on the quiet machine
all were at +1 ms.

### Sources

- Camera (C270): 1280×720 through Motion JPEG – the mode picker prefers it over the 7.5 fps the
  camera offers raw at that size. Through PipeWire, and through V4L2 directly.
- All four microphones at once, with the PulseAudio protocol and with PipeWire natively.
- System audio: a tone played into a virtual output is captured at the level it was played, with
  both audio back ends.
- Screen and window: see "Screen capture" below.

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
  standby picture. Not offered among Multicorder's own cameras.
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
- Global shortcuts: with the desktop entry installed, the compositor lists all seven, and
  triggering `record-stop` through it starts and stops a recording.
- Under X11 (XWayland) the app starts and records. With OpenGL forced, it switches to XWayland
  and works there.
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

### Screen capture

Through the real path – xdg-desktop-portal, Hyprland's portal backend, PipeWire – on a throwaway
desktop: `tools/capture-sandbox.sh` starts a nested compositor with a private session bus and
portal, whose share picker is answered by a script instead of a person.
`tools/capture-test.sh` runs these on it (15 checks, all pass):

- A screen is picked and runs; the desktop asked once.
- After a restart of the app the same screen runs without asking again (restore token).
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
`tools/install.sh`, uninstall. All steps ran through on all six.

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

`tools/build-flatpak.sh` builds a bundle of 21 MB on the freedesktop 26.08 runtime (a quarter of
an hour). Installed for the user and run inside the sandbox on the development machine: the
selftest (graphics-card encoder through the runtime's VA-API extension, 180 of 180 pictures,
+1 ms), and the app itself – record, pause, stop, cut, export of test signals (take 0.0 ms,
0 dropped).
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
  included. The build from the day before did the same in the same hour; on a quiet machine the
  case is at +1 ms.

## Not checked

- **The desktop's own share picker with a person in front of it.** It is the desktop's question
  to whoever sits at the machine, and was left unanswered; on the real desktop it was only seen
  to open. The sandbox's stand-in answers in the same format, so what remains unchecked is the
  click itself. `cargo run --release -p mc-engine --example sources -- --screen --window` shows
  it in a few seconds.
- Screen capture through other desktops' portals (GNOME, KDE Plasma, wlroots): their pickers,
  their way of ending a capture, their cursor modes.
- **Virtual camera through v4l2loopback** (for Zoom, Teams, Chrome): the kernel module is not
  installed here and loading it needs administrator rights.
- Dialogs for opening and saving files, importing media, and drag and drop – they need a hand.
- A guest sharing their screen; a full stream to Twitch or YouTube with a real key.
- A person as guest, on another computer and network: what was tried is a browser on this
  machine. Smart Cut following who speaks in a compositing (it runs the same code as for an
  output; no speech was fed to it).
- A livestream or the virtual camera chosen from "Send To" in the app: the menu was opened and
  "File Output" chosen; the other two were tried through the engine only.
- Smart Cut's guess at the window in use, with real windows (its logic has unit tests).
- Devices being unplugged and plugged back in.
- Everything else on other desktops (GNOME, KDE Plasma, Sway) and other graphics cards (AMD,
  NVIDIA).
- The Arch package build (`packaging/arch/PKGBUILD` builds from the repository's remote).
- **On the other distributions, everything that needs a desktop session.** The containers had
  none: no PipeWire, no portal, no window. Cameras, microphones, the share dialog, the interface
  itself were only ever seen on Arch. Nor was any of it tried on those distributions' own
  kernels, or with AMD or NVIDIA graphics.
- **In the Flatpak:** the share dialog for screens and windows, a camera's picture, guests, a
  livestream, stream keys in the keyring, global shortcuts. The bundle of release 0.1.0 is older
  than compositing and than the fixes for what a guest hears. The kernel module for the virtual
  camera cannot be set up from inside a sandbox at all.
## What testing changed

Found by running, not by reading:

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
