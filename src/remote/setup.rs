//! What makes the Pi this Pi: the few files outside the server's own folder that its installer wrote.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{Version, version_of};

/// Where they are held on their way to S3, in the server's own folder.
pub(super) const HELD: &str = "remote-storage.setup";
/// What their names there begin with. Nothing that is kept in the server's own folder does.
const START: &str = "system/";
/// The files, by their place on the computer. Not among them, as they are secret: the keys for Amazon, the
/// certificate, who may be administrator, and the Wi-Fi with its password.
const FILES: [&str; 9] = [
    "etc/NetworkManager/dnsmasq-shared.d/firewalker.conf",
    "etc/firewalker.conf",
    "etc/nginx/conf.d/firewalker.conf",
    "etc/nginx/firewalker-app.conf",
    "etc/systemd/system/certbot.service.d/firewalker.conf",
    "etc/systemd/system/firewalker-wifi.service",
    "etc/systemd/system/firewalker.service",
    "etc/systemd/system/firewalker.service.d/ports.conf",
    "etc/udev/rules.d/70-firewalker.rules",
];
/// Far more than any of them has, in bytes.
const LARGEST: u64 = 64 * 1024;

/// Those that are on this computer. `system` is where its own files begin.
pub(super) fn files(system: &Path) -> Vec<(String, Version)> {
    let found = FILES.iter().filter_map(|name| {
        let path = system.join(name);
        // Not where a link leads.
        let about = fs::symlink_metadata(&path).ok()?;
        let is_fine = about.is_file() && about.len() <= LARGEST && without_secret(&path).is_some();
        is_fine.then(|| (format!("{START}{name}"), version_of(&about)))
    });
    found.collect()
}

/// Which of the files are there and not copied, by their place on the computer: first those with a key or a
/// password in them, and then those that cannot be read or are far too large.
pub(super) fn left_out(system: &Path) -> [Vec<String>; 2] {
    let (mut secret, mut unread) = (vec![], vec![]);
    for name in FILES {
        let path = system.join(name);
        let about = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            about => about.ok(),
        };
        let is_fine = about.is_some_and(|about| about.is_file() && about.len() <= LARGEST);
        let text = is_fine.then(|| fs::read_to_string(&path).ok()).flatten();
        match text {
            Some(text) if is_secret(&text) => secret.push(format!("/{name}")),
            Some(_) => {}
            None => unread.push(format!("/{name}")),
        }
    }
    [secret, unread]
}

/// What is in it, unless somebody wrote a key or a password there, or it cannot be read.
fn without_secret(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    (!is_secret(&text)).then_some(text)
}

/// Whether there seems to be a key or a password in it.
fn is_secret(text: &str) -> bool {
    let small = text.to_ascii_lowercase();
    let words = [
        "secret",
        "password",
        "passphrase",
        "psk=",
        "access_key",
        "private key",
    ];
    words.iter().any(|word| small.contains(word))
}

/// Hold copies of those among these files, and leave out what has a secret by now. What is sent is what was
/// looked at, whatever somebody writes meanwhile.
pub(super) fn hold(
    home: &Path,
    system: &Path,
    files: Vec<(String, Version)>,
) -> std::io::Result<Vec<(String, Version)>> {
    let mut fine = vec![];
    for (name, version) in files {
        if let Some(own) = name.strip_prefix(START) {
            let Some(text) = without_secret(&system.join(own)) else {
                continue;
            };
            let copy = place(home, &name);
            fs::create_dir_all(copy.parent().expect("it is in a folder"))?;
            fs::write(copy, text)?;
        }
        fine.push((name, version));
    }
    Ok(fine)
}

/// Where the file with this name is in the server's own folder.
pub(super) fn place(home: &Path, name: &str) -> PathBuf {
    match name.strip_prefix(START) {
        Some(name) => home.join(HELD).join(name),
        None => home.join(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_that_comes_late_is_not_sent() {
        let folder = std::env::temp_dir().join(format!("firewalker-held-{}", std::process::id()));
        fs::create_dir_all(folder.join("etc")).unwrap();
        let conf = folder.join("etc/firewalker.conf");
        fs::write(&conf, "OPTIONS=one").unwrap();
        let found = files(&folder);
        assert_eq!(found.len(), 1);
        let held = hold(&folder, &folder, found.clone()).unwrap();
        // What is held stays as it was looked at.
        fs::write(&conf, "PASSWORD=late").unwrap();
        let sent = fs::read_to_string(place(&folder, &held[0].0)).unwrap();
        assert_eq!(sent, "OPTIONS=one");
        assert_eq!(hold(&folder, &folder, found).unwrap(), []);
        fs::remove_dir_all(folder).unwrap();
    }
}
