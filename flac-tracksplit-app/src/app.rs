//! The app's state and user interface.

use crate::{
    album::{Album, CueFile, display_name, has_extension},
    settings::Settings,
    split::Split,
};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use flac_tracksplit::{Encoding, Placeholder, PlannedTrack, encodings};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const ENCODING_HELP: &str = "\
    This CUE sheet doesn't use Unicode, and doesn't say how its text is encoded, so this is a guess.\n\n\
    If titles look garbled, choose another encoding. This affects the names and tags of the new \
    files, but doesn't change the CUE sheet.";

const DEFAULT_FOLDER: &str = "{album_artist}/{album_year} - {album_name}";

/// Something that the user wants to do outside of the app's window.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    ChooseFlac,
    ChooseCue,
    ChooseSaveIn,
    OpenFolder(PathBuf),
}

/// The app, independent of the platform it runs on.
pub struct App {
    album: Option<Album>,
    /// A CUE sheet that was dropped before its FLAC file.
    waiting_cue: Option<CueFile>,
    /// Why the most recent file couldn't be used.
    input_error: Option<String>,
    /// Where to save, if not next to the FLAC file.
    save_in: Option<PathBuf>,
    /// The pattern for the name of the album's folder.
    folder: String,
    /// The tracks to write, or why that isn't possible.
    output: Result<Vec<PlannedTrack>, String>,
    /// How many of the tracks to write exist already.
    existing: usize,
    progress: Progress,
    settings: Settings,
}

enum Progress {
    Idle,
    Splitting(Split),
    Done { tracks: usize, folder: PathBuf },
    Failed(String),
}

impl Default for App {
    fn default() -> Self {
        Self {
            album: None,
            waiting_cue: None,
            input_error: None,
            save_in: None,
            folder: DEFAULT_FOLDER.into(),
            output: Ok(vec![]),
            existing: 0,
            progress: Progress::Idle,
            settings: Settings::default(),
        }
    }
}

impl App {
    /// Make an app that looks as set. Its context needs to have the settings applied to it.
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Default::default()
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Use files that were dropped or chosen: a FLAC file, a CUE sheet, or both.
    pub fn open_files(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() || self.is_splitting() {
            return;
        }
        self.input_error = self.try_open_files(paths).err().map(|e| format!("{e:#}"));
        self.update_output();
    }

    fn try_open_files(&mut self, paths: &[PathBuf]) -> anyhow::Result<()> {
        let of_type = |extension| {
            let mut paths = paths.iter().filter(move |p| has_extension(p, extension));
            (paths.next(), paths.next().is_some())
        };
        let (flac, more_flacs) = of_type("flac");
        let (cue, more_cues) = of_type("cue");
        anyhow::ensure!(
            !more_flacs && !more_cues,
            "Please use one album at a time: a FLAC file, and a CUE sheet if it needs one"
        );
        if flac.is_none() && cue.is_none() {
            anyhow::bail!(
                "{} is neither a FLAC file nor a CUE sheet",
                display_name(&paths[0])
            );
        }
        let cue = cue.map(|path| CueFile::read(path, None)).transpose()?;
        match (flac, &self.album) {
            (Some(flac), _) => {
                let cue = cue.or_else(|| self.waiting_cue.clone());
                self.album = Some(Album::load(flac, cue)?);
                self.waiting_cue = None;
            }
            (None, Some(album)) => self.album = Some(Album::load(&album.path, cue)?),
            (None, None) => self.waiting_cue = cue,
        }
        Ok(())
    }

    /// Set the folder in which to put albums' folders.
    pub fn set_save_in(&mut self, dir: PathBuf) {
        if !self.is_splitting() {
            self.save_in = Some(dir);
            self.update_output();
        }
    }

    /// The folder in which to put albums' folders.
    pub fn save_in(&self) -> Option<&Path> {
        self.save_in.as_deref().or_else(|| self.album_dir())
    }

    /// The folder with the FLAC file.
    pub fn album_dir(&self) -> Option<&Path> {
        self.album.as_ref()?.path.parent()
    }

    pub fn is_splitting(&self) -> bool {
        matches!(self.progress, Progress::Splitting(_))
    }

    fn update_output(&mut self) {
        self.progress = Progress::Idle;
        self.output = match (&self.album, self.save_in()) {
            (Some(album), Some(save_in)) if album.has_cue_sheet() => album
                .plan(save_in, &self.folder)
                .map_err(|e| capitalize(&format!("{e:#}"))),
            _ => Ok(vec![]),
        };
        let tracks = self.output.as_deref().unwrap_or_default();
        self.existing = tracks.iter().filter(|track| track.path.exists()).count();
    }

    fn start(&mut self) {
        if let (Some(album), Ok(tracks)) = (&self.album, &self.output) {
            self.progress = match Split::start(album, tracks.clone()) {
                Ok(split) => Progress::Splitting(split),
                Err(e) => Progress::Failed(format!("{e:#}")),
            };
        }
    }

    fn update_progress(&mut self, ctx: &egui::Context) {
        let Progress::Splitting(split) = &mut self.progress else {
            return;
        };
        match split.poll() {
            None => ctx.request_repaint_after(Duration::from_millis(50)),
            Some(Ok(())) => {
                let first = self.output.as_ref().ok().and_then(|tracks| tracks.first());
                self.progress = Progress::Done {
                    tracks: split.total,
                    folder: first
                        .and_then(|track| track.path.parent())
                        .unwrap_or(Path::new("."))
                        .into(),
                };
            }
            Some(Err(e)) => self.progress = Progress::Failed(format!("{e:#}")),
        }
    }

    /// Show the user interface.
    pub fn show(&mut self, ui: &mut Ui) -> Option<Action> {
        self.update_progress(ui.ctx());
        let dropped: Vec<_> = ui.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_path_buf()).collect()
        });
        self.open_files(&dropped);

        let mut action = None;
        let margin =
            egui::Frame::central_panel(ui.style()).inner_margin(2.0 * ui.spacing().item_spacing.x);
        egui::Panel::top("header").frame(margin).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(big_button_size(ui).y);
                ui.strong(crate::TITLE);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.show_settings_button(ui);
                });
            });
        });
        egui::Panel::bottom("footer")
            .frame(margin)
            .show_separator_line(false)
            .show(ui, |ui| self.show_footer(ui, &mut action));
        if self.album.is_some() {
            egui::Panel::top("input")
                .frame(margin)
                .show(ui, |ui| self.show_input(ui, &mut action));
            egui::Panel::bottom("output")
                .frame(margin)
                .show(ui, |ui| self.show_output(ui, &mut action));
            egui::CentralPanel::default()
                .frame(margin)
                .show(ui, |ui| self.show_info(ui));
        } else {
            egui::CentralPanel::default()
                .frame(margin)
                .show(ui, |ui| self.show_empty(ui, &mut action));
        }
        if !self.is_splitting() && ui.input(|input| !input.raw.hovered_files.is_empty()) {
            show_drop_hint(ui);
        }
        action
    }

    fn show_empty(&self, ui: &mut Ui, action: &mut Option<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 90.0).max(0.0));
            match &self.waiting_cue {
                None => {
                    ui.heading("Drop a FLAC file here");
                    ui.label("If its CUE sheet is in a separate file, you can drop both.");
                }
                Some(cue) => {
                    ui.heading("Now drop the FLAC file here");
                    ui.label(format!("It will be split by {}.", display_name(&cue.path)));
                }
            }
            ui.add_space(ui.spacing().item_spacing.y);
            if ui.button("Choose FLAC file…").clicked() {
                *action = Some(Action::ChooseFlac);
            }
            ui.add_space(ui.spacing().item_spacing.y);
            self.show_input_error(ui);
        });
    }

    fn show_input_error(&self, ui: &mut Ui) {
        if let Some(error) = &self.input_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn show_input(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let Some(album) = &self.album else { return };
        let mut encoding = None;
        ui.add_enabled_ui(!self.is_splitting(), |ui| {
            row(ui, "FLAC file", |ui| {
                if ui.button("Change FLAC…").clicked() {
                    *action = Some(Action::ChooseFlac);
                }
                fill(ui, display_name(&album.path).into());
            });
            row(ui, "CUE sheet", |ui| {
                let (text, button) = match &album.cue {
                    Some(cue) => (display_name(&cue.path).into(), "Change CUE…"),
                    None if album.has_cue_sheet() => {
                        ("Embedded in the FLAC file".into(), "Change CUE…")
                    }
                    None => {
                        let text = RichText::new("Not found. Drop it here, or choose it.");
                        (text.color(ui.visuals().warn_fg_color), "Choose CUE…")
                    }
                };
                if ui.button(button).clicked() {
                    *action = Some(Action::ChooseCue);
                }
                fill(ui, text);
            });
            if let Some(cue) = &album.cue
                && let Some(current) = cue.encoding
            {
                row(ui, "Text encoding", |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = |encoding: &'static Encoding| {
                            encodings()
                                .into_iter()
                                .find(|(_, e)| *e == encoding)
                                .map_or(encoding.name(), |(name, _)| name)
                        };
                        let menu = egui::ComboBox::from_id_salt("encoding")
                            .selected_text(name(current))
                            .show_ui(ui, |ui| {
                                for (name, option) in encodings() {
                                    if ui.selectable_label(option == current, name).clicked() {
                                        encoding = Some((cue.path.clone(), option));
                                    }
                                }
                            });
                        set_accessible_name(ui, menu.response.id, "Text encoding");
                        let help = egui::Button::new("?")
                            .corner_radius(255)
                            .sense(egui::Sense::hover());
                        let help = ui.add(help).on_hover_text(ENCODING_HELP);
                        set_accessible_name(ui, help.id, "About the text encoding");
                    });
                });
            }
        });
        if let Some(error) = &album.cue_error {
            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
        }
        self.show_input_error(ui);
        if let Some((cue, encoding)) = encoding {
            let flac = album.path.clone();
            let album = CueFile::read(&cue, Some(encoding))
                .and_then(|cue| Album::load(&flac, Some(cue)))
                .map(|album| self.album = Some(album));
            self.input_error = album.err().map(|e| format!("{e:#}"));
            self.update_output();
        }
    }

    fn show_info(&self, ui: &mut Ui) {
        let Some(album) = &self.album else { return };
        let detail = |detail, missing: &str| album.detail(detail).unwrap_or(missing.into());
        ui.add(
            egui::Label::new(RichText::new(detail(Placeholder::Name, "Unknown album")).heading())
                .truncate(),
        );
        let mut line = vec![detail(Placeholder::Artist, "Unknown artist")];
        line.extend(album.detail(Placeholder::Year));
        if !album.tracks.is_empty() {
            line.push(match album.tracks.len() {
                1 => "1 track".into(),
                n => format!("{n} tracks"),
            });
            let seconds = album.tracks.iter().map(|track| album.seconds(track)).sum();
            line.push(duration(seconds));
        }
        ui.add(egui::Label::new(line.join("  ·  ")).truncate());
        ui.add_space(ui.spacing().item_spacing.y / 2.0);

        let album_artist = album.detail(Placeholder::Artist);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y /= 4.0;
                for track in &album.tracks {
                    let value = |name| track.track.tag_value(name).map(ToString::to_string);
                    let mut title = value("TITLE").unwrap_or("Untitled".into());
                    if let Some(artist) =
                        value("ARTIST").filter(|a| Some(a) != album_artist.as_ref())
                    {
                        title = format!("{title}  –  {artist}");
                    }
                    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                    let layout = Layout::right_to_left(Align::Center);
                    ui.allocate_ui_with_layout(size, layout, |ui| {
                        // Leave space for the scroll bar.
                        ui.add_space(8.0);
                        ui.monospace(duration(album.seconds(track)));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.monospace(format!("{:02}", track.track.number));
                            ui.add(egui::Label::new(title).truncate());
                        });
                    });
                }
            });
    }

    fn show_output(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let mut changed = false;
        ui.add_enabled_ui(!self.is_splitting(), |ui| {
            row(ui, "Save in", |ui| {
                if ui.button("Browse…").clicked() {
                    *action = Some(Action::ChooseSaveIn);
                }
                let dir = self.save_in().map(|dir| dir.display().to_string());
                fill(ui, dir.unwrap_or_default().into());
            });
            row(ui, "Folder name", |ui| {
                let id = ui.make_persistent_id("folder");
                for (label, placeholder) in [
                    ("+ Year", Placeholder::Year),
                    ("+ Album", Placeholder::Name),
                    ("+ Artist", Placeholder::Artist),
                ] {
                    let text = format!("{{{}}}", placeholder.name());
                    if ui
                        .button(label)
                        .on_hover_text(format!("Insert {text}"))
                        .clicked()
                    {
                        insert_at_cursor(ui, id, &mut self.folder, &text);
                        changed = true;
                    }
                }
                let edit = egui::TextEdit::singleline(&mut self.folder)
                    .margin(ui.spacing().button_padding)
                    .id(id)
                    .hint_text("Leave empty to not create a folder")
                    .desired_width(ui.available_width());
                let edit = ui.add(edit);
                set_accessible_name(ui, edit.id, "Folder name");
                changed |= edit.changed();
            });
        });
        if changed {
            self.update_output();
        }

        match (&self.album, &self.output) {
            (Some(album), _) if !album.has_cue_sheet() => {
                ui.label("Splitting needs a CUE sheet, which says where the tracks start.");
            }
            (_, Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            (_, Ok(tracks)) => {
                if let Some(first) = tracks.first() {
                    // Only show what follows the folder to save in, so that it fits.
                    let path = self
                        .save_in()
                        .and_then(|dir| first.path.strip_prefix(dir).ok())
                        .unwrap_or(&first.path);
                    row(ui, "First track", |ui| {
                        fill(ui, path.display().to_string().into())
                    });
                }
                if self.existing > 0 && matches!(self.progress, Progress::Idle) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        match self.existing {
                            1 => "1 of these files already exists and will be replaced.".into(),
                            n => format!("{n} of these files already exist and will be replaced."),
                        },
                    );
                }
            }
        }
        if let Progress::Failed(error) = &self.progress {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    /// Show the version on the left, and the button to split on the right.
    fn show_footer(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let mut start = false;
        ui.horizontal(|ui| {
            ui.set_min_height(big_button_size(ui).y);
            ui.weak(concat!("v", env!("CARGO_PKG_VERSION")));
            if self.album.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    start = self.show_progress(ui, action);
                });
            }
        });
        if start {
            self.start();
            ui.ctx().request_repaint();
        }
    }

    /// Show the button to split, or how that's going. Returns whether to start.
    fn show_progress(&self, ui: &mut Ui, action: &mut Option<Action>) -> bool {
        match &self.progress {
            Progress::Splitting(split) => {
                let done = split.done();
                ui.add(
                    egui::ProgressBar::new(done as f32 / split.total.max(1) as f32)
                        .desired_height(big_button_size(ui).y)
                        .text(format!("{done} of {} tracks", split.total)),
                );
                false
            }
            Progress::Done { tracks, folder } => {
                let button = egui::Button::new("Open folder").min_size(big_button_size(ui));
                if ui.add(button).clicked() {
                    *action = Some(Action::OpenFolder(folder.clone()));
                }
                ui.label(match tracks {
                    1 => "Done, 1 track saved.".into(),
                    n => format!("Done, {n} tracks saved."),
                });
                false
            }
            Progress::Idle | Progress::Failed(_) => {
                let button = egui::Button::new(RichText::new("Split").strong())
                    .min_size(big_button_size(ui))
                    .fill(ui.visuals().selection.bg_fill);
                let can_split = self.output.as_ref().is_ok_and(|tracks| !tracks.is_empty());
                ui.add_enabled(can_split, button).clicked()
            }
        }
    }

    fn show_settings_button(&mut self, ui: &mut Ui) {
        let height = big_button_size(ui).y;
        let button = egui::Button::new("").min_size(egui::vec2(height, height));
        let button = ui.add(button).on_hover_text("Settings");
        let color = ui.style().interact(&button).text_color();
        draw_cog(ui.painter(), button.rect.center(), 0.24 * height, color);
        set_accessible_name(ui, button.id, "Settings");
        egui::Popup::from_toggle_button_response(&button)
            .align(egui::RectAlign::BOTTOM_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(280.0)
            .gap(6.0)
            .show(|ui| {
                egui::Frame::new()
                    .inner_margin(8.0)
                    .show(ui, |ui| self.settings.show(ui));
            });
    }
}

/// Draw a cog wheel, which egui's fonts don't have.
fn draw_cog(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    const TEETH: u8 = 8;
    painter.circle_stroke(center, 0.62 * radius, (0.42 * radius, color));
    for tooth in 0..TEETH {
        let angle = std::f32::consts::TAU * f32::from(tooth) / f32::from(TEETH);
        let direction = egui::Vec2::angled(angle);
        let ends = [
            center + 0.75 * radius * direction,
            center + 1.2 * radius * direction,
        ];
        painter.line_segment(ends, (0.38 * radius, color));
    }
}

fn text_size(ui: &Ui) -> f32 {
    egui::TextStyle::Body.resolve(ui.style()).size
}

/// Name a widget that has no text of its own, for screen readers.
pub(crate) fn set_accessible_name(ui: &Ui, id: egui::Id, name: &str) {
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(name));
}

fn big_button_size(ui: &Ui) -> egui::Vec2 {
    egui::vec2(9.0 * text_size(ui), ui.spacing().interact_size.y + 8.0)
}

/// Show a label on the left, and other things from right to left next to it.
fn row(ui: &mut Ui, label: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let size = egui::vec2(7.5 * text_size(ui), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(size.x);
            ui.label(label);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), add_contents);
    });
}

/// Show text on the left of the available space, shortened if needed.
fn fill(ui: &mut Ui, text: RichText) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add(egui::Label::new(text).truncate());
    });
}

fn insert_at_cursor(ui: &Ui, id: egui::Id, text: &mut String, new: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let length = text.chars().count();
    let index = state
        .cursor
        .char_range()
        .map_or(length, |range| usize::from(range.primary.index).min(length));
    let byte = text
        .char_indices()
        .nth(index)
        .map_or(text.len(), |(byte, _)| byte);
    text.insert_str(byte, new);
    let cursor = CCursor::new(index + new.chars().count());
    state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
    state.store(ui.ctx(), id);
    ui.ctx().memory_mut(|memory| memory.request_focus(id));
}

fn show_drop_hint(ui: &Ui) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("drop hint"),
    ));
    let rect = ui.ctx().content_rect();
    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(190));
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Drop to open",
        egui::TextStyle::Heading.resolve(ui.style()),
        Color32::WHITE,
    );
}

fn duration(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
