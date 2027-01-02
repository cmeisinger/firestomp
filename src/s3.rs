//! Puts files in S3, fetches them and removes them, Amazon's or any storage that works the same way. curl does
//! the sending and the signing. Windows and Raspberry Pi OS come with it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Read, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Goes between the answers that curl prints, before the status of each.
const MARK: &str = "\n#status ";
/// How often to ask for more of a list. There are up to a thousand files in each.
const MOST_PAGES: usize = 200;
/// How much of a file to wait for before it counts as coming, in bytes.
const FIRST: usize = 16 * 1024;
/// How often to look whether sending has to stop.
const LOOK: Duration = Duration::from_millis(20);

/// What S3 asks for to let somebody in. The secret is never shown, logged or sent to a phone.
#[derive(Clone, PartialEq, Eq)]
pub struct Keys {
    pub id: String,
    pub secret: String,
}

/// What this computer says about getting in.
#[derive(Clone, Default)]
pub struct Access {
    pub keys: Option<Keys>,
    /// Where the storage is, if it is not Amazon's.
    pub endpoint: Option<String>,
}

impl Access {
    /// From where Amazon's own tools look: the environment first, and then the
    /// `.aws/credentials` file of whoever runs this.
    pub fn of_this_computer() -> Self {
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let from_environment = || {
            Some(Keys {
                id: set("AWS_ACCESS_KEY_ID")?.trim().into(),
                secret: set("AWS_SECRET_ACCESS_KEY")?.trim().into(),
            })
        };
        let from_file = || {
            let home = std::env::home_dir()?;
            let text = std::fs::read_to_string(home.join(".aws").join("credentials")).ok()?;
            keys_in(&text)
        };
        Self {
            keys: from_environment().or_else(from_file),
            endpoint: set("AWS_ENDPOINT_URL"),
        }
    }
}

/// The keys under `[default]` in a credentials file.
fn keys_in(text: &str) -> Option<Keys> {
    let lines = text.lines().map(str::trim);
    let values: HashMap<&str, &str> = lines
        .skip_while(|line| *line != "[default]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();
    let value = |name| values.get(name).filter(|v| !v.is_empty());
    Some(Keys {
        id: (*value("aws_access_key_id")?).into(),
        secret: (*value("aws_secret_access_key")?).into(),
    })
}

/// A file in a bucket.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub size: u64,
    /// When it was put there, the way S3 writes it.
    pub changed: String,
}

/// A bucket, and how to get in.
pub struct Bucket {
    address: String,
    /// `https`, or `http` for storage on this computer.
    scheme: &'static str,
    region: String,
    keys: Keys,
}

impl Bucket {
    /// `name` and `region` become part of an address, so they have been checked.
    pub fn new(name: &str, region: &str, access: &Access) -> Result<Self, String> {
        let keys = access
            .keys
            .clone()
            .ok_or("The server has no S3 keys yet.")?;
        let amazon = format!("https://s3.{region}.amazonaws.com");
        let endpoint = access.endpoint.as_deref().unwrap_or(&amazon);
        let here = ["http://127.0.0.1:", "http://localhost:"];
        let scheme = if endpoint.starts_with("https://") {
            "https"
        } else if here.iter().any(|start| endpoint.starts_with(start)) {
            "http"
        } else {
            return Err("AWS_ENDPOINT_URL on the server has to start with https://.".into());
        };
        Ok(Self {
            address: format!("{}/{name}", endpoint.trim_end_matches('/')),
            scheme,
            region: region.into(),
            keys,
        })
    }

    /// Send files, each under its name there. Says how many of them, from the
    /// first on, have arrived, and what went wrong with the next one.
    pub fn put(&self, files: &[(PathBuf, String)]) -> (usize, Option<String>) {
        self.put_until(files, || false)
    }

    /// The same, but break off as soon as `has_to_stop` says so. The file on its way then does not arrive.
    pub fn put_until(
        &self,
        files: &[(PathBuf, String)],
        has_to_stop: impl Fn() -> bool,
    ) -> (usize, Option<String>) {
        let step = |(path, name): &(PathBuf, String)| {
            let path = path.display().to_string();
            self.step(&encoded(name, "/"), &[("upload-file", path)])
        };
        let steps = together(files.iter().map(step));
        let said = Self::begin(&steps, "--fail-with-body").and_then(|mut curl| {
            // What it says about this few files fits into what the system holds for it meanwhile.
            while matches!(curl.try_wait(), Ok(None)) {
                if has_to_stop() {
                    let _ = curl.kill();
                    break;
                }
                std::thread::sleep(LOOK);
            }
            Self::end(curl)
        });
        arrived(files.len(), said, "put files in", |_| String::new())
    }

    /// Fetch files by their names there, none larger than this. Says the same.
    pub fn get(&self, files: &[(PathBuf, String)], largest: u64) -> (usize, Option<String>) {
        let step = |(path, name): &(PathBuf, String)| {
            let options = [
                ("output", path.display().to_string()),
                ("max-filesize", largest.to_string()),
            ];
            self.step(&encoded(name, "/"), &options)
        };
        let said = Self::run(&together(files.iter().map(step)));
        // The answer went to the file, also when it says what is wrong.
        let answer = |place: usize| {
            let read = std::fs::read(&files[place].0).unwrap_or_default();
            String::from_utf8_lossy(&read).into_owned()
        };
        arrived(files.len(), said, "read files in", answer)
    }

    /// What is in these small files there, none larger than `largest`. It ends before the first that cannot be read.
    pub fn read(&self, names: &[String], largest: u64) -> Result<Vec<String>, String> {
        let step = |name: &String| {
            let options = [("max-filesize", largest.to_string())];
            self.step(&encoded(name, "/"), &options)
        };
        let said = Self::run(&together(names.iter().map(step)))?;
        let fine = said.into_iter().take_while(|(status, _)| *status == 200);
        Ok(fine.map(|(_, answer)| answer).collect())
    }

    /// Fetch one file bit by bit, for what is too large to keep here. The first bit is there already, so an error that
    /// comes later means that it broke off.
    pub fn open(&self, name: &str) -> Result<Coming, String> {
        let said = format!("%{{stderr}}{MARK}%{{http_code}} %{{exitcode}}\n");
        let step = self.step(&encoded(name, "/"), &[("write-out", said)]);
        let mut coming = Coming {
            curl: Self::begin(&step, "--fail")?,
            first: vec![0; FIRST],
        };
        let out = coming.curl.stdout.as_mut().expect("it was asked for");
        let count = out.read(&mut coming.first).unwrap_or(0);
        coming.first.truncate(count);
        if count > 0 {
            return Ok(coming);
        }
        let mut said = String::new();
        let err = coming.curl.stderr.as_mut().expect("it was asked for");
        let _ = err.read_to_string(&mut said);
        let status = said.split_once(MARK).map_or(0, |(_, s)| status_in(s));
        Err(match status {
            200 | 404 => "That file is no longer there.".into(),
            status => explain(status, "", "read files in"),
        })
    }

    /// Remove files by their names there. Says the same. One that is not there counts as removed.
    pub fn remove(&self, names: &[String]) -> (usize, Option<String>) {
        // curl makes "a/../b" into "b", which is another file, and no name at all is the bucket itself.
        let is_exact = |name: &String| !name.split('/').any(|part| ["", ".", ".."].contains(&part));
        if !names.iter().all(is_exact) {
            return (
                0,
                Some("A file in that bucket has a name that cannot be deleted safely.".into()),
            );
        }
        let step = |name: &String| self.step(&encoded(name, "/"), &[("request", "DELETE".into())]);
        let said = Self::run(&together(names.iter().map(step))).map(|said| {
            let fine = |(status, answer)| (if status == 204 { 200 } else { status }, answer);
            said.into_iter().map(fine).collect()
        });
        arrived(names.len(), said, "delete files in", |_| String::new())
    }

    /// Everything there of which the name starts like this.
    pub fn list(&self, start: &str) -> Result<Vec<Found>, String> {
        let mut found: Vec<Found> = vec![];
        let mut token = String::new();
        for _ in 0..MOST_PAGES {
            let last = found.last().map(|file| file.name.clone());
            // In the order of the alphabet, as S3 signs them.
            let mut query = format!("?list-type=2&prefix={}", encoded(start, ""));
            match last.as_deref().map(|last| after(last, start)) {
                Some(Some(name)) => {
                    let _ = write!(query, "&start-after={}", encoded(&name, ""));
                }
                Some(None) => {
                    query = format!(
                        "?continuation-token={}&{}",
                        encoded(&token, ""),
                        &query[1..]
                    );
                }
                None => {}
            }
            let said = Self::run(&self.step(&query, &[]))?;
            let (status, answer) = said.first().cloned().unwrap_or_default();
            if status != 200 {
                return Err(explain(status, &answer, "list"));
            }
            let files = answer.split("<Contents>").skip(1).filter_map(|about| {
                Some(Found {
                    name: field(about, "Key")?,
                    size: field(about, "Size")?.parse().ok()?,
                    changed: field(about, "LastModified").unwrap_or_default(),
                })
            });
            // They come in order. Some can come once more, see `after`.
            let is_new = |file: &Found| last.as_ref().is_none_or(|last| file.name > *last);
            found.extend(files.filter(is_new));
            match field(&answer, "NextContinuationToken") {
                Some(next) => token = next,
                None => return Ok(found),
            }
        }
        Err("There are too many files in the bucket.".into())
    }

    /// Have curl do these steps. Gives the status and the answer of each, up to
    /// the first that fails.
    fn run(steps: &str) -> Result<Vec<(u16, String)>, String> {
        Self::end(Self::begin(steps, "--fail-with-body")?)
    }

    /// Have curl begin with these steps. `failing` is what it does with the words of a refusal.
    fn begin(steps: &str, failing: &str) -> Result<Child, String> {
        // The keys go in here and not on the command line, which anybody on this
        // computer can read. `-q` leaves out the settings of whoever runs this.
        let mut curl = Command::new("curl")
            .args(["-q", "--silent", failing, "--fail-early", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()) // silent, unless it is asked to say something there
            .spawn()
            .map_err(missing)?;
        let mut input = curl.stdin.take().expect("it was asked for");
        let sent = input.write_all(steps.as_bytes());
        drop(input);
        if let Err(error) = sent {
            let _ = curl.kill();
            let _ = curl.wait();
            return Err(format!("curl stopped: {error}"));
        }
        Ok(curl)
    }

    /// Wait until it is done with them, and read what it says.
    fn end(curl: Child) -> Result<Vec<(u16, String)>, String> {
        let output = curl.wait_with_output().map_err(missing)?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut said = vec![];
        let mut rest = &*text;
        while let Some((answer, after)) = rest.split_once(MARK) {
            let (status, after) = after.split_once('\n').unwrap_or((after, ""));
            said.push((status_in(status), answer.into()));
            rest = after;
        }
        Ok(said)
    }

    /// One thing for curl to do, as a part of one of its settings files. `what`
    /// goes after the bucket's address, and has been encoded.
    fn step(&self, what: &str, options: &[(&str, String)]) -> String {
        let slash = if what.starts_with('?') { "" } else { "/" };
        let common = [
            ("url", format!("{}{slash}{what}", self.address)),
            ("user", format!("{}:{}", self.keys.id, self.keys.secret)),
            ("aws-sigv4", format!("aws:amz:{}:s3", self.region)),
            ("proto", format!("={}", self.scheme)),
            ("connect-timeout", "20".into()),
            // A large track takes long, but one that stands still is given up.
            ("max-time", "3600".into()),
            ("speed-limit", "1000".into()),
            ("speed-time", "60".into()),
            ("write-out", format!("{MARK}%{{http_code}} %{{exitcode}}\n")),
        ];
        let mut step = String::new();
        for (option, value) in common.iter().chain(options) {
            let _ = writeln!(step, "{option} = \"{}\"", escaped(value));
        }
        // A bracket in a file's name is a bracket.
        step.push_str("globoff\n");
        step
    }
}

/// A file on its way from there. Whoever drops it does not want the rest.
pub struct Coming {
    curl: Child,
    /// What is here and was not read yet.
    first: Vec<u8>,
}

impl Read for Coming {
    fn read(&mut self, part: &mut [u8]) -> io::Result<usize> {
        if !self.first.is_empty() {
            let count = self.first.len().min(part.len());
            part[..count].copy_from_slice(&self.first[..count]);
            self.first.drain(..count);
            return Ok(count);
        }
        let out = self.curl.stdout.as_mut().expect("it was asked for");
        let count = out.read(part)?;
        if count == 0 && !part.is_empty() && !self.curl.wait()?.success() {
            return Err(io::Error::other("The file broke off."));
        }
        Ok(count)
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = self.curl.kill();
        let _ = self.curl.wait();
    }
}

fn missing(_: io::Error) -> String {
    "The server needs the program curl to copy to S3.".into()
}

/// What S3 said, and 0 if it did not get to say all of it: a file can break off
/// after a good start.
fn status_in(said: &str) -> u16 {
    // On Windows, curl ends lines its own way when files go elsewhere.
    match said.trim_end().split_once(' ') {
        Some((status, "0")) => status.parse().unwrap_or(0),
        Some((status, _)) if status != "200" => status.parse().unwrap_or(0),
        _ => 0,
    }
}

/// Several steps, one after the other.
fn together(steps: impl Iterator<Item = String>) -> String {
    steps.collect::<Vec<_>>().join("next\n")
}

/// How many of the files made it, and what went wrong with the next one. `deed`
/// is what was tried, and `answer` has what was said about one of them.
fn arrived(
    wanted: usize,
    said: Result<Vec<(u16, String)>, String>,
    deed: &str,
    answer: impl Fn(usize) -> String,
) -> (usize, Option<String>) {
    let said = match said {
        Ok(said) => said,
        Err(problem) => return (0, Some(problem)),
    };
    let good = said.iter().take_while(|(status, _)| *status == 200).count();
    let problem = match said.get(good) {
        Some((status, text)) => Some(explain(*status, &(answer(good) + text), deed)),
        None => (good < wanted).then(|| explain(0, "", deed)),
    };
    (good, problem)
}

/// What stands in the first of these tags, in plain letters.
fn field(answer: &str, tag: &str) -> Option<String> {
    let (_, rest) = answer.split_once(&format!("<{tag}>"))?;
    let (text, _) = rest.split_once(&format!("</{tag}>"))?;
    let mut plain = String::new();
    let mut parts = text.split('&');
    plain.push_str(parts.next()?);
    for part in parts {
        let (code, after) = part.split_once(';')?;
        plain.push(match code {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = code.strip_prefix('#')?;
                let number = match number.strip_prefix('x') {
                    Some(digits) => u32::from_str_radix(digits, 16),
                    None => number.parse(),
                };
                char::from_u32(number.ok()?)?
            }
        });
        plain.push_str(after);
    }
    Some(plain)
}

/// A value for curl's settings file, between quotes.
fn escaped(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// A name as it goes in an address, exactly the way S3 signs it. What is in `keep`
/// stays as it is.
fn encoded(name: &str, keep: &str) -> String {
    name.bytes().fold(String::new(), |mut text, byte| {
        if byte.is_ascii_alphanumeric()
            || b"-_.~".contains(&byte)
            || keep.as_bytes().contains(&byte)
        {
            text.push(byte.into());
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
        text
    })
}

/// What to have the rest of a list begin after, once this was the `last` in it. S3 gives a token
/// for that, but it often has a plus in it, and curl 8.14, which a Raspberry Pi has, signs one in a
/// question wrongly. So this has none: it is a name from just before the first plus, and what is
/// between the two comes once more. There is nothing like that if the plus is in the `start`
/// that all of them have.
fn after(last: &str, start: &str) -> Option<String> {
    match last.split_once('+') {
        None => Some(last.into()),
        // In the order of names, a star is the last thing before a plus.
        Some((before, _)) if before.len() >= start.len() => Some(format!("{before}*")),
        Some(_) => None,
    }
}

/// How the words for a key that may not do something begin.
const MAY_NOT: &str = "The server's keys may not";

/// Whether a problem is that the key may not do that, and not that it went wrong this time.
pub fn is_forbidden(problem: &str) -> bool {
    problem.starts_with(MAY_NOT)
}

/// What S3 means by a refusal, for a person who wanted to do this `deed`.
fn explain(status: u16, answer: &str, deed: &str) -> String {
    let code = field(answer, "Code").unwrap_or_default();
    let words = match (status, code.as_str()) {
        (0, _) => "S3 could not be reached. Is the server online?",
        (_, "NoSuchBucket") => "There is no bucket with that name.",
        (_, "InvalidAccessKeyId" | "SignatureDoesNotMatch") => {
            "S3 does not know the server's keys."
        }
        (_, "RequestTimeTooSkewed") => "The clock of the server is wrong, so S3 refuses its files.",
        (_, "PermanentRedirect" | "AuthorizationHeaderMalformed") | (301 | 307, _) => {
            "The bucket is in another region."
        }
        (403, _) => return format!("{MAY_NOT} {deed} that bucket."),
        _ => return format!("S3 could not do it, with error {status}."),
    };
    words.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Keys {
        Keys {
            id: "AKID".into(),
            secret: "se\"cr\\et".into(),
        }
    }

    #[test]
    fn keys_are_found_where_amazons_tools_keep_them() {
        let file = "[other]\naws_access_key_id = no\naws_secret_access_key = no\n\n\
                    [default]\naws_access_key_id=AKID\naws_secret_access_key = se\"cr\\et\n\
                    [more]\naws_access_key_id = no\n";
        assert!(keys_in(file) == Some(keys()));
        for bad in [
            "",
            "[default]\naws_access_key_id = AKID",
            "aws_access_key_id = AKID",
        ] {
            assert!(keys_in(bad).is_none(), "{bad}");
        }
        // Whatever this computer has, looking does not fail.
        let _ = Access::of_this_computer();
    }

    #[test]
    fn nothing_but_the_named_file_can_be_removed() {
        let access = Access {
            keys: Some(keys()),
            // Nobody answers there, so it would say something else if it asked.
            endpoint: Some("http://127.0.0.1:1".into()),
        };
        let bucket = Bucket::new("mine", "eu-west-1", &access).unwrap();
        for bad in ["", "a/../b", "a/./b", "a//b", "/a", "a/", ".."] {
            let (gone, problem) = bucket.remove(&["fine".into(), bad.into()]);
            assert_eq!(gone, 0);
            assert!(problem.unwrap().contains("safely"), "{bad}");
        }
        let (_, problem) = bucket.remove(&["a/..b/c d".into()]);
        assert!(!problem.unwrap().contains("safely"));
    }

    #[test]
    fn files_only_go_where_nobody_can_listen_in() {
        let with = |endpoint: Option<&str>| {
            let endpoint = endpoint.map(Into::into);
            let keys = Some(keys());
            Bucket::new("mine", "eu-west-1", &Access { keys, endpoint }).map(|b| b.address)
        };
        assert_eq!(
            with(None).unwrap(),
            "https://s3.eu-west-1.amazonaws.com/mine"
        );
        let other = with(Some("https://storage.example/")).unwrap();
        assert_eq!(other, "https://storage.example/mine");
        assert!(with(Some("http://127.0.0.1:9000")).is_ok());
        for bad in [
            "http://storage.example",
            "ftp://127.0.0.1",
            "http://localhost.example",
        ] {
            assert!(with(Some(bad)).unwrap_err().contains("https://"), "{bad}");
        }
        assert!(Bucket::new("mine", "eu-west-1", &Access::default()).is_err());
    }

    #[test]
    fn what_curl_is_told_cannot_be_misread() {
        let access = Access {
            keys: Some(keys()),
            endpoint: None,
        };
        let bucket = Bucket::new("mine", "eu-west-1", &access).unwrap();
        let step = bucket.step(
            &encoded("a b/ü(1).hlx", "/"),
            &[("output", "C:\\a \"b\"".into())],
        );
        assert!(step.contains("/mine/a%20b/%C3%BC%281%29.hlx\"\n"), "{step}");
        assert!(step.contains("output = \"C:\\\\a \\\"b\\\"\"\n"), "{step}");
        assert!(step.contains("user = \"AKID:se\\\"cr\\\\et\"\n"), "{step}");
        let both = together([step.clone(), step].into_iter());
        assert_eq!(both.matches("next\n").count(), 1);
        assert_eq!(both.matches("proto = \"=https\"\n").count(), 2);
    }

    #[test]
    fn lists_are_read_as_they_are_meant() {
        let list = "<Key>a &amp; b&#39;&#x41;&lt;&gt;&quot;&apos;.hlx</Key><Size>12</Size>";
        assert_eq!(field(list, "Key").unwrap(), "a & b'A<>\"'.hlx");
        assert_eq!(field(list, "Size").unwrap(), "12");
        for bad in [
            "<Key>&nbsp;</Key>",
            "<Key>&#x110000;</Key>",
            "<Key>&amp</Key>",
            "<Key>a",
        ] {
            assert_eq!(field(bad, "Key"), None, "{bad}");
        }
    }

    #[test]
    fn a_list_goes_on_without_a_plus() {
        assert_eq!(after("b/A", "b/").unwrap(), "b/A");
        let name = after("b/A+B+C", "b/").unwrap();
        assert_eq!(name, "b/A*");
        assert!("b/A" < &*name && &*name < "b/A+");
        assert_eq!(after("b/+", "b/").unwrap(), "b/*");
        assert_eq!(after("my+pedal/b/A", "my+pedal/b/"), None);
    }

    #[test]
    fn a_file_that_breaks_off_has_not_arrived() {
        assert_eq!(status_in("200 0"), 200);
        assert_eq!(status_in("200 0\r"), 200);
        assert_eq!(status_in("200 18"), 0);
        assert_eq!(status_in("403 22"), 403);
        assert_eq!(status_in("000 7"), 0);
        assert_eq!(status_in("200"), 0);
    }

    #[test]
    fn refusals_are_explained() {
        let said = |status, code| {
            explain(
                status,
                &format!("<Error><Code>{code}</Code></Error>"),
                "list",
            )
        };
        for (status, code, words) in [
            (0, "", "online"),
            (404, "NoSuchBucket", "no bucket"),
            (403, "InvalidAccessKeyId", "does not know"),
            (403, "SignatureDoesNotMatch", "does not know"),
            (403, "RequestTimeTooSkewed", "clock"),
            (403, "AccessDenied", "may not list that"),
            (301, "PermanentRedirect", "another region"),
            (400, "AuthorizationHeaderMalformed", "another region"),
            (503, "SlowDown", "error 503"),
        ] {
            assert!(said(status, code).contains(words), "{status} {code}");
        }
    }
}
