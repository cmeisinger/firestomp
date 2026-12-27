//! The file with changes that nobody saved, so that a pedal that is switched off does not take
//! them along.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::log;

/// A preset with changes that are not saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsaved {
    pub device: String,
    pub index: usize,
    pub name: String,
    /// When it was written down, in seconds since 1970.
    pub taken: i64,
    /// How it sounds with the changes.
    pub changed: Bytes,
    /// What its slot had at the time. Only on top of that do the changes make sense.
    pub stored: Option<Bytes>,
}

/// Everything in the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Written {
    /// The changes to what is playing.
    pub now: Option<Unsaved>,
    /// Those from before the pedal was last switched off. Somebody has to say what becomes of them.
    pub earlier: Option<Unsaved>,
}

/// A preset as the pedal has it. The file has it as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        let bytes = STANDARD.decode(text);
        bytes.map(Self).map_err(serde::de::Error::custom)
    }
}

impl Written {
    /// Read the file. Nothing if there is none. A damaged one is moved aside, not written over.
    pub fn read(file: &Path) -> std::io::Result<Self> {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::error(format_args!("{} is damaged: {error}", file.display()));
            let _ = fs::rename(file, file.with_extension("damaged"));
            Self::default()
        }))
    }

    /// Write the file, or remove it if there is nothing to keep. It reaches the disk before it
    /// takes the place of the last one, as this is for when the power goes.
    pub fn write(&self, file: &Path) -> std::io::Result<()> {
        if *self == Self::default() {
            return match fs::remove_file(file) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("new");
        let mut written = fs::File::create(&new)?;
        written.write_all(&serde_json::to_vec(self)?)?;
        written.sync_all()?;
        fs::rename(&new, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_not_written_over() {
        let folder =
            std::env::temp_dir().join(format!("firewalker-unsaved-{}", std::process::id()));
        let file = folder.join("unsaved.json");
        let written = Written {
            now: Some(Unsaved {
                device: crate::xl::NAME.into(),
                index: 3,
                name: "Größe".into(),
                taken: 1,
                changed: Bytes(vec![0, 255, 7]),
                stored: None,
            }),
            earlier: None,
        };
        assert_eq!(Written::read(&file).unwrap(), Written::default());
        written.write(&file).unwrap();
        assert_eq!(Written::read(&file).unwrap(), written);

        fs::write(&file, "{\"now\":{\"dev").unwrap();
        assert_eq!(Written::read(&file).unwrap(), Written::default());
        assert!(folder.join("unsaved.damaged").exists());

        written.write(&file).unwrap();
        Written::default().write(&file).unwrap();
        Written::default().write(&file).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
