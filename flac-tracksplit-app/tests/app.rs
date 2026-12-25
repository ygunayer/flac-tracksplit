//! Uses the app through its (invisible) user interface.

#[path = "../../flac-tracksplit/tests/common/mod.rs"]
mod common;

use common::*;
use eframe::egui;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use flac_tracksplit_app::{Action, App, Settings};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const TAGS: &[(&str, &str)] = &[("ALBUM", "Album"), ("ARTIST", "Artist"), ("DATE", "1999")];

type Window = Harness<'static, (App, Vec<Action>)>;

fn window() -> Window {
    let mut window = Harness::builder()
        .with_size(egui::vec2(720.0, 740.0))
        // Reading a CUE sheet with the wrong encoding results in some.
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, (app, actions): &mut (App, Vec<Action>)| actions.extend(app.show(ui)),
            Default::default(),
        );
    // The harness sets a theme of its own before this.
    Settings::default().apply(&window.ctx);
    window.run();
    window
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn drop_files(window: &mut Window, paths: &[&Path]) {
    for path in paths {
        let file = Arc::new(Dropped(path.to_path_buf()));
        window.input_mut().dropped_files.push(file);
    }
    window.run();
}

fn click(window: &mut Window, label: &str) {
    window.get_by_label(label).click();
    window.run_steps(3);
}

fn sees(window: &Window, text: &str) -> bool {
    window.query_all_by_label_contains(text).next().is_some()
}

#[track_caller]
fn assert_sees(window: &Window, texts: &[&str]) {
    for text in texts {
        assert!(sees(window, text), "{text:?} isn't shown:\n{window:?}");
    }
}

fn can_split(window: &Window) -> bool {
    !window.get_by_label("Split").accesskit_node().is_disabled()
}

/// Wait until splitting has ended, one way or the other.
fn wait(window: &mut Window) {
    let start = Instant::now();
    while window.state().0.is_splitting() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
        window.step();
    }
    window.run();
}

fn folder_field(window: &Window) -> egui_kittest::Node<'_> {
    window.get_by_role_and_label(egui::accesskit::Role::TextInput, "Folder name")
}

fn set_folder(window: &mut Window, folder: &str) {
    let field = folder_field(window);
    field.focus();
    window.run();
    window.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.key_press(egui::Key::Delete);
    window.run();
    if !folder.is_empty() {
        folder_field(window).type_text(folder);
    }
    window.run();
}

#[test]
fn split_with_cue_sheet_next_to_the_file() {
    let dir = test_dir("app_split");
    let flac = dir.join("in.flac");
    write_flac(&flac, TAGS, None);
    fs::write(dir.join("in.cue"), CUE).unwrap();

    let mut window = window();
    assert_sees(&window, &["Drop a FLAC file here"]);
    click(&mut window, "Choose FLAC file…");
    assert_eq!(window.state().1, [Action::ChooseFlac]);

    drop_files(&mut window, &[&flac]);
    assert_sees(
        &window,
        &[
            "in.flac",
            "in.cue",
            "2 tracks",
            "One",
            "Two  –  Guest",
            "01.One.flac",
        ],
    );
    // Tracks are directly below each other:
    let y = |text| window.get_by_label(text).rect().center().y;
    let distance = y("Two  –  Guest") - y("One");
    assert!((20.0..60.0).contains(&distance), "{distance}");
    let preview = Path::new("Artist").join("1999 - Album").join("01.One.flac");
    assert!(window.query_by_label(preview.to_str().unwrap()).is_some());

    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Done, 2 tracks saved."]);
    let album = dir.join("Artist").join("1999 - Album");
    let names: Vec<_> = fs::read_dir(&album)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(blocks(&album.join("01.One.flac")), Vec::from_iter(0..=22));
    let second = album.join("02.Two.flac");
    assert_eq!(blocks(&second), Vec::from_iter(23..BLOCKS));
    assert_eq!(tag(&second, "ARTIST").as_deref(), Some("Guest"));

    click(&mut window, "Open folder");
    assert_eq!(window.state().1.last(), Some(&Action::OpenFolder(album)));

    // Opening it again warns about replacing the files:
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["2 of these files already exist"]);
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Done, 2 tracks saved."]);
}

#[test]
fn find_and_change_the_cue_sheet() {
    let dir = test_dir("app_cue");
    let flac = dir.join("in.flac");
    write_flac(&flac, TAGS, None);
    let mut window = window();
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["Not found.", "Splitting needs a CUE sheet"]);
    assert!(!can_split(&window));

    // A broken one doesn't prevent choosing another one:
    fs::write(dir.join("in.flac.cue"), "TRACK 01 DATA").unwrap();
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["Not found.", "only AUDIO tracks"]);
    assert!(!can_split(&window));

    let other = dir.join("other.CUE");
    fs::write(&other, CUE).unwrap();
    drop_files(&mut window, &[&other]);
    assert_sees(&window, &["other.CUE", "Two"]);
    assert!(!sees(&window, "only AUDIO tracks"));
    assert!(can_split(&window));

    // The embedded one is preferred to one that wasn't chosen:
    fs::write(dir.join("in.flac.cue"), CUE).unwrap();
    write_flac(&flac, TAGS, Some(embedded_cue(&[(1, 0, &[0])])));
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["Embedded in the FLAC file", "1 track"]);
    drop_files(&mut window, &[&other, &flac]);
    assert_sees(&window, &["other.CUE", "2 tracks"]);
}

#[test]
fn drop_the_cue_sheet_first() {
    let dir = test_dir("app_cue_first");
    let (flac, cue) = (dir.join("in.flac"), dir.join("other.cue"));
    write_flac(&flac, TAGS, None);
    fs::write(&cue, CUE).unwrap();
    let mut window = window();
    drop_files(&mut window, &[&cue]);
    assert_sees(&window, &["Now drop the FLAC file here", "other.cue"]);
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["other.cue", "2 tracks"]);
    assert!(can_split(&window));
}

#[test]
fn unusable_files_keep_the_album() {
    let dir = test_dir("app_unusable");
    let (flac, text, fake) = (dir.join("a.flac"), dir.join("a.txt"), dir.join("b.flac"));
    write_flac(&flac, TAGS, Some(embedded_cue(&[(1, 0, &[0])])));
    fs::write(&text, "").unwrap();
    fs::write(&fake, "hello").unwrap();
    let mut window = window();
    for album in [false, true] {
        for (files, error) in [
            (
                &[text.as_path()][..],
                "a.txt is neither a FLAC file nor a CUE sheet",
            ),
            (&[&fake], "Can't read b.flac"),
            (&[&flac, &fake], "one album at a time"),
        ] {
            drop_files(&mut window, files);
            assert_sees(&window, &[error]);
            assert_eq!(sees(&window, "Embedded in the FLAC file"), album);
        }
        drop_files(&mut window, &[&flac]);
        assert!(!sees(&window, "one album at a time"));
    }
}

#[test]
fn folder_name() {
    let dir = test_dir("app_folder");
    let flac = dir.join("in.flac");
    let cue = Some(embedded_cue(&[(1, 0, &[0])]));
    // There's no year:
    write_flac(&flac, &TAGS[..2], cue);
    let mut window = window();
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["Can't fill in {album_year}"]);
    assert!(!can_split(&window));

    set_folder(&mut window, "{nope}");
    assert_sees(&window, &["Unknown placeholder {nope}"]);
    for outside in ["../x", "/x", "x/../../y"] {
        set_folder(&mut window, outside);
        assert_sees(&window, &["can't lead out of the folder"]);
        assert!(!can_split(&window));
    }

    set_folder(&mut window, "My ");
    click(&mut window, "+ Album");
    let field = folder_field(&window);
    assert_eq!(field.value().as_deref(), Some("My {album_name}"));
    let shown = Path::new("My Album").join("01.flac");
    assert_sees(&window, &[&shown.display().to_string()]);

    // The folder to save in isn't a pattern, and stays the same for other albums.
    let save_in = dir.join("{x");
    window.state_mut().0.set_save_in(save_in.clone());
    set_folder(&mut window, "");
    drop_files(&mut window, &[&flac]);
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Done, 1 track saved."]);
    assert_eq!(blocks(&save_in.join("01.flac")).len(), usize::from(BLOCKS));
}

#[test]
fn splitting_fails_cleanly() {
    let dir = test_dir("app_fails");
    let flac = dir.join("01.flac");
    write_flac(&flac, TAGS, Some(embedded_cue(&[(1, 0, &[0])])));
    let original = fs::read(&flac).unwrap();
    let mut window = window();
    drop_files(&mut window, &[&flac]);

    // The track would replace the album:
    set_folder(&mut window, "");
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Can't replace"]);
    assert_eq!(fs::read(&flac).unwrap(), original);

    // There's a file where the folder should be, or the other way around:
    fs::write(dir.join("file"), "").unwrap();
    set_folder(&mut window, "file");
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Can't create the folder"]);
    fs::create_dir_all(dir.join("x/01.flac")).unwrap();
    set_folder(&mut window, "x");
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Can't write"]);
    assert_eq!(fs::read_dir(dir.join("x")).unwrap().count(), 1);

    // It's still possible to try again:
    set_folder(&mut window, "y");
    click(&mut window, "Split");
    wait(&mut window);
    assert_sees(&window, &["Done, 1 track saved."]);
}

#[test]
fn choose_the_encoding() {
    let dir = test_dir("app_encoding");
    let flac = dir.join("in.flac");
    write_flac(&flac, TAGS, None);
    let cue = CUE.replace("One", "Первая песня");
    let cyrillic = flac_tracksplit::Encoding::for_label(b"windows-1251").unwrap();
    let (bytes, ..) = cyrillic.encode(&cue);
    fs::write(dir.join("in.cue"), bytes).unwrap();
    let mut window = window();
    drop_files(&mut window, &[&flac]);
    assert_sees(&window, &["Первая песня"]);
    assert!(!sees(&window, "doesn't use Unicode"));
    window.get_by_label("About the text encoding").hover();
    window.run_steps(60);
    assert_sees(&window, &["doesn't use Unicode"]);
    window.remove_cursor();
    window.run();
    // The menu shows its value rather than a label.
    window.get_by_value("Cyrillic").click();
    window.run();
    click(&mut window, "Greek");
    window.run();
    assert!(!sees(&window, "Первая песня"));
    window.get_by_value("Greek").click();
    window.run();
    click(&mut window, "Cyrillic");
    window.run();
    assert_sees(&window, &["Первая песня"]);
}

#[test]
fn change_the_settings() {
    let mut window = window();
    let size = |window: &Window| {
        let style = window.ctx.global_style();
        (
            egui::TextStyle::Body.resolve(&style).size,
            style.spacing.item_spacing.y,
        )
    };
    let theme = |window: &Window| window.ctx.options(|options| options.theme_preference);
    assert_eq!(size(&window), (14.0, 8.0));
    assert_eq!(theme(&window), egui::ThemePreference::System);
    assert!(!sees(&window, "Appearance"));

    click(&mut window, "Settings");
    let labels = ["System", "Light", "Dark", "Less", "Default", "More"];
    assert_sees(&window, &labels);
    assert_sees(&window, &["Small", "Medium", "Large"]);
    click(&mut window, "Dark");
    assert_eq!(theme(&window), egui::ThemePreference::Dark);

    let slider = |window: &mut Window, name, key| {
        let role = egui::accesskit::Role::Slider;
        window.get_by_role_and_label(role, name).focus();
        window.run();
        window.key_press(key);
        window.run();
    };
    slider(&mut window, "Text Size", egui::Key::ArrowRight);
    assert_eq!(size(&window), (16.0, 8.0));
    slider(&mut window, "Spacing", egui::Key::ArrowLeft);
    assert_eq!(size(&window), (16.0, 4.0));
    assert_eq!(window.state().0.settings().save(), "Dark Less Large");
    // The menu stays open until it's no longer needed:
    assert_sees(&window, &["Appearance"]);
    click(&mut window, "Settings");
    assert!(!sees(&window, "Appearance"));
}

#[test]
fn corners() {
    let dir = test_dir("app_corners");
    let flac = dir.join("in.flac");
    write_flac(&flac, TAGS, Some(embedded_cue(&[(1, 0, &[0])])));
    let mut window = window();
    drop_files(&mut window, &[&flac]);
    let center = |label| window.get_by_label(label).rect().center();
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    for (label, right, bottom) in [
        ("flac-tracksplit", false, false),
        ("Settings", true, false),
        (version, false, true),
        ("Split", true, true),
    ] {
        let position = center(label);
        let (x, y) = (position.x / 720.0, position.y / 740.0);
        assert!(if right { x > 0.85 } else { x < 0.15 }, "{label}: {x}");
        assert!(if bottom { y > 0.9 } else { y < 0.1 }, "{label}: {y}");
    }
}
