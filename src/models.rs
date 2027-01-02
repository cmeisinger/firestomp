//! The real amps, pedals and controls, read from the `line6-data` folder that
//! `src/line6.rs` takes in from the user's own HX Edit. A pretend pedal can do with the small
//! practice set in `sample-data`. Many of its ranges are not the pedal's, so a real one never gets it.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use hx_catalog::{Catalog, Kind};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::device::{Block, Category, Param};
use crate::my_gear::MyGear;
use crate::ways::{Way, Ways};

/// More than what can be set on any model of Line 6's: each control, and each entry of its lists.
const MOST_ENTRIES: f64 = 5000.0;
/// Going through all models and symbols for each entry of the catalog is quick with these many. HX Edit 3.82 has 681
/// models, 833 symbols and 983 entries.
const MOST_MODELS: usize = 3000;
/// The same for the kinds of gear.
const MOST_CATEGORIES: usize = 100;
/// The same for the controls of one of them. The most there are is 43.
const MOST_CONTROLS: usize = 200;
/// The same for a list to choose from. The longest there is has 202 entries.
const LONGEST_LIST: usize = 1000;
/// Longer than any name, entry of a list or way to write a number, in letters.
const LONGEST_TEXT: usize = 200;
/// A number in `%+.1f` or `%03d` says how many letters it takes. Two digits are enough for that.
const MOST_DIGITS: usize = 2;

/// What makes -100 to 100 of a knob from 0 to 1: times the one, and the other added.
const SIDES: (f32, f32) = (200.0, -100.0);

/// Everything known about Line 6's models, and the gear behind them.
pub struct Models {
    dir: PathBuf,
    catalog: Catalog,
    /// Model id to the real gear it is based on.
    gear: HashMap<String, String>,
    /// What each control does, by name. Where that depends on the model or its
    /// type, those go in front: `Simple Delay: Scale` or `Delay: Scale`.
    notes: HashMap<String, String>,
    /// Model id to what there is to know about the real gear.
    about: HashMap<String, About>,
    /// Amp id to the cab it comes with.
    cabs: HashMap<String, String>,
    ways: Ways,
    list: Vec<Listed>,
    photos: Vec<Photo>,
    drawn: Vec<Drawn>,
    mine: MyGear,
}

/// A photo of real gear, and what its license asks to be shown with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Photo {
    pub file: String,
    /// What it is a picture of, named as in `real-names.json`.
    pub gear: Vec<String>,
    pub title: String,
    pub author: String,
    pub license: String,
    pub license_url: Option<String>,
    pub source: String,
    /// What was done to it here, such as `resized`. Some licenses ask for that.
    #[serde(default)]
    pub changes: String,
    /// What it shows, if that is not quite the same thing.
    pub shows: Option<String>,
}

/// One of this project's own drawings, for gear without a photo.
#[derive(Debug, Clone, Deserialize)]
struct Drawn {
    file: String,
    /// What it stands for, named as in `real-names.json`.
    gear: Vec<String>,
}

/// The type that microphones go by in the list. They are no blocks of their own.
const MICROPHONE: &str = "Microphone";
/// The menus they are in, by Line 6's names for those, and which cabs have them.
const MICROPHONE_MENUS: [(&str, &str); 3] = [
    ("cabMICir", "Guitar cabs"),
    ("cabMICirBass", "Bass cabs"),
    ("mic", "Legacy cabs"),
];

/// One line of the browsable list.
#[derive(Debug, Clone, Serialize)]
pub struct Listed {
    /// Of its first version, if there are several, such as mono and stereo.
    pub id: String,
    pub category: String,
    /// The same as a block of it says of itself.
    pub kind: Category,
    /// Where Line 6 files it within the category, such as Mono, Stereo or Legacy.
    pub subtypes: Vec<String>,
    pub name: String,
    pub based_on: Option<String>,
    pub picture: Option<String>,
    /// Line 6's own picture, where `picture` may be a photo.
    pub drawing: Option<String>,
    /// The cab made to go with it, by its real name if it has one. Only amps
    /// have one, and it is up to each preset whether to use it.
    pub cab: Option<String>,
    /// The same cab, by Line 6's name.
    pub cab_name: Option<String>,
    /// The ways to add it to a preset. Empty for what the app cannot add.
    pub choices: Vec<Choice>,
}

/// What a piece of gear is like, from `gear-notes.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub about: String,
    /// Musicians known for using the real thing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
    /// What follows `watch?v=` in the addresses of videos about it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub videos: Vec<String>,
}

/// What the app shows about one model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Details {
    /// Not everything has been written about.
    pub about: Option<About>,
    pub options: Vec<Control>,
}

/// One of a model's controls, worded the way HX Edit would.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Control {
    pub name: String,
    /// What it does, in plain words.
    pub note: Option<String>,
    pub default: String,
    /// The lowest and highest it goes. Empty if there are `choices` instead.
    pub range: Option<(String, String)>,
    pub choices: Vec<String>,
}

/// One way to add a model, by the pedal's own numbers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    /// What sets it apart from the others, if there are any.
    pub label: String,
    pub model: u32,
    pub cab: Option<u32>,
}

/// Why there are no models: what is wrong, for the log.
#[derive(Debug)]
pub enum Unusable {
    /// With Line 6's files.
    Theirs(String),
    /// With one that this project keeps by hand.
    Ours(String),
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Self::Theirs(problem) | Self::Ours(problem)) = self;
        f.write_str(problem)
    }
}

impl From<String> for Unusable {
    fn from(problem: String) -> Self {
        Self::Ours(problem)
    }
}

impl Unusable {
    /// What to do about it, for the page that takes in Line 6's files.
    pub fn in_words(&self) -> String {
        match self {
            Self::Theirs(_) => "Some of them are damaged. Copy them again from HX Edit.".into(),
            Self::Ours(problem) => format!(
                "One of Firewalker's own files cannot be read, so copying does not help. \
                 Install Firewalker again. {problem}"
            ),
        }
    }
}

impl Models {
    /// Read the folder, and the files kept by hand next to it.
    pub fn load(dir: &Path) -> Result<Self, Unusable> {
        let (catalog, cabs, ways) = read_line6(dir).map_err(Unusable::Theirs)?;
        let mine = MyGear::load(dir.parent().unwrap_or(dir));
        let mut gear = read_names(&dir.with_file_name("real-names.json"))?;
        mine.rename(&mut gear);
        let mut about = read_about(&dir.with_file_name("gear-notes.json"))?;
        mine.describe(&mut about);
        let mut models = Self {
            dir: dir.into(),
            catalog,
            gear,
            notes: read_json(&dir.with_file_name("option-notes.json"))?,
            about,
            list: vec![],
            photos: mine.with_photos(read_if_there(
                &dir.with_file_name("photos").join("photos.json"),
            )?),
            drawn: read_if_there(&dir.with_file_name("drawings").join("drawings.json"))?,
            mine,
            cabs,
            ways,
        };
        models.list = models.make_list();
        Ok(models)
    }

    /// Everything Line 6's files say.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Line 6's own name for a model.
    pub fn name(&self, id: &str) -> Option<&str> {
        self.catalog.model(id).map(|m| m.name.as_str())
    }

    /// Every photo, to credit them.
    pub fn photos(&self) -> &[Photo] {
        &self.photos
    }

    /// Somebody's own version of one of the app's pictures, such as `stripes.svg`.
    pub fn art(&self, name: &str) -> Option<Vec<u8>> {
        self.mine.art(name)
    }

    /// File name of a model's picture: a photo of the real thing if there is one, or a drawing of it, or else Line 6's.
    pub fn picture(&self, id: &str) -> Option<&str> {
        let gear = self.gear.get(id);
        let photo = self
            .photos
            .iter()
            .find(|p| gear.is_some_and(|gear| p.gear.contains(gear)));
        if let Some(photo) = photo {
            return Some(&photo.file);
        }
        let drawn = self.drawn.iter();
        let drawn = drawn.filter(|d| gear.is_some_and(|gear| d.gear.contains(gear)));
        drawn.map(|d| d.file.as_str()).next().or(self.drawing(id))
    }

    /// File name of Line 6's own picture of a model.
    pub fn drawing(&self, id: &str) -> Option<&str> {
        self.catalog.model(id)?.image.as_deref()
    }

    /// Where a picture is. Only for names that belong to a model, so a request
    /// cannot reach any other file.
    pub fn picture_path(&self, name: &str) -> Option<PathBuf> {
        if let Some(path) = self.mine.photo(name) {
            return Some(path);
        }
        if self.photos.iter().any(|p| p.file == name) {
            return Some(self.dir.with_file_name("photos").join(name));
        }
        if self.drawn.iter().any(|d| d.file == name) {
            return Some(self.dir.with_file_name("drawings").join(name));
        }
        let is_drawing = is_plain(name) && {
            let mut models = self.catalog.models();
            models.any(|m| m.image.as_deref() == Some(name))
        };
        let path = is_drawing.then(|| self.dir.join("icons_models").join(name))?;
        // A link could lead anywhere.
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|about| about.is_symlink());
        (!is_link).then_some(path)
    }

    /// The real gear behind a model. `None` for Line 6's own designs, and for
    /// the few nobody has listed.
    pub fn based_on(&self, id: &str) -> Option<&str> {
        self.gear
            .get(id)
            .map(String::as_str)
            .filter(|gear| !gear.starts_with("Line 6 Original"))
    }

    /// A model's controls at their defaults, in the order the pedal numbers them.
    pub fn params(&self, id: &str) -> Vec<Param> {
        let Some(model) = self.catalog.model(id) else {
            return vec![];
        };
        self.catalog
            .ordered_params(model)
            .into_iter()
            .enumerate()
            .filter_map(|(index, p)| self.param(index, p, p.default))
            .collect()
    }

    /// All there is to show about a model. `None` if there is no such model.
    pub fn details(&self, id: &str) -> Option<Details> {
        Some(Details {
            about: self.about.get(id).cloned(),
            options: match self.controls(id) {
                Some(options) => options,
                None if self.is_microphone(id) => vec![],
                None => return None,
            },
        })
    }

    fn is_microphone(&self, id: &str) -> bool {
        let mut listed = self.list.iter();
        listed.any(|m| m.id == id && m.category == MICROPHONE)
    }

    /// What there is to set on a model. `None` if there is no such model.
    pub fn controls(&self, id: &str) -> Option<Vec<Control>> {
        let model = self.catalog.model(id)?;
        let known = self.catalog.ordered_params(model);
        let listed = self.list.iter().find(|m| m.id == id);
        let category = listed.map_or("", |m| &m.category);
        let controls = self.params(id).into_iter().map(|p| {
            let source = known[p.id as usize];
            let text = |value| self.wording(source, value);
            // Some lists are not counted from zero, so `options` leaves them out.
            let named = source.kind == Kind::Enum
                && self
                    .catalog
                    .choices(source)
                    .is_some_and(|labels| labels.iter().any(|label| label != "-"));
            let choices: Vec<String> = if named {
                (p.min as i32..=p.max as i32)
                    .map(|v| text(v as f32))
                    .collect()
            } else {
                p.options
            };
            let note = [model.name.as_str(), category]
                .map(|place| format!("{place}: {}", p.name))
                .iter()
                .chain([&p.name])
                .find_map(|key| self.notes.get(key).cloned());
            Control {
                note,
                default: text(p.value),
                range: choices.is_empty().then(|| (text(p.min), text(p.max))),
                name: p.name,
                choices,
            }
        });
        Some(controls.collect())
    }

    /// A block as the pedal describes it: a model number, and its values.
    /// Where it sits and whether it is on are for the caller to fill in.
    pub fn block(&self, number: u32, values: &[f32]) -> Block {
        let model = self.catalog.model_number(number);
        let id = model.map_or("", |m| m.id.as_str());
        Block {
            id: 0,
            part_of: None,
            lane: 0,
            position: 0,
            name: model.map_or_else(|| format!("Model {number}"), |m| m.name.clone()),
            based_on: self.based_on(id).map(Into::into),
            model: model.map(|m| m.id.clone()),
            number: Some(number),
            picture: self.picture(id).map(Into::into),
            drawing: self.drawing(id).map(Into::into),
            category: self.category(id),
            enabled: true,
            params: values
                .iter()
                .enumerate()
                .filter_map(|(index, &value)| {
                    self.param(index, self.catalog.param(number, index)?, value)
                })
                .collect(),
        }
    }

    /// A block as it is when first added, with every control at its default.
    pub fn new_block(&self, number: u32) -> Block {
        let id = self.catalog.model_number(number).map(|m| m.id.as_str());
        Block {
            params: id.map_or_else(Vec::new, |id| self.params(id)),
            ..self.block(number, &[])
        }
    }

    /// The numbers the pedal knows a model by: one, or a mono and a stereo one.
    fn numbers(&self, id: &str) -> Vec<(u32, &str)> {
        self.catalog
            .symbols()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.model.as_deref() == Some(id))
            .map(|(number, s)| (number as u32, s.symbol.as_str()))
            .collect()
    }

    /// The cab an amp comes with in HX Edit.
    fn cab_for(&self, amp: &str) -> Option<&str> {
        let link = self.cabs.get(amp)?;
        // Line 6 does not always write an id in the same case.
        let mut models = self.catalog.models();
        let cab = models.find(|m| m.id.eq_ignore_ascii_case(link))?;
        Some(&cab.id)
    }

    /// The ways to add the model with this id, as found on one of HX Edit's
    /// shelves, such as Mono.
    fn choices(&self, category: Category, shelf: &str, id: &str) -> Vec<Choice> {
        let numbers = self.numbers(id);
        let on_shelf = numbers.iter().find(|(_, symbol)| symbol.ends_with(shelf));
        let Some(&(model, _)) = on_shelf.or(numbers.first()) else {
            return vec![];
        };
        let choice = |label: &str, cab| Choice {
            label: label.into(),
            model,
            cab,
        };
        match category {
            // Nobody has seen how a real XL takes one.
            Category::Looper => vec![],
            // Two cabs in one block, each needing to be chosen.
            Category::Cab | Category::Ir if shelf.starts_with("Dual") => vec![],
            Category::Amp => match self
                .cab_for(id)
                .and_then(|cab| self.numbers(cab).first().copied())
            {
                Some((cab, _)) => vec![choice("With cab", Some(cab)), choice("Amp only", None)],
                None => vec![choice("", None)],
            },
            _ if matches!(shelf, "Mono" | "Stereo" | "Legacy") => vec![choice(shelf, None)],
            _ => vec![choice("", None)],
        }
    }

    /// The number of a cab by its id, to pair it with an amp.
    pub fn cab_called(&self, id: &str) -> Option<u32> {
        let (number, _) = *self.numbers(id).first()?;
        (self.category(id) == Category::Cab).then_some(number)
    }

    /// The number of a model by its id, if there is only one. Many effects have one for mono and one for stereo.
    pub fn only_number(&self, id: &str) -> Option<u32> {
        match self.numbers(id)[..] {
            [(number, _)] => Some(number),
            _ => None,
        }
    }

    /// Whether this is a cab that can share a block with an amp.
    fn is_cab(&self, number: u32) -> bool {
        let model = self.catalog.model_number(number);
        model.is_some_and(|m| self.cab_called(&m.id) == Some(number))
    }

    /// Whether this is something the list offers to add, or that with another cab, as somebody had it.
    pub fn can_add(&self, model: u32, cab: Option<u32>) -> bool {
        self.list
            .iter()
            .flat_map(|listed| &listed.choices)
            .any(|c| {
                let is_paired = c.cab.is_some() && cab.is_some_and(|cab| self.is_cab(cab));
                c.model == model && (c.cab == cab || is_paired)
            })
    }

    /// Whether a block can be this. That is more than the list offers to add, such
    /// as the cabs that share a block with another one.
    pub fn is_block(&self, number: u32) -> bool {
        let Some(model) = self.catalog.model_number(number) else {
            return false;
        };
        match self.category(&model.id) {
            // Nobody has seen how a real XL takes the first, and the others are
            // the wiring.
            Category::Looper | Category::Other => false,
            // An XL has one pair of send and return sockets. A Helix has two.
            Category::Send => !model.name.contains(['3', '4']),
            _ => true,
        }
    }

    /// The app's own word for Line 6's category numbers.
    fn category(&self, id: &str) -> Category {
        match self.catalog.category_of(id) {
            Some(1) => Category::Drive,
            Some(2) => Category::Dynamics,
            Some(3) => Category::Eq,
            Some(4) => Category::Modulation,
            Some(5) => Category::Delay,
            Some(6) => Category::Reverb,
            Some(7) => Category::Pitch,
            Some(8) => Category::Filter,
            Some(9) => Category::Wah,
            // The same amps without their power section have ids of their own.
            Some(11 | 12) if id.starts_with("HD2_Preamp") => Category::Preamp,
            Some(11 | 12) => Category::Amp,
            Some(13) => Category::Cab,
            Some(14) => Category::Ir,
            Some(15) => Category::Volume,
            Some(16) => Category::Send,
            Some(17) => Category::Looper,
            _ => Category::Other,
        }
    }

    /// `None` for the few that hold text, which have no control to show.
    fn param(&self, index: usize, p: &hx_catalog::Param, value: f32) -> Option<Param> {
        if p.kind == Kind::Text {
            return None;
        }
        let text = |value| self.wording(p, value);
        let options = if self.is_menu(p) {
            (0..=p.max as u32).map(|v| text(v as f32)).collect()
        } else {
            vec![]
        };
        let middle = text(f32::midpoint(p.min, p.max));
        Some(Param {
            id: index as u32,
            name: p.name.clone(),
            value,
            min: p.min,
            max: p.max,
            step: if p.kind == Kind::Continuous {
                step(p.max - p.min)
            } else {
                1.0
            },
            unit: if middle.ends_with("Hz") { "Hz" } else { "" }.into(),
            options,
            text: Some(text(value)),
        })
    }

    /// Whether each of its values has a name in `options`.
    fn is_menu(&self, p: &hx_catalog::Param) -> bool {
        let is_list = p.kind == Kind::Enum && p.min == 0.0 && self.catalog.choices(p).is_some();
        p.kind == Kind::Switch || is_list
    }

    /// Whether it is shown from one side to the other, such as `Left 50`, with the middle at 0.5.
    fn has_sides(&self, p: &hx_catalog::Param) -> bool {
        (p.min, p.max) == (0.0, 1.0) && self.catalog.format(p, -50.0).ends_with(" 50")
    }

    /// How a control of a model is written, for a page that does it by itself. `None` if its `options` have all names.
    pub fn way(&self, id: &str, param: u32) -> Option<Way> {
        let params = self.catalog.ordered_params(self.catalog.model(id)?);
        let p = *params.get(param as usize)?;
        if self.is_menu(p) || p.kind == Kind::Text {
            return None;
        }
        if (self.catalog.choices(p)).is_some_and(|labels| !labels.is_empty()) {
            if p.kind != Kind::Enum {
                return None; // only menus were checked for how long their lists get
            }
            // Only what it can be set to, as that was checked, and the list can be much longer.
            let words =
                (0..=(p.max - p.min).max(0.0) as u32).map(|i| self.wording(p, p.min + i as f32));
            return Some(Way::Words {
                first: p.min,
                words: words.collect(),
            });
        }
        let Some(way) = p.display.as_deref().and_then(|name| self.ways.get(name)) else {
            return Some(Way::plain((p.kind == Kind::Enum).then_some("%d")));
        };
        let (first, moved) = if self.has_sides(p) { SIDES } else { (1.0, 0.0) };
        Some(way.after(first, moved))
    }

    /// A value the way HX Edit writes it. The catalog takes every list to start at
    /// zero, and leaves out that some knobs are shown from -100 to 100.
    fn wording(&self, p: &hx_catalog::Param, value: f32) -> String {
        let labels = self.catalog.choices(p).map_or(0, <[String]>::len);
        let value = if labels > 0 && labels as f32 == p.max - p.min + 1.0 {
            value - p.min
        } else if self.has_sides(p) {
            value * SIDES.0 + SIDES.1
        } else {
            value
        };
        match self.catalog.format(p, value) {
            // A list of places nobody has named: all that is left is which one.
            text if text == "-" => format!("{}", p.min + value),
            text => text,
        }
    }

    /// The same, for a model number.
    pub fn text_for(&self, number: u32, index: usize, value: f32) -> Option<String> {
        Some(self.wording(self.catalog.param(number, index)?, value))
    }

    /// A value the way HX Edit would write it, such as `78%`.
    pub fn text(&self, id: &str, param: u32, value: f32) -> Option<String> {
        let model = self.catalog.model(id)?;
        let params = self.catalog.ordered_params(model);
        Some(self.wording(params.get(param as usize)?, value))
    }

    /// Everything a person can choose, in HX Edit's order.
    pub fn list(&self) -> &[Listed] {
        &self.list
    }

    /// Put together `list`, once.
    fn make_list(&self) -> Vec<Listed> {
        let mut list: Vec<Listed> = vec![];
        let mut places = HashMap::new();
        let categories = self.catalog.categories().iter();
        for category in categories.filter(|c| c.is_effect() && !c.paired) {
            let shelves = category
                .subcategories
                .iter()
                .flat_map(|shelf| shelf.models.iter().map(|id| (shelf.name.as_str(), id)));
            // Whatever is on no shelf comes after those that are.
            let loose = category.models.iter().map(|id| ("", id));
            for (shelf, id) in shelves.chain(loose) {
                let Some(name) = self.name(id) else { continue };
                // An XL has one pair of send and return sockets. A Helix has two.
                if self.category(id) == Category::Send && name.contains(['3', '4']) {
                    continue;
                }
                let gear = self.based_on(id);
                // Mono, stereo and panned versions are the same thing by name.
                let place = *places.entry((category.id, name, gear)).or_insert_with(|| {
                    let cab = self
                        .cab_for(id)
                        .filter(|_| self.category(id) == Category::Amp);
                    let cab_name = cab.and_then(|cab| self.name(cab));
                    list.push(Listed {
                        id: id.clone(),
                        category: category.name.clone(),
                        kind: self.category(id),
                        subtypes: vec![],
                        name: name.into(),
                        based_on: gear.map(Into::into),
                        picture: self.picture(id).map(Into::into),
                        drawing: self.drawing(id).map(Into::into),
                        cab: cab
                            .and_then(|cab| self.based_on(cab))
                            .or(cab_name)
                            .map(Into::into),
                        cab_name: cab_name.map(Into::into),
                        choices: vec![],
                    });
                    list.len() - 1
                });
                let subtypes = &mut list[place].subtypes;
                if !shelf.is_empty() && !subtypes.iter().any(|known| known == shelf) {
                    subtypes.push(shelf.into());
                }
                let choices = &mut list[place].choices;
                for choice in self.choices(self.category(id), shelf, id) {
                    let known = |c: &Choice| {
                        c.label == choice.label || (c.model, c.cab) == (choice.model, choice.cab)
                    };
                    if !choices.iter().any(known) {
                        choices.push(choice);
                    }
                }
            }
        }
        list.extend(self.microphones());
        list
    }

    /// The microphones to choose from on a cab, each once.
    fn microphones(&self) -> Vec<Listed> {
        let mut list: Vec<Listed> = vec![];
        for (menu, cabs) in MICROPHONE_MENUS {
            for name in self.catalog.menu(menu).unwrap_or_default() {
                if let Some(known) = list.iter_mut().find(|m| m.name == *name) {
                    known.subtypes.push(cabs.into());
                    continue;
                }
                list.push(Listed {
                    id: name.clone(),
                    category: MICROPHONE.into(),
                    kind: Category::Other,
                    subtypes: vec![cabs.into()],
                    name: name.clone(),
                    based_on: self.based_on(name).map(Into::into),
                    picture: self.picture(name).map(Into::into),
                    drawing: None,
                    cab: None,
                    cab_name: None,
                    choices: vec![],
                });
            }
        }
        list
    }
}

/// The names kept by hand, as model id to real gear.
pub(crate) fn read_names(path: &Path) -> Result<HashMap<String, String>, String> {
    #[derive(Deserialize)]
    struct Named {
        real: String,
        ids: Vec<String>,
    }
    let names: Vec<Named> = read_json(path)?;
    Ok(names
        .into_iter()
        .filter(|named| !named.real.trim().is_empty())
        .flat_map(|Named { real, ids }| ids.into_iter().map(move |id| (id, real.clone())))
        .collect())
}

/// What is written about the gear, by model id.
fn read_about(path: &Path) -> Result<HashMap<String, About>, String> {
    #[derive(Deserialize)]
    struct Note {
        ids: Vec<String>,
        #[serde(flatten)]
        about: About,
    }
    let notes: Vec<Note> = read_json(path)?;
    Ok(notes
        .into_iter()
        .flat_map(|Note { ids, about }| ids.into_iter().map(move |id| (id, about.clone())))
        .collect())
}

/// Read a file. An error says which one it was.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// All that is needed of Line 6's files: the catalog, which cab goes with each amp, and how values are written.
fn read_line6(dir: &Path) -> Result<(Catalog, HashMap<String, String>, Ways), String> {
    let catalog = Catalog::load_from(dir).map_err(|e| e.to_string())?;
    check(&catalog)?;
    let controls = read_json(&dir.join("HelixControls.json"))?;
    check_texts(&controls)?;
    let cabs = read_cabs(&dir.join("amp.models"))?;
    Ok((catalog, cabs, Ways::of(controls)))
}

/// Which cab goes with each amp. The catalog only knows `cablink`, the pairs from
/// before firmware 3.50 brought new cabs, and many amps got another one then.
fn read_cabs(path: &Path) -> Result<HashMap<String, String>, String> {
    #[derive(Deserialize)]
    struct Amp {
        #[serde(rename = "symbolicID")]
        id: String,
        ircablink: Option<String>,
    }
    let amps: Vec<Amp> = read_json(path)?;
    Ok(amps
        .into_iter()
        .filter_map(|amp| Some((amp.id, amp.ircablink?)))
        .collect())
}

/// Whether it is the name of a file, and no way to another folder.
fn is_plain(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && !matches!(name, "" | "." | "..")
}

/// The files can come from anybody in the network, so what they say is not trusted.
fn check(catalog: &Catalog) -> Result<(), String> {
    // What is on the shelves is among these as well.
    let listed = catalog.categories().iter().map(|c| c.models.len()).sum();
    let models = catalog.models().count();
    if [listed, models, catalog.symbols().len()]
        .iter()
        .any(|&count| count > MOST_MODELS)
    {
        return Err("There are more models than HX Edit has.".into());
    }
    let mut controls = (catalog.symbols().iter().map(|s| s.parameters.len()))
        .chain(catalog.models().map(|model| model.params.len()));
    if controls.any(|count| count > MOST_CONTROLS) {
        return Err("A model has more controls than any of Line 6's.".into());
    }
    if catalog.categories().len() > MOST_CATEGORIES {
        return Err("There are more categories than HX Edit has.".into());
    }
    // The list of all gear repeats these for each model.
    for category in catalog.categories() {
        let shelves = category.subcategories.iter().map(|shelf| &shelf.name);
        let mut names = shelves.chain([&category.name, &category.short_name]);
        if names.any(|name| name.len() > LONGEST_TEXT) {
            return Err("The name of a category is too long.".into());
        }
    }
    for model in catalog.models() {
        if model.image.as_deref().is_some_and(|name| !is_plain(name)) {
            return Err(format!("The picture of {} is not a file name.", model.id));
        }
        let params = catalog.ordered_params(model);
        let mut names = params.iter().map(|p| &p.name).chain([&model.name]);
        if names.any(|name| name.len() > LONGEST_TEXT) {
            return Err(format!("A name in {} is too long.", model.id));
        }
        let entries: f64 = params.iter().map(|p| entries(p)).sum();
        // Also if it is no number at all.
        if entries.is_nan() || entries > MOST_ENTRIES {
            return Err(format!("There is too much to set on {}.", model.id));
        }
    }
    Ok(())
}

/// How much a control can take up: itself, and all that a list goes through from its lowest or from zero.
fn entries(p: &hx_catalog::Param) -> f64 {
    let (min, max) = (f64::from(p.min), f64::from(p.max));
    match p.kind {
        Kind::Enum | Kind::Switch => 1.0 + (max - min).max(max).max(0.0),
        Kind::Continuous | Kind::Text => 1.0,
    }
}

/// The same for how numbers are written. `%9999999d` would be a text of ten million letters.
fn check_texts(controls: &Value) -> Result<(), String> {
    match controls {
        Value::String(text) => {
            let is_endless = text.split('%').skip(1).any(|format| {
                let format = format.trim_start_matches('+');
                let end = format.find(|c: char| !c.is_ascii_digit() && c != '.');
                let mut numbers = format[..end.unwrap_or(format.len())].split('.');
                numbers.any(|digits| digits.len() > MOST_DIGITS)
            });
            if is_endless || text.len() > LONGEST_TEXT {
                return Err("A way to write a number is too long.".into());
            }
            Ok(())
        }
        Value::Array(all) if all.len() > LONGEST_LIST => Err("A list is too long.".into()),
        Value::Array(all) => all.iter().try_for_each(check_texts),
        Value::Object(all) => all.values().try_for_each(check_texts),
        _ => Ok(()),
    }
}

/// The lists of photos and drawings are optional.
fn read_if_there<T: DeserializeOwned>(list: &Path) -> Result<Vec<T>, String> {
    if !list.exists() {
        return Ok(vec![]);
    }
    read_json(list)
}

/// The largest round step that still gives a slider about a hundred places.
fn step(span: f32) -> f32 {
    [1.0, 0.1, 0.01]
        .into_iter()
        .find(|step| span / step >= 99.0)
        .unwrap_or(0.001)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Only where everybody may make links, so not on Windows.
    #[test]
    fn a_link_in_the_place_of_a_picture_is_not_followed() {
        let top = Path::new(env!("CARGO_MANIFEST_DIR"));
        let home = std::env::temp_dir().join(format!("firewalker-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let pictures = home.join("icons_models");
        std::fs::create_dir_all(&pictures).unwrap();
        let mut models = Models::load(&top.join("sample-data")).unwrap();
        models.dir.clone_from(&home);
        let name = models.catalog.models().find_map(|m| m.image.clone());
        let name = name.unwrap();
        std::fs::write(home.join("secret"), "secret").unwrap();
        std::fs::write(pictures.join(&name), "a picture").unwrap();
        let plain = models.picture_path(&name);
        std::fs::remove_file(pictures.join(&name)).unwrap();
        std::os::unix::fs::symlink(home.join("secret"), pictures.join(&name)).unwrap();
        let link = models.picture_path(&name);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(plain, Some(pictures.join(&name)));
        assert_eq!(link, None);
    }

    /// A file can have a list that is much longer than what its knobs can be set to.
    #[test]
    fn a_way_only_has_words_for_what_a_knob_can_be_set_to() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let home = std::env::temp_dir().join(format!("firewalker-words-{}", std::process::id()));
        let dir = home.join("line6-data");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["real-names.json", "option-notes.json", "gear-notes.json"] {
            std::fs::copy(root.join(name), home.join(name)).unwrap();
        }
        for file in std::fs::read_dir(root.join("sample-data")).unwrap() {
            let file = file.unwrap();
            if file.file_type().unwrap().is_file() {
                std::fs::copy(file.path(), dir.join(file.file_name())).unwrap();
            }
        }
        let list = dir.join("HelixControls.json");
        let mut controls: Value = read_json(&list).unwrap();
        controls["note_sync"]["format"] = vec!["-"; 500].into();
        std::fs::write(&list, controls.to_string()).unwrap();
        let models = Models::load(&dir).unwrap();
        std::fs::remove_dir_all(&home).unwrap();

        let id = "HD2_DelaySimpleDelay";
        let params = models
            .catalog
            .ordered_params(models.catalog.model(id).unwrap());
        let sync = params.iter().position(|p| p.name == "Note Sync").unwrap();
        let Some(Way::Words { first, words }) = models.way(id, sync as u32) else {
            panic!("no words");
        };
        assert_eq!((first, words.len()), (1.0, 19));
    }
}
