#![cfg_attr(windows, windows_subsystem = "windows")]
//! Sloy is a portable offline player. A music folder is a playlist. There is no network code.

mod app;
mod engine;
mod lang;
mod library;
mod sys;
#[cfg(test)]
mod tests;
mod theme;
mod wires;

use eframe::egui;
use lang::tr;
use std::path::PathBuf;

fn main() {
    let base = std::env::var_os("SLOY_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)))
        .unwrap_or_else(|| PathBuf::from("."));
    lang::load(&base);
    let dirs = match library::Dirs::new(&base) {
        Ok(d) => d,
        Err(e) => {
            sys::error_box(&format!(
                "{}\n{}\n\n{e}\n\n{}",
                tr("Can't create the Data folder next to the program:", "Не получается создать папку Data рядом с программой:"),
                base.display(),
                tr("If the player is already open, close it. Otherwise move it to a folder where writing is allowed, such as the desktop.", "Если плеер уже открыт, закройте его. Иначе перенесите его туда, где разрешена запись, например на рабочий стол.")
            ));
            return;
        }
    };
    let lock = std::fs::File::create(dirs.data.join("lock"));
    if let Ok(f) = &lock
        && matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        sys::error_box(tr("Sloy is already running.", "Плеер уже запущен."));
        return;
    }
    let log = dirs.data.join("errors.log");
    std::panic::set_hook(Box::new(move |i| {
        use std::io::Write;
        if std::fs::metadata(&log).is_ok_and(|m| m.len() > 200_000) {
            let _ = std::fs::remove_file(&log);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            let _ = writeln!(f, "{i}");
        }
    }));
    let store = library::Store::load(&dirs);
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| i.to_rgba8()).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(tr("Sloy", "Слой"))
            .with_app_id("Sloy")
            .with_inner_size(store.win.unwrap_or([1180.0, 780.0]))
            .with_maximized(store.maximized)
            .with_min_inner_size([820.0, 560.0])
            .with_icon(egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() }),
        centered: true,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(tr("Sloy", "Слой"), options, Box::new(|cc| Ok(Box::new(app::App::new(cc, dirs, store))))) {
        sys::error_box(&format!("{}: {e}\n\n{}", tr("Can't open the window", "Не удалось открыть окно"), tr("Updating the graphics driver usually helps.", "Обычно помогает обновление драйвера видеокарты.")));
    }
}
