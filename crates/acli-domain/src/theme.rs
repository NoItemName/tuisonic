//! A colour theme as plain data, whatever draws it.

/// The colours of a theme read from a file, as red, green and blue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeSpec {
    /// Name shown in the settings and written in the configuration.
    pub name: String,
    /// Background of the whole screen and of popups.
    pub bg: [u8; 3],
    /// Background of panels, the selected row and borders at rest.
    pub panel: [u8; 3],
    /// Main text.
    pub fg: [u8; 3],
    /// Secondary text and inactive controls.
    pub dim: [u8; 3],
    /// Error messages.
    pub error: [u8; 3],
    /// Accent used when there is no cover colour to take.
    pub accent: [u8; 3],
}
