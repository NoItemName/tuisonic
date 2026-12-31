//! The user's colour themes, one TOML file each under `themes/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusonic_cli_domain::{Lang, ThemeSpec, theme_skipped};

use crate::dirs;

/// A theme file, or the folder of them, that could not be used.
#[derive(Debug)]
pub struct ThemeError {
    path: PathBuf,
    problem: Problem,
}

#[derive(Debug)]
enum Problem {
    Read(io::Error),
    Syntax(Box<toml::de::Error>),
    Missing(&'static str),
    Colour(&'static str),
    EmptyName,
}

impl ThemeError {
    /// The message for the user in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        let es = lang == Lang::Es;
        let why = match &self.problem {
            Problem::Read(error) if es => format!("no se pudo leer: {error}"),
            Problem::Read(error) => format!("could not be read: {error}"),
            Problem::Syntax(error) if es => format!("TOML inválido: {}", error.message()),
            Problem::Syntax(error) => format!("invalid TOML: {}", error.message()),
            Problem::Missing(key) if es => format!("falta la clave `{key}`"),
            Problem::Missing(key) => format!("the key `{key}` is missing"),
            Problem::Colour(key) if es => format!("`{key}` tiene que ser un color \"#rrggbb\""),
            Problem::Colour(key) => format!("`{key}` must be a \"#rrggbb\" colour"),
            Problem::EmptyName if es => "el nombre está vacío".to_owned(),
            Problem::EmptyName => "the name is empty".to_owned(),
        };
        theme_skipped(lang, &self.path.display().to_string(), &why)
    }
}

/// The themes in `<config dir>/rusonic-cli/themes`, in file name order, and
/// what was wrong with the files left out.
pub fn load_themes() -> (Vec<ThemeSpec>, Vec<ThemeError>) {
    dirs::config_dir().map_or_else(Default::default, |dir| load_from(&dir.join("themes")))
}

/// [`load_themes`] from an explicit folder; a missing one holds no themes.
fn load_from(dir: &Path) -> (Vec<ThemeSpec>, Vec<ThemeError>) {
    let mut themes = Vec::new();
    let mut errors = Vec::new();
    let failed = |path: &Path, problem| ThemeError {
        path: path.to_path_buf(),
        problem,
    };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                errors.push(failed(dir, Problem::Read(error)));
            }
            return (themes, errors);
        }
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "toml") && path.is_file())
        .collect();
    files.sort();
    for path in files {
        let theme = fs::read_to_string(&path)
            .map_err(Problem::Read)
            .and_then(|text| parse(&text));
        match theme {
            Ok(theme) => themes.push(theme),
            Err(problem) => errors.push(failed(&path, problem)),
        }
    }
    (themes, errors)
}

fn parse(text: &str) -> Result<ThemeSpec, Problem> {
    let table: toml::Table =
        toml::from_str(text).map_err(|error| Problem::Syntax(Box::new(error)))?;
    let value = |key: &'static str| table.get(key).ok_or(Problem::Missing(key));
    let colour = |key: &'static str| {
        value(key)?
            .as_str()
            .and_then(hex)
            .ok_or(Problem::Colour(key))
    };
    let name = value("name")?.as_str().map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Err(Problem::EmptyName);
    }
    Ok(ThemeSpec {
        name: name.to_owned(),
        bg: colour("bg")?,
        panel: colour("panel")?,
        fg: colour("fg")?,
        dim: colour("dim")?,
        error: colour("error")?,
        accent: colour("accent")?,
    })
}

/// `#rrggbb` as its three parts.
fn hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests;
