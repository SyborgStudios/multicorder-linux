# Parts by others

Multicorder for Linux is licensed under GPL-3.0-or-later (see `LICENSE`). What it contains or is
built from that others wrote keeps its own licence:

## Compiled into the program

| Part | By | Licence |
|---|---|---|
| Selfie segmentation model (`crates/engine/models`) | Google (MediaPipe) | Apache-2.0 – see `crates/engine/models/NOTICE.md` |
| whisper.cpp, for the captions (through the `whisper-rs` crate, itself Unlicense) | The ggml authors | MIT |
| Fonts of the interface (through `egui`): Ubuntu Light, Hack, Noto Emoji, emoji-icon-font | Canonical, the Hack authors, Google, John Slegers | Ubuntu Font Licence 1.0, MIT, OFL-1.1, MIT |
| The Rust crates in `Cargo.lock` | their authors | MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 and the like – none of them copyleft |

The licence of every crate that goes into the program:

```sh
cargo tree -e normal --prefix none --format "{p} – {l}" | sed 's/ (\*)$//' | sort -u
```

Whoever passes on a built program passes these notices on with it; `tools/install.sh` puts this
file, the licence and the model's notice into `share/licenses/multicorder`.

## Used when it runs, not included

GStreamer and its plugins (LGPL; some of the plugins it can load are under other licences, the
x264 encoder for one is GPL), PipeWire, the desktop portals. They come from the system.

## Pictures

The background pictures in `crates/engine/assets/backgrounds` and the icons in `packaging/icons`
were made by Simon Meyborg and are licensed like the program.
