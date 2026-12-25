//! The desktop app's window.

use eframe::egui;
use flac_tracksplit_app::{Action, App, Settings, TITLE};
use rfd::AsyncFileDialog;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

/// The name under which the settings are saved.
const SETTINGS_KEY: &str = "settings";

/// Open the window, and wait until it's closed.
pub fn run() -> anyhow::Result<()> {
    if cfg!(all(target_env = "musl", target_feature = "crt-static")) {
        // With a static libc, there's no way to load the system's graphics libraries.
        anyhow::bail!(
            "Can't open a window: this version for any Linux system only has a command line.\n\n\
             Run it with --help to see how to use that, or download the version for glibc \
             (\"linux-gnu\") to get the desktop app."
        );
    }
    #[cfg(windows)]
    close_own_console();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // This is also the name of the directory with the saved settings.
            .with_app_id("flac-tracksplit")
            .with_inner_size([720.0, 740.0])
            .with_min_inner_size([600.0, 540.0]),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|context| {
            let saved = context.storage.and_then(|s| s.get_string(SETTINGS_KEY));
            let settings = Settings::load(&saved.unwrap_or_default());
            settings.apply(&context.egui_ctx);
            let (sender, chosen) = channel();
            Ok(Box::new(Desktop {
                app: App::new(settings),
                sender,
                chosen,
            }))
        }),
    )
    .map_err(|error| {
        let message = format!(
            "Can't open a window: {error}\n\n\
             To use the command line instead, run this with --help to see how."
        );
        // There may be no console to show the error.
        #[cfg(windows)]
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(TITLE)
            .set_description(&message)
            .show();
        anyhow::anyhow!(message)
    })
}

/// Close the console if it was only opened for this program.
///
/// Newer versions of Windows don't open one, because of the setting in `windows.manifest`.
#[cfg(windows)]
fn close_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut processes = [0; 2];
    // SAFETY: The pointer and length describe a valid array.
    let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) };
    if count == 1 {
        // SAFETY: This has no preconditions.
        unsafe { FreeConsole() };
    }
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
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(SETTINGS_KEY, self.app.settings().save());
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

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
