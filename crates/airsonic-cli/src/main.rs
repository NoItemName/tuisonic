//! Entry point of the `airsonic-cli` binary.

use clap::Parser;

/// Terminal music client for Subsonic-compatible servers.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
    println!("The interface is not implemented yet.");
}
