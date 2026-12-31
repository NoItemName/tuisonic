//! The colours of the interface, as one value a theme can replace.

use rusonic_cli_domain::ThemeSpec;
use ratatui::style::Color;

/// Every colour the interface draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Theme {
    /// Background of the whole screen and of popups.
    pub(crate) bg: Color,
    /// Background of panels, the selected row and borders at rest.
    pub(crate) panel: Color,
    /// Main text.
    pub(crate) fg: Color,
    /// Secondary text and inactive controls.
    pub(crate) dim: Color,
    /// Error messages.
    pub(crate) error: Color,
    /// Accent used when there is no cover colour to take.
    pub(crate) accent: Color,
}

/// The theme the interface has always had (Catppuccin Mocha).
pub(crate) const MOCHA: Theme = Theme {
    bg: Color::Rgb(17, 17, 27),
    panel: Color::Rgb(49, 50, 68),
    fg: Color::Rgb(205, 214, 244),
    dim: Color::Rgb(127, 132, 156),
    error: Color::Rgb(243, 139, 168),
    accent: Color::Rgb(137, 180, 250),
};

/// A light theme (Catppuccin Latte). Its secondary text is the palette's
/// `subtext0`, which still reads well on the background.
pub(crate) const LATTE: Theme = Theme {
    bg: Color::Rgb(239, 241, 245),
    panel: Color::Rgb(204, 208, 218),
    fg: Color::Rgb(76, 79, 105),
    dim: Color::Rgb(108, 111, 133),
    error: Color::Rgb(210, 15, 57),
    accent: Color::Rgb(30, 102, 245),
};

/// White on black with a yellow accent.
pub(crate) const HIGH_CONTRAST: Theme = Theme {
    bg: Color::Rgb(0, 0, 0),
    panel: Color::Rgb(70, 70, 70),
    fg: Color::Rgb(255, 255, 255),
    dim: Color::Rgb(200, 200, 200),
    error: Color::Rgb(255, 85, 85),
    accent: Color::Rgb(255, 255, 0),
};

/// The themes to choose from, by name; the first one is the default.
pub(crate) struct Themes(Vec<(String, Theme)>);

impl Default for Themes {
    fn default() -> Self {
        let built_in = [
            ("mocha", MOCHA),
            ("latte", LATTE),
            ("high-contrast", HIGH_CONTRAST),
        ];
        Self(built_in.map(|(name, t)| (name.to_owned(), t)).to_vec())
    }
}

impl Themes {
    /// Adds the user's themes; one with a name already there replaces it.
    pub(crate) fn add(&mut self, specs: &[ThemeSpec]) {
        let colour = |[r, g, b]: [u8; 3]| Color::Rgb(r, g, b);
        for spec in specs {
            let theme = Theme {
                bg: colour(spec.bg),
                panel: colour(spec.panel),
                fg: colour(spec.fg),
                dim: colour(spec.dim),
                error: colour(spec.error),
                accent: colour(spec.accent),
            };
            match self.0.iter_mut().find(|(name, _)| *name == spec.name) {
                Some((_, old)) => *old = theme,
                None => self.0.push((spec.name.clone(), theme)),
            }
        }
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.0.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The theme called `name`, or Mocha.
    pub(crate) fn get(&self, name: &str) -> Theme {
        let found = self.0.iter().find(|(n, _)| n == name);
        found.map_or(MOCHA, |(_, theme)| *theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio between two colours.
    fn contrast(a: Color, b: Color) -> f64 {
        let luminance = |colour| {
            let Color::Rgb(r, g, b) = colour else {
                panic!("not RGB: {colour:?}");
            };
            let linear = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (a, b): (f64, f64) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn secondary_text_reads_on_the_new_backgrounds() {
        for theme in [LATTE, HIGH_CONTRAST] {
            assert!(contrast(theme.dim, theme.bg) >= 4.3, "{theme:?}");
            assert!(contrast(theme.fg, theme.panel) >= 4.3, "{theme:?}");
        }
    }

    #[test]
    fn a_user_theme_replaces_a_built_in_or_joins_the_list() {
        let spec = |name: &str| ThemeSpec {
            name: name.into(),
            bg: [1, 2, 3],
            panel: [4, 5, 6],
            fg: [7, 8, 9],
            dim: [10, 11, 12],
            error: [13, 14, 15],
            accent: [16, 17, 18],
        };
        let mut themes = Themes::default();
        themes.add(&[spec("latte"), spec("mía")]);
        assert_eq!(themes.names(), ["mocha", "latte", "high-contrast", "mía"]);
        assert_eq!(themes.get("latte").bg, Color::Rgb(1, 2, 3));
        assert_eq!(themes.get("mía").accent, Color::Rgb(16, 17, 18));
        assert_eq!(themes.get("mocha"), MOCHA);
        assert_eq!(themes.get("no existe"), MOCHA);
    }

    #[test]
    fn the_default_theme_keeps_its_colours() {
        assert_eq!(MOCHA.bg, Color::Rgb(17, 17, 27));
        assert_eq!(MOCHA.accent, Color::Rgb(137, 180, 250));
        assert_ne!(MOCHA.fg, MOCHA.bg);
    }
}
