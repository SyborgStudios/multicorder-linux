# Contributing

Fixes and improvements are welcome – above all for desktops, graphics cards and devices that
`docs/verification.md` lists as not checked.

## Before you send something

```sh
cargo build --release
cargo test --lib --bins --tests
cargo clippy --workspace
```

- Say what you ran and on what (desktop, graphics card, GStreamer version). Anything that touches
  capture, timing or encoding should be tried for real: `multicorder --selftest`, the examples in
  `crates/engine/examples` (`formats` and `chain` judge sync by themselves), and for screen capture
  `tools/capture-sandbox.sh tools/capture-test.sh`.
- Anything a person would do with the window is tried by doing it: the app's `--script` presses
  buttons (`click X Y`), drags (`drag X1 Y1 X2 Y2`) and presses keys, and `tools/dialog-test.sh`
  answers the desktop's file dialogs. A path that only a hand can reach is a path nobody has
  run – every file dialog ended the program for that reason until somebody pressed Record.
- Where a feature needs devices or people, stand-ins are made for the test instead of leaving
  it untried: `tools/voices-test.sh` makes two cameras and two microphones out of test signals
  to see whom Smart Cut shows when somebody speaks, `tools/sync-test.sh` a silent output for
  the clicks of Check Sync.
- What goes out is tried as it goes out. Inside the Flatpak's sandbox paths and permissions
  differ from those of a program started from the build folder: `tools/flatpak-test.sh` runs
  the installed bundle there. (Save As could not save a name typed without its ending in the
  Flatpak, while every test outside it passed.)
- Comments say why, not what. New ones in English.
- The Mac app is the reference for how things behave. Where Linux has to differ, the README's
  "Things that work differently on Linux" says how.
- This repository is the Linux version. Code for macOS or Windows does not belong here.

## Contributor agreement

Multicorder for Linux is published under GPL-3.0-or-later by Simon Meyborg (Syborg Studios), who
also publishes Multicorder for macOS and Windows. Those versions share code with this repository
and are not open source. So that a contribution can go into all of them, it is accepted on these
terms.

By submitting a contribution – a pull request, a patch or anything else meant to become part of
this project – you agree that:

1. You wrote it yourself, or otherwise have the right to submit it on these terms. If your
   employer has rights in what you write, you have its permission.
2. You license it to everyone under GPL-3.0-or-later, as part of this project.
3. You also grant Simon Meyborg a perpetual, worldwide, non-exclusive, royalty-free, irrevocable
   licence to use, reproduce, modify, distribute and sublicense your contribution, in source and
   in built form, under any licence terms – including in products that are not open source. This
   includes a licence to any patent claims of yours that the contribution necessarily infringes.
4. The copyright in your contribution stays with you, and you remain free to use it anywhere
   else.

To confirm, keep this line in the description of your pull request:

```
I agree to the Multicorder contributor agreement in CONTRIBUTING.md.
```
