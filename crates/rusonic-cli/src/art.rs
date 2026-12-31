//! `rusonic-cli art`: lists, checks and previews the pixel art. Like `mcp`,
//! it needs no server, no password and no sound.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rusonic_cli_art::{Kind, Stage};
use rusonic_cli_domain::{Lang, Text, art_check_ok, art_problems, no_such_art};
use clap::Subcommand;

use crate::error::{Result, bail};

/// Size in terminal cells of the `preview` picture.
const PREVIEW_SIZE: (u16, u16) = (80, 24);

/// What `art` does.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// List the characters and scenes, built-in and your own.
    List,
    /// Check the PNG files and their data in a folder.
    Check {
        /// Folder with `sprites/` and `scenes/` [default: your art folder].
        folder: Option<PathBuf>,
    },
    /// Draw the first frame of a character or scene in this terminal.
    Preview {
        /// Name of the character or scene, as `list` shows it.
        name: String,
    },
}

/// Runs `action`. `personal` is the art folder of the user. A check with
/// problems is an error, so the exit code is not zero.
pub(crate) fn run(
    action: &Action,
    personal: Option<PathBuf>,
    lang: Lang,
    out: &mut impl Write,
) -> Result<()> {
    match action {
        Action::List => list(personal.as_deref(), lang, out)?,
        Action::Check { folder } => check(folder.clone().or(personal), lang, out)?,
        Action::Preview { name } => preview(name, personal.as_deref(), lang, out)?,
    }
    Ok(())
}

fn list(personal: Option<&Path>, lang: Lang, out: &mut impl Write) -> io::Result<()> {
    let (stage, warnings) = Stage::load(personal, lang);
    for (kind, title) in [
        (Kind::Character, Text::ArtCharacters),
        (Kind::Scene, Text::ArtScenes),
    ] {
        writeln!(out, "{}", title.get(lang))?;
        for entry in stage.entries().iter().filter(|e| e.kind == kind) {
            let origin = if entry.personal {
                Text::Personal
            } else {
                Text::BuiltIn
            };
            writeln!(
                out,
                "  {}: {} ({})",
                entry.name,
                entry.title,
                origin.get(lang)
            )?;
        }
    }
    warn(&warnings, lang, out)
}

fn check(folder: Option<PathBuf>, lang: Lang, out: &mut impl Write) -> Result<()> {
    let Some(root) = folder else {
        bail!("{}", Text::NoArtFolder.get(lang));
    };
    if !root.is_dir() {
        bail!("{}: {}", root.display(), Text::NoSuchFolder.get(lang));
    }
    let checked = rusonic_cli_art::check(&root, lang);
    warn(&checked.warnings, lang, out)?;
    if !checked.warnings.is_empty() {
        bail!("{}", art_problems(lang, checked.warnings.len()));
    }
    let count = |kind: Kind| checked.entries.iter().filter(|e| e.kind == kind).count();
    let line = art_check_ok(lang, count(Kind::Character), count(Kind::Scene));
    writeln!(out, "{line}")?;
    Ok(())
}

fn preview(name: &str, personal: Option<&Path>, lang: Lang, out: &mut impl Write) -> Result<()> {
    let (mut stage, warnings) = Stage::load(personal, lang);
    let Some(picture) = rusonic_cli_art::preview(&mut stage, name, PREVIEW_SIZE) else {
        bail!("{}", no_such_art(lang, name));
    };
    warn(&warnings, lang, out)?;
    write!(out, "{picture}")?;
    Ok(())
}

/// One line per problem, before the result.
fn warn(warnings: &[String], lang: Lang, out: &mut impl Write) -> io::Result<()> {
    for warning in warnings {
        writeln!(out, "{}: {warning}", Text::Warning.get(lang))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
