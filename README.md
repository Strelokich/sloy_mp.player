# Sloy

An offline music player for Windows. Every music folder becomes a playlist.

## Build

Rust 1.89 or newer:

    cargo build --release

The result is `target\release\Sloy.exe`. Nothing else from `target` is needed for a release.

## Source

- `lang.rs`: English and Russian interface
- `engine.rs`: sound and queue, in a separate thread
- `library.rs`: playlists, tags, covers, search
- `wires.rs`: sky and wires that react to the sound
- `theme.rs`: colors, fonts, icons, placeholder covers
- `app.rs`: the window
- `sys.rs`: Windows folder picker, media keys

Tests: `cargo test`. With real files: `SLOY_MUSIC=folder cargo test -- --nocapture`
