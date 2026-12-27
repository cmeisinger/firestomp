//! The newest firmware there is for the pedal, as Line 6's website lists it.
//!
//! This only looks. Installing one is left to Line 6's own HX Edit: nobody outside
//! Line 6 has described how, and one that goes wrong can leave a pedal unable to start.

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use serde::Serialize;
use tokio::sync::Mutex;

/// Line 6's public list of firmware for the pedal.
const LIST: &str = "https://line6.com/software/index.html\
                    ?hardware=HX%20Stomp%20XL&name=Flash%20Memory&os=All&submit_form=set";
/// How a release in that list says that it is for this pedal.
const FOR_THIS: &str = "<b>HX Stomp XL</b>";
/// How long an answer is good for. New firmware comes out once or twice a year.
const FRESH: Duration = Duration::from_hours(1);
/// The same for a failure, so that trying again soon makes sense.
const FAILED: Duration = Duration::from_secs(10);

/// One version of the firmware.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Release {
    /// Such as `3.80.0`.
    pub version: String,
    /// The day, such as `2024-11-19`.
    pub released: Option<String>,
}

/// Gets the page with the list, or says what is wrong.
type Fetch = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;
/// What came of looking, for as long as that is worth knowing.
type Known = Option<(Instant, Result<Release, String>)>;

/// Looks up the newest release, and remembers it for a while.
#[derive(Clone)]
pub struct Newest {
    fetch: Fetch,
    known: Arc<Mutex<Known>>,
}

impl Newest {
    /// As Line 6's website has it.
    pub fn online() -> Self {
        Self::from(|| download(LIST))
    }

    /// The same, with the page from somewhere else. Tests have their own.
    pub fn from(fetch: impl Fn() -> Result<String, String> + Send + Sync + 'static) -> Self {
        Self {
            fetch: Arc::new(fetch),
            known: Arc::default(),
        }
    }

    /// The newest release. However many phones ask, the website is asked once.
    pub async fn look(&self) -> Result<Release, String> {
        let mut known = self.known.lock().await;
        if let Some((when, answer)) = &*known {
            let good_for = if answer.is_ok() { FRESH } else { FAILED };
            if when.elapsed() < good_for {
                return answer.clone();
            }
        }
        let fetch = self.fetch.clone();
        let page = tokio::task::spawn_blocking(move || fetch()).await;
        let page = page.unwrap_or_else(|_| Err("Looking for new firmware failed.".into()));
        let answer = page.and_then(|page| {
            newest_in(&page)
                .ok_or_else(|| "Line 6's website has changed, so this cannot read it.".into())
        });
        *known = Some((Instant::now(), answer.clone()));
        answer
    }
}

/// Get a page with curl, which Windows and Raspberry Pi OS come with.
fn download(address: &str) -> Result<String, String> {
    let output = Command::new("curl")
        // Without the settings of whoever runs this, and never past an insecure page.
        .args(["-q", "--silent", "--fail", "--proto", "=https"])
        .args(["--max-time", "20", "--max-filesize", "4000000", address])
        .output()
        .map_err(|_| "The server needs the program curl to look for new firmware.")?;
    if !output.status.success() {
        return Err("Line 6's website could not be reached. Is the server online?".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The highest version in the list that is for this pedal.
fn newest_in(page: &str) -> Option<Release> {
    let releases = page.split("class=\"release-details\"").skip(1);
    let releases = releases.filter_map(|release| {
        let about = &release[..release.find("</div>")?];
        let version = after(about, "<b>Version ").filter(|_| about.contains(FOR_THIS))?;
        let numbers: Result<Vec<u32>, _> = version.split('.').map(str::parse).collect();
        let released = after(about, "<b>Released ");
        let released = released.and_then(|day| NaiveDate::parse_from_str(day, "%m/%d/%y").ok());
        let released = released.map(|day| day.to_string());
        let version = version.into();
        Some((numbers.ok()?, Release { version, released }))
    });
    let newest = releases.max_by(|(one, _), (other, _)| one.cmp(other));
    newest.map(|(_, release)| release)
}

/// What stands between these words and the next tag.
fn after<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(words)?;
    rest.split('<').next().map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(version: &str, day: &str, pedal: &str) -> String {
        format!(
            "<div class=\"release-details\"><div class=\"sidebar\"><b>Version {version}</b><br>\
             <b>Released {day}</b><br>Works with:<br><b>{pedal}</b></div>\
             <p>Version 9.99.0</p></div>"
        )
    }

    #[test]
    fn the_highest_version_for_this_pedal_is_found() {
        let page = [
            listed("3.9.0", "1/2/22", "HX Stomp XL"),
            listed("3.80.0", "11/19/24", "HX Stomp XL"),
            listed("4.10.0", "1/1/26", "HX Stomp"),
            listed("<script>", "1/1/26", "HX Stomp XL"),
        ];
        let newest = newest_in(&page.concat()).unwrap();
        assert_eq!(newest.version, "3.80.0");
        assert_eq!(newest.released.as_deref(), Some("2024-11-19"));
        let undated = newest_in(&listed("3.80.0", "soon", "HX Stomp XL")).unwrap();
        assert_eq!(undated.released, None);
        assert_eq!(newest_in("<html>Sorry</html>"), None);
        assert_eq!(newest_in("class=\"release-details\""), None);
    }

    #[test]
    fn a_page_that_cannot_be_had_is_explained() {
        let problem = download("https://127.0.0.1:1/").unwrap_err();
        assert!(problem.contains("could not be reached"), "{problem}");
        assert!(download("http://127.0.0.1:1/").is_err());
    }
}
