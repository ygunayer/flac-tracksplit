//! Settings for how the app looks.

use eframe::egui::{
    self, Align, Color32, FontFamily, FontId, Layout, TextStyle, ThemePreference, Ui, vec2,
};

const APPEARANCES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "System"),
    (ThemePreference::Light, "Light"),
    (ThemePreference::Dark, "Dark"),
];
const SPACINGS: [(u8, &str); 3] = [(4, "Less"), (8, "Default"), (12, "More")];
const TEXT_SIZES: [(u8, &str); 3] = [(12, "Small"), (14, "Medium"), (16, "Large")];

/// How the app looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    appearance: ThemePreference,
    spacing: u8,
    text_size: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: ThemePreference::System,
            spacing: 8,
            text_size: 14,
        }
    }
}

impl Settings {
    /// Restore settings from what [Self::save] returned. Anything invalid gets its default value.
    pub fn load(saved: &str) -> Self {
        let mut settings = Self::default();
        let mut parts = saved.split(' ');
        let mut next = || parts.next().unwrap_or_default();
        let appearance = next();
        if let Some((value, _)) = APPEARANCES.iter().find(|(_, name)| *name == appearance) {
            settings.appearance = *value;
        }
        for (setting, levels) in [
            (&mut settings.spacing, SPACINGS),
            (&mut settings.text_size, TEXT_SIZES),
        ] {
            let name = next();
            if let Some((value, _)) = levels.iter().find(|(_, level)| *level == name) {
                *setting = *value;
            }
        }
        settings
    }

    /// Get the settings as text.
    pub fn save(&self) -> String {
        fn name<T: PartialEq>(value: T, names: [(T, &'static str); 3]) -> &'static str {
            let mut names = names.into_iter();
            names.find(|(v, _)| *v == value).map_or("", |(_, n)| n)
        }
        [
            name(self.appearance, APPEARANCES),
            name(self.spacing, SPACINGS),
            name(self.text_size, TEXT_SIZES),
        ]
        .join(" ")
    }

    /// Make the app look like this from the next frame on.
    pub fn apply(&self, ctx: &egui::Context) {
        let (spacing, text_size) = (f32::from(self.spacing), f32::from(self.text_size));
        ctx.set_theme(self.appearance);
        ctx.all_styles_mut(|style| {
            style.text_styles = [
                (TextStyle::Heading, FontId::proportional(text_size * 1.5)),
                (TextStyle::Body, FontId::proportional(text_size)),
                (TextStyle::Button, FontId::proportional(text_size)),
                (TextStyle::Small, FontId::proportional(text_size - 1.0)),
                (
                    TextStyle::Monospace,
                    FontId::new(text_size - 1.0, FontFamily::Monospace),
                ),
            ]
            .into();
            style.spacing.item_spacing = vec2(spacing, spacing);
            style.spacing.button_padding = vec2(spacing + 2.0, spacing / 2.0);
            style.spacing.interact_size.y = text_size + spacing + 4.0;
            style.spacing.combo_width = text_size * 12.0;
            // The default text colors have little contrast.
            style.visuals.widgets.noninteractive.fg_stroke.color = match style.visuals.dark_mode {
                true => Color32::from_gray(215),
                false => Color32::from_gray(35),
            };
        });
        ctx.request_repaint();
    }

    /// Show the content of the settings menu.
    pub(crate) fn show(&mut self, ui: &mut Ui) {
        let before = *self;
        ui.strong("Appearance");
        ui.columns(3, |columns| {
            for (ui, (value, name)) in columns.iter_mut().zip(APPEARANCES) {
                ui.vertical_centered_justified(|ui| {
                    ui.selectable_value(&mut self.appearance, value, name);
                });
            }
        });
        level_slider(ui, "Spacing", &mut self.spacing, SPACINGS);
        level_slider(ui, "Text Size", &mut self.text_size, TEXT_SIZES);
        if *self != before {
            self.apply(ui.ctx());
        }
    }
}

/// Show a slider that has three levels, with their names below it.
fn level_slider(ui: &mut Ui, name: &str, value: &mut u8, levels: [(u8, &str); 3]) {
    ui.add_space(ui.spacing().item_spacing.y);
    ui.strong(name);
    let position = levels.iter().position(|(level, _)| level == value);
    let mut position = position.unwrap_or(1);
    ui.spacing_mut().slider_width = ui.available_width();
    let slider = ui.add(egui::Slider::new(&mut position, 0..=2).show_value(false));
    crate::app::set_accessible_name(ui, slider.id, name);
    *value = levels[position].0;
    ui.columns(3, |columns| {
        let layouts = [
            Layout::top_down(Align::Min),
            Layout::top_down(Align::Center),
            Layout::top_down(Align::Max),
        ];
        for ((ui, layout), (_, name)) in columns.iter_mut().zip(layouts).zip(levels) {
            ui.with_layout(layout, |ui| ui.label(name));
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn save_and_load() {
        let settings = Settings {
            appearance: ThemePreference::Dark,
            spacing: 12,
            text_size: 12,
        };
        assert_eq!(settings.save(), "Dark More Small");
        assert_eq!(Settings::load(&settings.save()), settings);
        for invalid in ["", "x", "Pink Big 7 8"] {
            assert_eq!(Settings::load(invalid), Settings::default());
        }
    }
}
