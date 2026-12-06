// is that "lossless" file really lossless??
// Window setup only, the screens live in ui/ and the detection in the library half.

// no console window behind the app in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use std::path::PathBuf;

use eframe::egui;

fn main() {
    // anything dragged onto the .exe itself arrives as an argument
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TrueLossless")
            .with_inner_size([1280.0, 780.0])
            .with_min_inner_size([940.0, 560.0])
            .with_drag_and_drop(true)
            .with_icon(ui::theme::app_icon()),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "TrueLossless",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc, paths)))),
    );
    // no console in release builds, so without this it would just silently die
    if let Err(e) = result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("TrueLossless couldn't start")
            .set_description(format!(
                "The window couldn't be opened, usually a graphics driver problem.\n\n{e}"
            ))
            .show();
        std::process::exit(1);
    }
}
