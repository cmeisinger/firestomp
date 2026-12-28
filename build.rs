//! Notes which commit this was built from, and puts the app's script together, with the version in it.
//! The start page shows both.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::{env, fs};

/// The files that make up the app's script, and `order.txt`, which says in which order.
const SCRIPT: &str = "web/app";

fn main() {
    // The log gets a line for every commit, switch and merge.
    println!("cargo:rerun-if-changed=.git/logs/HEAD");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let commit = Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map_or("unknown".into(), |text| text.trim().to_string());
    println!("cargo:rustc-env=FIREWALKER_BUILD={commit}");
    println!("cargo:rerun-if-changed={SCRIPT}");
    let folder = env::var("OUT_DIR").expect("cargo gives a folder");
    fs::write(Path::new(&folder).join("app.js"), script()).expect("the script can be written");
}

/// All of the app's script as one file, so that a phone has only one to fetch. It begins with the
/// version from `Cargo.toml`.
fn script() -> String {
    let folder = Path::new(SCRIPT);
    let read = |name: &str| {
        fs::read_to_string(folder.join(name))
            .unwrap_or_else(|error| panic!("{SCRIPT}/{name}: {error}"))
    };
    let order = read("order.txt");
    let names: Vec<_> = order.lines().map(|name| format!("{name}.js")).collect();
    let there: BTreeSet<_> = fs::read_dir(folder)
        .expect("the folder is there")
        .map(|entry| entry.expect("it can be read").file_name())
        .filter_map(|name| name.into_string().ok())
        .filter(|name| name.ends_with(".js"))
        .collect();
    assert!(
        names.len() == there.len() && names.iter().all(|name| there.contains(name)),
        "{SCRIPT}/order.txt has to name each file there once"
    );
    let version = env::var("CARGO_PKG_VERSION").expect("cargo gives the version");
    let parts: String = names.iter().map(|name| read(name)).collect();
    format!("const VERSION = \"{version}\"; // of this page, from build.rs\n{parts}")
}
