//! A short text that tells whether a slot still has what it had. An edit made elsewhere keeps the one of the version it
//! began from, so that a newer version on the pedal is noticed.

use std::fmt::Write as _;

use sha1::{Digest, Sha1};

/// Of a slot's name and the preset in it, if there is one. Any other name or preset gives another one.
///
/// Phones keep it, so the same slot has to give the same one in later versions of this program too.
pub fn fingerprint(name: &str, preset: Option<&[u8]>) -> String {
    let mut hash = Sha1::new();
    // The length says where the name ends. An empty document is not the same as none.
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name);
    hash.update([u8::from(preset.is_some())]);
    hash.update(preset.unwrap_or_default());
    let mut text = String::new();
    for byte in hash.finalize() {
        let _ = write!(text, "{byte:02x}"); // writing to a text cannot fail
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_name_or_preset_has_another_one() {
        let all = [
            fingerprint("New Preset", None),
            fingerprint("New Preset", Some(b"")),
            fingerprint("New Preset", Some(b"a")),
            fingerprint("New Preseta", None),
            fingerprint("New Preseta", Some(b"")),
            fingerprint("New Prese", Some(b"ta")),
            fingerprint("", None),
        ];
        for (place, one) in all.iter().enumerate() {
            assert!(!all[..place].contains(one), "number {place}");
        }
        assert_eq!(all[2], fingerprint("New Preset", Some(b"a")));
    }

    #[test]
    fn it_stays_the_same_in_later_versions() {
        let kept = "1fa9ae994a1a7720dd3e816e83ec10af5c4b9a2c";
        assert_eq!(fingerprint("Lead", Some(b"its sound")), kept);
    }
}
