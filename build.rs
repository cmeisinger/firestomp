//! Notes which commit this was built from, for the start page.

use std::process::Command;

fn main() {
    // The log gets a line for every commit, switch and merge.
    println!("cargo:rerun-if-changed=.git/logs/HEAD");
    println!("cargo:rerun-if-changed=build.rs");
    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map_or("unknown".into(), |text| text.trim().to_string());
    println!("cargo:rustc-env=FIREWALKER_BUILD={commit}");
}
