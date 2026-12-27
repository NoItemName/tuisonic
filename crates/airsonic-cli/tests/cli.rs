//! Integration tests for the `airsonic-cli` binary.

use std::error::Error;
use std::process::Command;

#[test]
fn version_flag_prints_package_version() -> Result<(), Box<dyn Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_airsonic-cli"))
        .arg("--version")
        .output()?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert_eq!(
        stdout.trim(),
        format!("airsonic-cli {}", env!("CARGO_PKG_VERSION"))
    );
    Ok(())
}
