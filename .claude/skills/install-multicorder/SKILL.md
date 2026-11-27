---
name: install-multicorder
description: Install, update or remove Multicorder for Linux on this machine, whatever the distribution (Arch, Debian, Ubuntu, Fedora, openSUSE and others) - finds what the system lacks, gets the right packages, builds from source, installs the program with its launcher entry and proves it works with the built-in selftest. Use this whenever the user wants to install, set up, build, try, update, reinstall or uninstall Multicorder, when the build fails, or when recording, screen capture, the virtual camera, hardware encoding or global shortcuts do not work after installing - even if they never say "install".
---

# Installing Multicorder

Multicorder is built from source: Rust on GStreamer, PipeWire and the desktop portals. Whether
that goes well on a given machine depends on three things, and almost every failure is one of
them:

1. **the tools to build** - a C/C++ compiler, CMake, pkg-config and a Rust that is new enough
   (distributions' own Rust is often too old);
2. **GStreamer's development files** - headers and `.pc` files, in packages named differently
   everywhere;
3. **what it uses when it runs** - GStreamer plugins (an H.264 encoder among them, which is
   where distributions differ most), PipeWire, the desktop's portal, a Vulkan driver.

Two scripts in the repository do the mechanical part. `tools/check-system.sh` looks at the
machine and names what is missing *by what it is* (a tool, a `.pc` file, a GStreamer element) -
that is the ground truth on any distribution. `tools/install-deps.sh` knows the package names for
the common families. Your part is the judgement around them: what needs the user's say, what a
failure means, and an honest account at the end of what was verified.

## The way through

### 1. Be in a checkout

The scripts live in the repository. If the working directory is not it (no
`tools/check-system.sh`), clone it first - into the place the user names, otherwise
`~/src/multicorder-linux`:

```sh
git clone https://github.com/SyborgStudios/multicorder-linux.git
```

### 2. Look before changing anything

```sh
tools/check-system.sh
```

Read all of it. It changes nothing, exits 1 if something required is missing, and its sections
(*To build*, *To run*, *Optional*, *Installed*) tell you which of the steps below are needed at
all. If Multicorder is already installed and the user reports a problem, this output plus
`references/troubleshooting.md` is where to start - not a reinstall.

The check starts every tool it finds, so a stand-in that does not run counts as missing. It is
still a check and not the build: where the two disagree, the build is right - fix what its
first error names.

### 3. Get the packages

```sh
tools/install-deps.sh              # prints the commands for this distribution
tools/install-deps.sh --optional   # … and what is optional, with what each is for
```

Installing packages changes the user's system, so they see the command before it runs. Check
whether you can run it at all: `sudo -n true` succeeds only if sudo asks for no password. If it
does not, you cannot type the password - give the user the exact command to run themselves (in
Claude Code they can type `! ` in front of it to run it in this session) and carry on when they
say it is done. Never work around this.

Things worth knowing here:

- **Third-party repositories** (RPM Fusion, Packman, PPAs) change whom the system trusts. The
  script only names them as optional. Add one only if the user wants what it brings.
- **Rust**: where the distribution's Rust is too old the script uses `rustup` - from a package
  where there is one, otherwise the official installer, which is a download-and-run. Say so
  before running it.
- **Something that is there but not on `PATH`, or on `PATH` but broken** (the check says which):
  a working copy elsewhere on the machine can be used for the commands at hand by putting its
  folder first on `PATH`. That needs nobody's permission - it changes nothing - but say in your
  report that you did it and what would make it permanent, because the next update needs the
  same. Do not edit the user's shell profile or a version manager's settings unasked.
- **Optional packages** (`--optional`): build and verify first, then name them in the report
  with what each would add. They are the user's choice, not a step.
- **A distribution the script does not know** (exit status 3): it prints what is needed by what
  it is. Map that to packages yourself - `references/distros.md` has the method and the file
  names to search for.
- Package names drift between releases. After installing, **run `tools/check-system.sh` again**
  and go by what it still reports, not by the list having run without errors.

### 4. Build

```sh
export PATH="$HOME/.cargo/bin:$PATH"   # where rustup puts cargo; harmless if it is elsewhere
cargo build --release
```

The first build downloads several hundred crates and compiles for about ten minutes on a
four-core laptop (whisper.cpp is compiled along), longer on less; `target/` ends up at about
2 GB. Give the command a long timeout or run it in the background - it is not stuck. If it
fails, the *first* error is the one that matters; `references/troubleshooting.md` lists what
the usual ones mean.

### 5. Prove it before installing

```sh
./target/release/multicorder --selftest
```

This records test picture and test tone for eight seconds with a pause in the middle (six
seconds end up in the file) and measures where the flashes of the picture lie against the
beeps of the sound. A good result exits with status 0 and has

- a `Graphics:` line (Vulkan, or OpenGL where there is no Vulkan driver),
- an encoder for H.264 and for AAC,
- `0 dropped` and a `Pictures:` line with all of them, or all but one or two (`180 of 180`),
- three `Median` lines within a few milliseconds - the picture's two halves against each other
  and each against the sound; they are labelled *Camera*, *Screen* and *Microphone* because the
  same check is used on real recordings (in German on a German desktop),
- and **no** `Missing for …` line.

The recording and a copy of the report stay in the temporary folder
(`/tmp/multicorder-selftest/`, `/tmp/multicorder-selftest.txt`); they are small and can go.

If `Pictures:` says the machine does not keep up, the recording is still in sync but stutters;
an old graphics driver is the usual reason, and the line itself says what to try
(`WGPU_BACKEND=gl`, which draws with OpenGL – the user then starts the app that way too).

A `Missing for recording / capture / streaming / guests: …` line names plugin sets by their Arch
names; `references/distros.md` says what they are called elsewhere. Recording is the one the app
cannot do without. The selftest needs a graphics device but no desktop session, so it also runs
over SSH.

### 6. Install

For the current user - no root, easy to remove, and the default unless the user asks otherwise:

```sh
PREFIX="$HOME/.local" ./tools/install.sh
```

System-wide instead: `sudo ./tools/install.sh` (into `/usr/local`). Either puts the binary, the
launcher entry, the icons and the licence notices in place. The launcher entry is not cosmetic:
the desktop only gives global shortcuts to programs it can identify by it. It starts the
program by its full path, so the launcher works even where `~/.local/bin` is not on `PATH`;
typing `multicorder` in a terminal does need it there - the check in the next step says.

### 7. Check what was installed, then report

```sh
tools/check-system.sh --run        # its last part, "Installed", finds the program and its launcher entry
~/.local/bin/multicorder --version
```

Then tell the user, briefly and truthfully:

- where it was installed and how to start it (the launcher, or `multicorder`);
- what the selftest measured;
- what was left out and what that costs (no hardware encoder: recording uses the CPU; no
  v4l2loopback: the virtual camera is invisible to Zoom, Teams and Chrome; …);
- what only they can do: the first screen or window they add opens the desktop's own share
  dialog, and on Hyprland the global shortcuts have to be bound in its configuration (the
  README's "Things that work differently on Linux" has the lines);
- anything you could not check, as such. A build that compiled is not a recording that works -
  the selftest is the evidence, and what it did not cover (real cameras, the share dialog) was
  not tested by you.

## Updating and removing

Update: `git pull`, then steps 4 to 6 again (the build is quick the second time).

Remove: `./tools/install.sh --uninstall` with the same `PREFIX` as when installing. What else
there is, for the user to decide about - name it, with sizes, rather than deleting it:

- the checkout with its `target/` folder (about 2 GB; `cargo clean` empties it and keeps the
  source) and the selftest's files in `/tmp`;
- the user's own files: projects and settings in `~/.local/share/multicorder`,
  `~/.local/state/multicorder` and `~/.config/multicorder`; recordings in the folder the user
  chose in the app (`recordingsFolder` in `~/.config/multicorder/settings.json` names it; up to
  version 0.2.0 it was `~/Videos/Multicorder`). Delete those only if the user asks for it by
  name, and never the recordings on a guess;
- the packages from step 3. They stay; most are shared with other programs.

## Systems that need a different approach

Read `references/distros.md` before starting on any of these: an immutable system (Fedora
Silverblue, Kinoite, Bazzite, SteamOS), NixOS, a release with GStreamer older than 1.22
(Ubuntu 22.04, Debian 11), a machine that is not x86-64, or a session without Wayland.

## References

- `references/distros.md` - package names by family and how they were verified, what differs
  between distributions (Rust, codecs), how to find packages on one that is not listed, and the
  special systems above.
- `references/troubleshooting.md` - build errors, selftest results and problems after installing
  (screen capture, virtual camera, shortcuts, encoders), each with its cause and remedy.
