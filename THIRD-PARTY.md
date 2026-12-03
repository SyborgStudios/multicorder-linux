# Parts by others

Multicorder for Linux is licensed under GPL-3.0-or-later (see `LICENSE`). What it contains or is
built from that others wrote keeps its own licence:

## Compiled into the program

| Part | By | Licence |
|---|---|---|
| Selfie segmentation model (`crates/engine/models`) | Google (MediaPipe) | Apache-2.0 – see `crates/engine/models/NOTICE.md` |
| whisper.cpp, for the captions (through the `whisper-rs` crate, itself Unlicense) | The ggml authors | MIT |
| Fonts of the interface (through `egui`): Ubuntu Light, Hack, Noto Emoji, emoji-icon-font | Canonical, the Hack authors, Google, John Slegers | Ubuntu Font Licence 1.0, MIT, OFL-1.1, MIT |
| The symbols of the interface: the Phosphor icon font (through `egui-phosphor`) | The Phosphor Icons authors | MIT |
| DeepFilterNet3 model, for the noise removal of Clear Voice (embedded by the `deep-filter-rt` crate) | Hendrik Schröter (DeepFilterNet) | MIT or Apache-2.0 – see that crate's `NOTICE.md` |
| The list of root certificates for connections to the meeting point and the model download (through `webpki-roots`) | Mozilla | CDLA-Permissive-2.0 |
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

The speech model for the captions (`ggml-small-q5_1.bin`: OpenAI's Whisper "small" in whisper.cpp's
format, MIT) is not part of the program either: it is downloaded from
`huggingface.co/ggerganov/whisper.cpp` when captions are made for the first time.

## Pictures

The background pictures in `crates/engine/assets/backgrounds` and the icons in `packaging/icons`
were made by Simon Meyborg and are licensed like the program.
