//! Windows: folder picker, media keys, error box.
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::engine::{Cmd, Engine};
    use crate::lang::tr;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MB_ICONERROR, MSG, MessageBoxW, WM_HOTKEY};

    pub fn reveal(p: &Path) {
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    pub fn error_box(s: &str) {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (t, c) = (w(s), w(tr("Sloy", "Слой")));
        // SAFETY: both strings are null-terminated
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONERROR) };
    }
    pub fn pick_folders(title: &str) -> Vec<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folders().unwrap_or_default()
    }
    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }
    pub fn pick_image() -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(tr("Playlist cover", "Обложка плейлиста")).add_filter(tr("Pictures", "Картинки"), &["jpg", "jpeg", "png", "webp", "bmp", "gif"]).pick_file()
    }
    /// Pause, next and previous keys on the keyboard and headphones, even when the window is minimized.
    pub fn media_keys(e: Engine) {
        std::thread::spawn(move || {
            // VK_MEDIA_NEXT, PREV, STOP, PLAY_PAUSE
            for (id, vk) in [(1, 0xB0), (2, 0xB1), (3, 0xB2), (4, 0xB3)] {
                // SAFETY: no window is passed, so messages go to this thread's queue
                unsafe { RegisterHotKey(std::ptr::null_mut(), id, MOD_NOREPEAT, vk) };
            }
            let mut m: MSG = unsafe { std::mem::zeroed() };
            while unsafe { GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) } > 0 {
                if m.message == WM_HOTKEY {
                    e.send(match m.wParam {
                        1 => Cmd::Next,
                        2 => Cmd::Prev,
                        3 => Cmd::Stop,
                        _ => Cmd::Toggle,
                    });
                }
            }
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn reveal(_: &Path) {}
    pub fn error_box(s: &str) {
        eprintln!("{s}");
    }
    pub fn pick_folders(_: &str) -> Vec<PathBuf> {
        vec![]
    }
    pub fn pick_folder(_: &str) -> Option<PathBuf> {
        None
    }
    pub fn pick_image() -> Option<PathBuf> {
        None
    }
    pub fn media_keys(_: crate::engine::Engine) {}
}

pub use imp::*;
