//! Pure feed parsing and normalization. No I/O: bytes in, items out.
//!
//! Every adapter produces `RawItem`s; `normalize` then canonicalises the URL,
//! strips markup and clamps the timestamp before anything reaches the store.

use chrono::NaiveDate;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::store::Item;

/// One entry as an adapter found it, before cleanup.
#[derive(Debug, Clone, PartialEq)]
pub struct RawItem {
    pub title: String,
    pub url: String,
    pub summary: String,
    pub published_at_ms: Option<i64>,
}

const MAX_ENTRIES: usize = 30;
const MAX_CISA_ENTRIES: usize = 25;
const MAX_TITLE_CHARS: usize = 200;
const MAX_SUMMARY_CHARS: usize = 280;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Parse one source body. `kind` is `rss`, `atom`, `hn` or `cisa`.
pub fn parse(kind: &str, bytes: &[u8]) -> Result<Vec<RawItem>, String> {
    match kind {
        "rss" | "atom" => parse_feed(bytes),
        "hn" => parse_hn(bytes),
        "cisa" => parse_cisa(bytes),
        other => Err(format!("unknown feed kind: {other}")),
    }
}

fn parse_feed(bytes: &[u8]) -> Result<Vec<RawItem>, String> {
    let feed = feed_rs::parser::parse(bytes).map_err(|err| format!("cannot parse feed: {err}"))?;
    let mut items = Vec::new();
    for entry in feed.entries.into_iter().take(MAX_ENTRIES) {
        let Some(url) = entry_link(&entry) else {
            continue;
        };
        let title = entry.title.map(|text| text.content).unwrap_or_default();
        let summary = entry
            .summary
            .map(|text| text.content)
            .or_else(|| entry.content.and_then(|content| content.body))
            .unwrap_or_default();
        let published_at_ms = entry
            .published
            .as_ref()
            .or(entry.updated.as_ref())
            .map(|date| date.timestamp().as_millisecond());
        items.push(RawItem {
            title,
            url,
            summary,
            published_at_ms,
        });
    }
    Ok(items)
}

/// The alternate link, falling back to an untyped link and then the first one.
fn entry_link(entry: &feed_rs::model::Entry) -> Option<String> {
    entry
        .links
        .iter()
        .find(|link| link.rel.as_deref() == Some("alternate"))
        .or_else(|| entry.links.iter().find(|link| link.rel.is_none()))
        .or_else(|| entry.links.first())
        .map(|link| link.href.clone())
}

#[derive(Debug, Deserialize)]
struct HnFeed {
    #[serde(default)]
    hits: Vec<HnHit>,
}

#[derive(Debug, Deserialize)]
struct HnHit {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(
        rename = "objectID",
        default,
        deserialize_with = "deserialize_string_or_number"
    )]
    object_id: String,
    #[serde(rename = "created_at_i", default)]
    created_at_i: Option<i64>,
    #[serde(default)]
    points: Option<i64>,
    #[serde(rename = "num_comments", default)]
    num_comments: Option<i64>,
}

/// Algolia sends HN ids as strings; accept a bare number too.
fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Text(String),
        Number(i64),
    }

    Ok(match Id::deserialize(deserializer)? {
        Id::Text(text) => text,
        Id::Number(number) => number.to_string(),
    })
}

fn parse_hn(bytes: &[u8]) -> Result<Vec<RawItem>, String> {
    let feed: HnFeed =
        serde_json::from_slice(bytes).map_err(|err| format!("cannot parse HN JSON: {err}"))?;
    let mut items = Vec::new();
    for hit in feed.hits.into_iter().take(MAX_ENTRIES) {
        let Some(title) = hit.title.filter(|title| !title.trim().is_empty()) else {
            continue;
        };
        let url = hit
            .url
            .unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={}", hit.object_id));
        let points = hit.points.unwrap_or(0);
        let comments = hit.num_comments.unwrap_or(0);
        items.push(RawItem {
            title,
            url,
            summary: format!("{points} points · {comments} comments"),
            published_at_ms: hit.created_at_i.map(|secs| secs.saturating_mul(1000)),
        });
    }
    Ok(items)
}

#[derive(Debug, Deserialize)]
struct CisaFeed {
    #[serde(default)]
    vulnerabilities: Vec<CisaVulnerability>,
}

#[derive(Debug, Deserialize)]
struct CisaVulnerability {
    #[serde(rename = "cveID")]
    cve_id: String,
    #[serde(rename = "vendorProject")]
    vendor_project: String,
    product: String,
    #[serde(rename = "vulnerabilityName")]
    vulnerability_name: String,
    #[serde(rename = "shortDescription")]
    short_description: String,
    #[serde(rename = "dateAdded")]
    date_added: String,
}

fn parse_cisa(bytes: &[u8]) -> Result<Vec<RawItem>, String> {
    let feed: CisaFeed =
        serde_json::from_slice(bytes).map_err(|err| format!("cannot parse CISA JSON: {err}"))?;
    let mut vulnerabilities = feed.vulnerabilities;
    vulnerabilities.sort_by(|a, b| b.date_added.cmp(&a.date_added));

    let mut items = Vec::new();
    for vuln in vulnerabilities.into_iter().take(MAX_CISA_ENTRIES) {
        items.push(RawItem {
            title: format!("{}: {}", vuln.cve_id, vuln.vulnerability_name),
            url: format!("https://nvd.nist.gov/vuln/detail/{}", vuln.cve_id),
            summary: format!(
                "{} {}: {}",
                vuln.vendor_project, vuln.product, vuln.short_description
            ),
            published_at_ms: date_added_ms(&vuln.date_added),
        });
    }
    Ok(items)
}

/// `dateAdded` is a calendar day; midnight UTC is the published instant.
fn date_added_ms(value: &str) -> Option<i64> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

/// Canonicalise, clean text, clamp the clock. `None` means drop the item.
pub fn normalize(source_id: &str, weight: f64, raw: RawItem, fetched_at_ms: i64) -> Option<Item> {
    let url = canonical_url(&raw.url)?;
    let title = clean_text(&raw.title, MAX_TITLE_CHARS);
    if title.is_empty() {
        return None;
    }
    let summary = clean_text(&raw.summary, MAX_SUMMARY_CHARS);
    let published_at_ms = raw
        .published_at_ms
        .unwrap_or(fetched_at_ms)
        .min(fetched_at_ms + DAY_MS);

    Some(Item {
        id: sha256_hex(&url),
        source: source_id.to_string(),
        title,
        url,
        summary,
        published_at_ms,
        age_sec: 0,
        weight,
    })
}

/// https only, lowercase host, no fragment, tracking params dropped, query sorted.
pub fn canonical_url(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    url.set_fragment(None);
    if let Some(host) = url.host_str() {
        let lower = host.to_ascii_lowercase();
        if lower != host {
            url.set_host(Some(&lower)).ok()?;
        }
    }

    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !is_tracking_param(key))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        url.set_query(None);
    } else {
        let mut query = url.query_pairs_mut();
        query.clear();
        query.extend_pairs(pairs);
    }

    Some(url.to_string())
}

fn is_tracking_param(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.starts_with("utm_") || matches!(key.as_str(), "ref" | "source" | "fbclid" | "gclid")
}

/// Strip tags, decode entities, collapse whitespace, cut on a char boundary.
fn clean_text(input: &str, max_chars: usize) -> String {
    let stripped = strip_tags(input);
    let decoded = html_escape::decode_html_entities(&stripped);
    let collapsed = collapse_whitespace(&decoded);
    truncated(&collapsed, max_chars)
}

/// Tags become a space so adjacent blocks do not fuse into one word.
fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncated(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn sha256_hex(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = include_str!("../tests/fixtures/feeds/rss.xml");
    const ATOM: &str = include_str!("../tests/fixtures/feeds/atom.xml");
    const HN: &str = include_str!("../tests/fixtures/feeds/hn.json");
    const CISA: &str = include_str!("../tests/fixtures/feeds/cisa.json");
    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn parses_rss_with_alternate_links_and_summaries() {
        let items = parse("rss", RSS.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "First post & more");
        assert_eq!(items[0].url, "https://example.com/one?b=2&a=1");
        assert!(items[0].summary.contains("<p>"));
        assert_eq!(items[0].published_at_ms, Some(1_700_000_000_000));
    }

    #[test]
    fn parses_atom_and_prefers_published_then_updated() {
        let items = parse("atom", ATOM.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://example.org/alpha");
        assert_eq!(items[0].published_at_ms, Some(1_690_115_200_000));
        assert_eq!(items[1].published_at_ms, Some(1_685_577_600_000));
    }

    #[test]
    fn parses_hn_and_falls_back_to_the_item_page() {
        let items = parse("hn", HN.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://example.com/story");
        assert_eq!(items[0].summary, "120 points · 45 comments");
        assert_eq!(items[0].published_at_ms, Some(1_700_000_000_000));
        assert_eq!(items[1].url, "https://news.ycombinator.com/item?id=999");
        assert_eq!(items[1].summary, "0 points · 0 comments");
    }

    #[test]
    fn hn_accepts_a_numeric_object_id() {
        let body = br#"{"hits":[{"objectID":42,"title":"T","url":null}]}"#;
        let items = parse("hn", body).unwrap();
        assert_eq!(items[0].url, "https://news.ycombinator.com/item?id=42");
    }

    #[test]
    fn parses_cisa_newest_first_with_nvd_links() {
        let items = parse("cisa", CISA.as_bytes()).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].title, "CVE-2024-0003: Newest Vulnerability");
        assert_eq!(items[0].summary, "Acme Server: a very bad bug");
        assert_eq!(
            items[0].url,
            "https://nvd.nist.gov/vuln/detail/CVE-2024-0003"
        );
        assert_eq!(items[0].published_at_ms, Some(1_704_240_000_000));
        assert_eq!(items[2].title, "CVE-2024-0001: Oldest Vulnerability");
    }

    #[test]
    fn canonical_url_drops_tracking_and_sorts_query() {
        let canonical =
            canonical_url("HTTPS://Example.COM/Path?utm_source=x&b=2&a=1&fbclid=z#fragment")
                .unwrap();
        assert_eq!(canonical, "https://example.com/Path?a=1&b=2");
    }

    #[test]
    fn canonical_url_drops_fragment_and_empty_query() {
        assert_eq!(
            canonical_url("https://example.com/a?ref=hn#top").unwrap(),
            "https://example.com/a"
        );
    }

    #[test]
    fn canonical_url_requires_https() {
        assert!(canonical_url("http://example.com/a").is_none());
        assert!(canonical_url("ftp://example.com/a").is_none());
        assert!(canonical_url("not a url").is_none());
    }

    #[test]
    fn normalize_strips_markup_and_decodes_entities() {
        let item = normalize(
            "rss",
            1.0,
            RawItem {
                title: "  <b>Hello</b>   &amp;  world ".to_string(),
                url: "https://example.com/a".to_string(),
                summary: "<p>One&nbsp;two &mdash; three</p>".to_string(),
                published_at_ms: None,
            },
            NOW,
        )
        .unwrap();
        assert_eq!(item.title, "Hello & world");
        assert_eq!(item.summary, "One two — three");
        assert_eq!(item.published_at_ms, NOW);
    }

    #[test]
    fn normalize_clamps_future_and_truncates_on_a_char_boundary() {
        let item = normalize(
            "rss",
            1.0,
            RawItem {
                title: "é".repeat(300),
                url: "https://example.com/a".to_string(),
                summary: "z".repeat(400),
                published_at_ms: Some(NOW + 48 * 60 * 60 * 1000),
            },
            NOW,
        )
        .unwrap();
        assert_eq!(item.published_at_ms, NOW + DAY_MS);
        assert_eq!(item.title.chars().count(), MAX_TITLE_CHARS);
        assert_eq!(item.summary.chars().count(), MAX_SUMMARY_CHARS);
    }

    #[test]
    fn normalize_rejects_http_urls() {
        assert!(
            normalize(
                "rss",
                1.0,
                RawItem {
                    title: "Title".to_string(),
                    url: "http://example.com/a".to_string(),
                    summary: String::new(),
                    published_at_ms: None,
                },
                NOW,
            )
            .is_none()
        );
    }

    #[test]
    fn normalize_rejects_empty_titles() {
        assert!(
            normalize(
                "rss",
                1.0,
                RawItem {
                    title: "   ".to_string(),
                    url: "https://example.com/a".to_string(),
                    summary: String::new(),
                    published_at_ms: None,
                },
                NOW,
            )
            .is_none()
        );
    }

    #[test]
    fn normalized_id_is_the_canonical_url_hash() {
        let raw = RawItem {
            title: "Same".to_string(),
            url: "https://example.com/a?utm_source=x".to_string(),
            summary: String::new(),
            published_at_ms: None,
        };
        let first = normalize("rss", 1.0, raw.clone(), NOW).unwrap();
        let second = normalize("rss", 1.0, raw, NOW).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.id.len(), 64);
        assert_eq!(first.url, "https://example.com/a");
    }
}
