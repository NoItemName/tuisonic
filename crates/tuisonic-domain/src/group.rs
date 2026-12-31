//! Folders grouped by their primary artist, so that the collaborations and
//! case variants of one name sit together under one row.

use crate::{Folder, Group};

/// Text that ends the primary artist of a folder name, in lowercase.
const SEPARATORS: [&str; 9] = [
    " & ", " feat. ", " feat ", " ft. ", " ft ", ", ", " x ", " vs. ", " vs ",
];

/// The primary artist of a folder name: what comes before the first separator,
/// such as " & " or " feat. ", whatever the case. The whole name when that
/// part is empty. " and " is not a separator, since band names contain it.
pub fn primary_artist(name: &str) -> &str {
    // Lowercasing ASCII keeps every byte offset, so the cut is valid in `name`.
    let lower = name.to_ascii_lowercase();
    let cut = SEPARATORS
        .iter()
        .filter_map(|separator| lower.find(separator))
        .min()
        .unwrap_or(name.len());
    let head = name[..cut].trim();
    if head.is_empty() { name } else { head }
}

/// The key that folders of one primary artist share, compared case-insensitively.
fn key(name: &str) -> String {
    primary_artist(name).to_lowercase()
}

/// Sorts folders by primary artist, then by name, then by id. Folders of one
/// artist are contiguous, and case variants of one name are adjacent.
pub fn sort_folders(folders: &mut [Folder]) {
    folders.sort_by_cached_key(|f| (key(&f.name), f.name.to_lowercase(), f.id.clone()));
}

/// The groups of sorted folders: one per run of two or more folders with the
/// same primary artist. Singletons form no group.
pub fn groups(folders: &[Folder]) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut first = 0;
    for run in folders.chunk_by(|a, b| key(&a.name) == key(&b.name)) {
        if run.len() >= 2 {
            groups.push(Group {
                first,
                len: run.len(),
                artist: primary_artist(&run[0].name).to_owned(),
            });
        }
        first += run.len();
    }
    groups
}

#[cfg(test)]
mod tests;
