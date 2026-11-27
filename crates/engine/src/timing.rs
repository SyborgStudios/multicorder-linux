//! Measuring where time goes (`MULTICORDER_TIMING=1`): every output prints the spacing of its
//! pictures and how long drawing and handing them on took, a file output how long its pictures
//! waited for the graphics card, the interface how often it draws. Everything goes to stderr with
//! the word "timing" in front, a line every five seconds or 150 pictures.

use std::sync::OnceLock;

/// Is measuring switched on?
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MULTICORDER_TIMING").is_some_and(|v| !v.is_empty() && v != "0"))
}
