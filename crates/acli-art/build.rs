//! Lists the built-in art so that it is embedded in the binary.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let rel = format!("{rel}/{name}");
        if path.is_dir() {
            walk(&path, &rel, out)?;
        } else if name.ends_with(".png") || name.ends_with(".toml") {
            out.push((rel, path));
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../assets");
    let mut files = Vec::new();
    for folder in ["sprites", "scenes"] {
        let dir = assets.join(folder);
        println!("cargo:rerun-if-changed={}", dir.display());
        walk(&dir, folder, &mut files)?;
    }
    files.sort();
    let mut code = String::from("pub(crate) static BUILTIN: &[(&str, &[u8])] = &[\n");
    for (rel, path) in files {
        let path = path.canonicalize()?;
        let path = path.to_str().ok_or("asset path is not UTF-8")?;
        writeln!(code, "    ({rel:?}, include_bytes!({path:?})),")?;
    }
    code.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR")?).join("builtin.rs"), code)?;
    Ok(())
}
