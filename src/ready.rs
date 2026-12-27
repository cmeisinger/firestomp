//! Answers that stay the same, made ready once instead of for every phone that asks.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Serialize;

/// Contents with their tag. A phone that kept them from before sends the tag
/// back, and is told that it still has the right ones.
#[derive(Clone)]
struct Version {
    contents: Bytes,
    tag: HeaderValue,
}

impl Version {
    fn new(contents: Bytes) -> Self {
        let tag = tag(&contents);
        Self { contents, tag }
    }
}

/// An answer that is always the same.
#[derive(Clone)]
pub struct Ready {
    kind: &'static str,
    plain: Version,
    /// For whoever can unpack it, if that saves anything.
    packed: Option<Version>,
}

impl Ready {
    /// Just as it is: for pictures, which are packed already.
    pub fn new(kind: &'static str, contents: impl Into<Bytes>) -> Self {
        Self {
            kind,
            plain: Version::new(contents.into()),
            packed: None,
        }
    }

    /// Packed too, which takes a moment. Text gets several times smaller.
    pub fn packed(kind: &'static str, contents: impl Into<Bytes>) -> Self {
        let mut ready = Self::new(kind, contents);
        let packed = pack(&ready.plain.contents);
        if packed.len() < ready.plain.contents.len() {
            ready.packed = Some(Version::new(packed.into()));
        }
        ready
    }

    /// A list or the like, for the app to read.
    pub fn json(value: &impl Serialize) -> Self {
        let text = serde_json::to_vec(value).expect("lists are plain data");
        Self::packed("application/json", text)
    }

    /// What to send to somebody who asks with these headers.
    pub fn answer(&self, asked: &HeaderMap) -> Response {
        let packed = self.packed.as_ref().filter(|_| can_unpack(asked));
        let version = packed.unwrap_or(&self.plain);
        let mut response = if asked.get(header::IF_NONE_MATCH) == Some(&version.tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            version.contents.clone().into_response()
        };
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(self.kind));
        headers.insert(header::ETAG, version.tag.clone());
        if self.packed.is_some() {
            headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        }
        if packed.is_some() {
            headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
        response
    }
}

/// A tag that is another one as soon as the contents are.
pub fn tag(contents: &[u8]) -> HeaderValue {
    let mut hasher = DefaultHasher::new();
    contents.hash(&mut hasher);
    HeaderValue::from_str(&format!("\"{:016x}\"", hasher.finish())).expect("plain digits")
}

fn pack(contents: &[u8]) -> Vec<u8> {
    let mut packer = GzEncoder::new(Vec::new(), Compression::default());
    packer
        .write_all(contents)
        .and_then(|()| packer.finish())
        .expect("memory takes everything")
}

/// Whether they take gzip, as every browser does. "gzip;q=0" is a no.
fn can_unpack(asked: &HeaderMap) -> bool {
    let ways = asked.get_all(header::ACCEPT_ENCODING).iter();
    ways.filter_map(|ways| ways.to_str().ok())
        .flat_map(|ways| ways.split(','))
        .any(|way| {
            let (name, weight) = way.split_once(';').unwrap_or((way, "q=1"));
            let weight = weight.trim().strip_prefix("q=").unwrap_or("1");
            name.trim().eq_ignore_ascii_case("gzip")
                && weight.parse::<f32>().is_ok_and(|weight| weight > 0.0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepting(ways: &'static str) -> HeaderMap {
        HeaderMap::from_iter([(header::ACCEPT_ENCODING, HeaderValue::from_static(ways))])
    }

    #[test]
    fn only_who_can_unpack_gets_it_packed() {
        for ways in ["gzip", "br, gzip", "GZIP;q=0.5, br", "deflate,gzip ; q=1"] {
            assert!(can_unpack(&accepting(ways)), "{ways}");
        }
        for ways in ["", "br", "gzip;q=0", "gzip; q=0.0, br", "x-gzip-not"] {
            assert!(!can_unpack(&accepting(ways)), "{ways}");
        }
        assert!(!can_unpack(&HeaderMap::new()));
    }

    #[test]
    fn what_does_not_get_smaller_is_not_packed() {
        assert!(Ready::packed("text/plain", "ab").packed.is_none());
        assert!(
            Ready::packed("text/plain", "ab".repeat(100))
                .packed
                .is_some()
        );
        assert!(Ready::new("image/png", "ab".repeat(100)).packed.is_none());
    }
}
