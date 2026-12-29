//! Interface language: English or Russian.
//!
//! The choice is one word, `en` or `ru`, in `language.txt` next to the program.
//! The installer writes this file; the player rewrites it when the language is switched.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static RU: AtomicBool = AtomicBool::new(false);
const FILE: &str = "language.txt";

/// Reads the choice. No file or an unknown word means English.
pub fn load(base: &Path) {
    let s = std::fs::read_to_string(base.join(FILE)).unwrap_or_default();
    RU.store(s.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case("ru"), Relaxed);
}

pub fn switch(base: &Path) -> std::io::Result<()> {
    let ru = !russian();
    std::fs::write(base.join(FILE), if ru { "ru" } else { "en" })?;
    RU.store(ru, Relaxed);
    Ok(())
}

pub fn russian() -> bool {
    RU.load(Relaxed)
}

/// Every visible phrase is written in both languages side by side.
pub fn tr(en: &'static str, ru: &'static str) -> &'static str {
    if russian() { ru } else { en }
}
