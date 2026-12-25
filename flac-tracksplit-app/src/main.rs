//! Desktop app to split whole-disc FLAC files into tracks. So far, this only opens a window.

// Don't open a console along with the window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

const TITLE: &str = "flac-tracksplit (unofficial fork)";

#[derive(Default)]
struct App {}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(TITLE);
            ui.label("This app can't split files yet. Please use the command line program.");
        });
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        TITLE,
        eframe::NativeOptions::default(),
        Box::new(|_| Ok(Box::<App>::default())),
    )
}
