//! Desktop app to split whole-disc FLAC files into tracks.

// Don't open a console along with the window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use flac_tracksplit_app::{Action, App, TITLE};
use rfd::AsyncFileDialog;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

fn main() -> eframe::Result {
    let mut app = App::default();
    // This is how files are passed when opening them with the app.
    let files: Vec<_> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect();
    app.open_files(&files);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([640.0, 680.0])
            .with_min_inner_size([480.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|_| {
            let (sender, chosen) = channel();
            Ok(Box::new(Desktop {
                app,
                sender,
                chosen,
            }))
        }),
    )
}

/// What was chosen in a dialog.
enum Chosen {
    File(PathBuf),
    SaveIn(PathBuf),
}

struct Desktop {
    app: App,
    sender: Sender<Chosen>,
    chosen: Receiver<Chosen>,
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        for chosen in self.chosen.try_iter() {
            match chosen {
                Chosen::File(path) => self.app.open_files(&[path]),
                Chosen::SaveIn(path) => self.app.set_save_in(path),
            }
        }
        let action = self.app.show(ui);
        let dialog = |dir: Option<&Path>| {
            let dialog = AsyncFileDialog::new().set_parent(&*frame);
            match dir {
                Some(dir) => dialog.set_directory(dir),
                None => dialog,
            }
        };
        match action {
            None => {}
            Some(Action::ChooseFlac) => {
                let file = dialog(self.app.album_dir())
                    .add_filter("FLAC file", &["flac"])
                    .pick_file();
                self.wait_for(ui.ctx(), file, Chosen::File);
            }
            Some(Action::ChooseCue) => {
                let file = dialog(self.app.album_dir())
                    .add_filter("CUE sheet", &["cue"])
                    .pick_file();
                self.wait_for(ui.ctx(), file, Chosen::File);
            }
            Some(Action::ChooseSaveIn) => {
                self.wait_for(
                    ui.ctx(),
                    dialog(self.app.save_in()).pick_folder(),
                    Chosen::SaveIn,
                );
            }
            Some(Action::OpenFolder(path)) => {
                // There's nothing useful to do if there is no file manager.
                let _ = open::that_detached(path);
            }
        }
    }
}

impl Desktop {
    /// Wait for a dialog without blocking the window.
    fn wait_for(
        &self,
        ctx: &egui::Context,
        dialog: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
        chosen: fn(PathBuf) -> Chosen,
    ) {
        let (ctx, sender) = (ctx.clone(), self.sender.clone());
        thread::spawn(move || {
            if let Some(handle) = pollster::block_on(dialog) {
                let _ = sender.send(chosen(handle.path().into()));
                ctx.request_repaint();
            }
        });
    }
}
