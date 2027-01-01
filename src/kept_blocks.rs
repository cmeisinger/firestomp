//! Amps and effects that somebody kept with their knobs, to put them in any preset. Kept here instead of on a phone, so
//! that every phone has the same ones.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::keeping::{keep, or_put_aside, read_kept};

/// The file with them.
pub const BLOCKS: &str = "blocks.json";
/// The most characters its name can have.
const LONGEST: usize = 40;
/// How many can be kept. Every phone is sent all of them.
const MOST: usize = 200;
/// No block has nearly as many controls.
const MOST_KNOBS: usize = 100;
/// The most bytes one can have as JSON. What a phone sends is smaller, but a file can have anything.
const LARGEST: usize = 8192;

/// A control, and where it is to stand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Knob {
    pub id: u32,
    /// What it is called, as another firmware could count them in another way.
    pub name: String,
    pub value: f32,
    /// It belongs to the cab that shares the block.
    #[serde(default)]
    pub on_cab: bool,
}

/// A block, by the names that the pedal has for what is in it. Which numbers belong to
/// those is looked up when it is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptBlock {
    pub name: String,
    pub gear: String,
    pub category: String,
    /// The cab that shares its block, by Line 6's id, as several can have the same name.
    #[serde(default)]
    pub cab: Option<String>,
    pub knobs: Vec<Knob>,
}

impl KeptBlock {
    /// Whether it makes sense. It may come from a file that somebody changed.
    fn check(&self) -> Result<(), String> {
        let is_long = |text: &str| text.chars().count() > LONGEST;
        if self.name.trim().is_empty() || is_long(&self.name) {
            return Err(format!("A name has 1 to {LONGEST} characters."));
        }
        let texts = [&self.gear, &self.category].into_iter();
        let mut texts = texts
            .chain(&self.cab)
            .chain(self.knobs.iter().map(|k| &k.name));
        if texts.any(|text| text.len() > 200)
            || self.knobs.len() > MOST_KNOBS
            || self.knobs.iter().any(|knob| !knob.value.is_finite())
            || serde_json::to_vec(self).map_or(true, |json| json.len() > LARGEST)
        {
            return Err("That block cannot be kept.".into());
        }
        Ok(())
    }
}

/// A handle to the kept blocks, which every phone shares.
#[derive(Clone)]
pub struct KeptBlocks {
    inner: Arc<Inner>,
    /// Always all of them as they are now, ready to send.
    pub news: watch::Receiver<Arc<str>>,
}

struct Inner {
    /// `None` keeps them only until the program ends.
    file: Option<PathBuf>,
    blocks: Mutex<Vec<KeptBlock>>,
    send: watch::Sender<Arc<str>>,
}

impl KeptBlocks {
    /// Read them from a file, if it is there. `None` keeps none.
    pub fn load(file: Option<PathBuf>) -> Self {
        let read = file
            .as_ref()
            .and_then(|file| or_put_aside(file, read_kept(file)));
        let blocks: Vec<KeptBlock> = read.unwrap_or_default();
        let (send, news) = watch::channel(message(&blocks));
        Self {
            inner: Arc::new(Inner {
                file,
                blocks: Mutex::new(blocks),
                send,
            }),
            news,
        }
    }

    /// Keep one more. Every name is there only once, as that is how people tell them apart.
    pub fn keep(&self, mut block: KeptBlock) -> Result<(), String> {
        block.name = block.name.trim().into();
        block.check()?;
        self.change(|wanted| {
            if wanted.iter().any(|b| b.name == block.name) {
                return Err(format!(
                    "There is already a kept block called {}. Choose another name.",
                    block.name
                ));
            }
            if wanted.len() >= MOST {
                return Err(format!(
                    "There is room for {MOST} kept blocks, and all of it is used. Delete one first."
                ));
            }
            wanted.push(block);
            Ok(())
        })?;
        Ok(())
    }

    /// Delete the one of this name.
    pub fn forget(&self, name: &str) -> Result<(), String> {
        self.change(|wanted| {
            wanted.retain(|b| b.name != name);
            Ok(())
        })?;
        Ok(())
    }

    /// Take these too, but for those with a name that is here. Says whether there was one.
    pub fn add(&self, more: Vec<KeptBlock>) -> Result<bool, String> {
        self.change(|wanted| {
            for block in more {
                let is_new = wanted.iter().all(|b| b.name != block.name);
                if is_new && wanted.len() < MOST && block.check().is_ok() {
                    wanted.push(block);
                }
            }
            Ok(())
        })
    }

    /// Change them, and tell every phone. Says whether that made a difference.
    fn change(
        &self,
        change: impl FnOnce(&mut Vec<KeptBlock>) -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut current = self.inner.blocks.lock().expect("nothing panics with it");
        let mut wanted = current.clone();
        change(&mut wanted)?;
        if *current == wanted {
            return Ok(false);
        }
        if let Some(file) = &self.inner.file {
            keep(file, &wanted).map_err(|e| format!("The kept blocks could not be stored: {e}"))?;
        }
        self.inner.send.send_replace(message(&wanted));
        *current = wanted;
        Ok(true)
    }
}

/// What the phones are sent.
fn message(blocks: &[KeptBlock]) -> Arc<str> {
    serde_json::json!({ "type": "kept_blocks", "blocks": blocks })
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(name: &str) -> KeptBlock {
        let knob = Knob {
            id: 1,
            name: "Drive".into(),
            value: 0.7,
            on_cab: false,
        };
        KeptBlock {
            name: name.into(),
            gear: "Brit Plexi".into(),
            category: "amp".into(),
            cab: None,
            knobs: vec![knob],
        }
    }

    #[test]
    fn blocks_are_kept_by_name() {
        let file = std::env::temp_dir().join(format!("firewalker-blocks-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let blocks = KeptBlocks::load(Some(file.clone()));
        blocks.keep(block(" Lead ")).unwrap();
        blocks.keep(block("Clean")).unwrap();
        assert!(blocks.keep(block("Lead")).unwrap_err().contains("already"));
        blocks.forget("Clean").unwrap();
        // What comes back from S3 replaces nothing.
        let mut other = block("Lead");
        other.gear = "Other".into();
        assert!(!blocks.add(vec![other]).unwrap());
        assert!(blocks.add(vec![block("Clean")]).unwrap());
        let again = KeptBlocks::load(Some(file.clone()));
        assert_eq!(*again.news.borrow(), *blocks.news.borrow());
        let kept = again.inner.blocks.lock().unwrap().clone();
        assert_eq!(kept, [block("Lead"), block("Clean")]);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn nonsense_is_not_kept() {
        let blocks = KeptBlocks::load(None);
        let mut endless = block("Lead");
        endless.knobs[0].value = f32::NAN;
        let mut many = block("Lead");
        many.knobs = vec![many.knobs[0].clone(); MOST_KNOBS + 1];
        let mut large = block("Lead");
        large.knobs[0].name = "\u{1}".repeat(200);
        large.knobs = vec![large.knobs[0].clone(); MOST_KNOBS];
        for bad in [block("  "), block(&"x".repeat(41)), endless, many, large] {
            assert!(blocks.keep(bad.clone()).is_err());
            assert!(!blocks.add(vec![bad]).unwrap());
        }
        blocks
            .add((0..=MOST).map(|i| block(&i.to_string())).collect())
            .unwrap();
        assert_eq!(blocks.inner.blocks.lock().unwrap().len(), MOST);
        assert!(blocks.keep(block("One more")).is_err());
    }
}
