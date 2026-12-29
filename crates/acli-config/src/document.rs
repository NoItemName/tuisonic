//! Edits `config.toml` in place, keeping the user's comments and format.

use std::fs;
use std::io;
use std::path::Path;

use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

use crate::config::write_atomic;
use crate::error::ConfigError;

/// Applies `edit` to the file at `path` and writes it back atomically. A
/// missing file starts empty, and an unreadable one is left untouched.
pub(crate) fn update(path: &Path, edit: impl FnOnce(&mut DocumentMut)) -> Result<(), ConfigError> {
    let dir = path.parent().ok_or(ConfigError::NoConfigDir)?;
    fs::create_dir_all(dir).map_err(|source| ConfigError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    // A symbolic link must survive: the file it points to is the one replaced.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = match fs::read_to_string(&target) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut document: DocumentMut = text.parse().map_err(|source| ConfigError::Syntax {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    edit(&mut document);
    write_atomic(&target, document.to_string().as_bytes())
}

/// The table called `name`, added at the end when there is none.
pub(crate) fn table<'a>(
    document: &'a mut DocumentMut,
    name: &str,
) -> Option<&'a mut dyn TableLike> {
    if document.get(name).and_then(Item::as_table_like).is_none() {
        let mut table = Table::new();
        // Comments at the end of the file stay above the new table.
        let trailing = document.trailing().as_str().unwrap_or_default();
        if !trailing.is_empty() {
            let newline = if trailing.ends_with('\n') { "" } else { "\n" };
            table
                .decor_mut()
                .set_prefix(format!("{trailing}{newline}\n"));
            document.set_trailing("");
        }
        document.insert(name, Item::Table(table));
    }
    document.get_mut(name).and_then(Item::as_table_like_mut)
}

/// Sets or removes `key`. An unchanged value keeps the way it was written,
/// and a changed one keeps the comment beside it.
pub(crate) fn set(table: &mut dyn TableLike, key: &str, value: Option<Value>) {
    let Some(mut value) = value else {
        table.remove(key);
        return;
    };
    let Some(item) = table.get_mut(key) else {
        table.insert(key, Item::Value(value));
        return;
    };
    if let Some(old) = item.as_value() {
        if same(old, &value) {
            return;
        }
        *value.decor_mut() = old.decor().clone();
    }
    *item = Item::Value(value);
}

/// Whether two values mean the same, however they are written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        }
        _ => false,
    }
}
