use crate::language::texts;
use eframe::egui::{Color32, Context, Theme, ThemePreference, Visuals};
use std::str::FromStr;

/// Whether the window is light or dark, or follows the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::System => texts().appearance_system,
            Self::Light => texts().appearance_light,
            Self::Dark => texts().appearance_dark,
        }
    }

    pub fn current(context: &Context) -> Self {
        match context.options(|options| options.theme_preference) {
            ThemePreference::System => Self::System,
            ThemePreference::Light => Self::Light,
            ThemePreference::Dark => Self::Dark,
        }
    }

    pub fn select(self, context: &Context) {
        context.set_theme(match self {
            Self::System => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            Self::Dark => ThemePreference::Dark,
        });
    }

    /// Tunes both themes, so that switching between them keeps every text readable.
    pub fn tune_themes(context: &Context) {
        context.style_mut_of(Theme::Dark, |style| {
            ThemeColors::DARK.apply(&mut style.visuals)
        });
        context.style_mut_of(Theme::Light, |style| {
            ThemeColors::LIGHT.apply(&mut style.visuals)
        });
    }
}

impl FromStr for Appearance {
    type Err = ();

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|appearance| appearance.code() == code)
            .ok_or(())
    }
}

/// The colours a theme changes from egui's: an accent that carries white text and stands out
/// as a bar or ring, and links, warnings and errors readable as text on the background.
struct ThemeColors {
    accent: Color32,
    on_accent: Option<Color32>,
    link: Option<Color32>,
    warning: Option<Color32>,
    error: Option<Color32>,
}

impl ThemeColors {
    const DARK: Self = Self {
        accent: Color32::from_rgb(38, 110, 172),
        on_accent: None,
        link: None,
        warning: None,
        error: None,
    };
    const LIGHT: Self = Self {
        accent: Color32::from_rgb(30, 115, 190),
        on_accent: Some(Color32::WHITE),
        link: Some(Color32::from_rgb(0, 95, 170)),
        warning: Some(Color32::from_rgb(175, 75, 0)),
        error: Some(Color32::from_rgb(190, 20, 20)),
    };

    fn apply(&self, visuals: &mut Visuals) {
        visuals.selection.bg_fill = self.accent;
        if let Some(on_accent) = self.on_accent {
            visuals.selection.stroke.color = on_accent;
        }
        if let Some(link) = self.link {
            visuals.hyperlink_color = link;
        }
        if let Some(warning) = self.warning {
            visuals.warn_fg_color = warning;
        }
        if let Some(error) = self.error {
            visuals.error_fg_color = error;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_appearance_is_read_back_from_its_code() {
        for appearance in Appearance::ALL {
            assert_eq!(appearance.code().parse(), Ok(appearance));
        }
        assert!("sepia".parse::<Appearance>().is_err());
    }
}
