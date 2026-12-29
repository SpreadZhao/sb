//! Shared search for local notebooks and provider-backed files.
mod index;
pub use index::Index;

use regex::{Regex, RegexBuilder};
use serde::Serialize;
use serde_json::Value;
use std::{cmp::Ordering, collections::BinaryHeap, path::Path};

const MAX_HITS: usize = 50;

#[derive(Serialize)]
struct Excerpt {
    line: usize,
    before: String,
    matched: String,
    after: String,
}

#[derive(Serialize)]
struct Hit {
    path: String,
    url: String,
    // Positions in Unicode scalar values, corresponding to Array.from(path) in the browser.
    #[serde(flatten)]
    found: Found,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Found {
    Path { marks: Vec<usize> },
    Yaml { field: Vec<Value>, excerpt: Excerpt },
    Body { excerpt: Excerpt },
}

#[derive(Default, Serialize)]
pub struct Results {
    total: usize,
    hits: Vec<Hit>,
}

/// Ordered so the worst kept rank sits at the top of a max-heap (`BinaryHeap`).
struct RankedHit {
    rank: (u8, usize),
    hit: Hit,
}

impl RankedHit {
    fn key(&self) -> ((u8, usize), &str) {
        (self.rank, self.hit.path.as_str())
    }
}

impl PartialEq for RankedHit {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for RankedHit {}

impl PartialOrd for RankedHit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedHit {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(&other.key())
    }
}

fn filename_match(path: &str, needle: &str, literal: &Regex) -> Option<(u8, Vec<usize>)> {
    let name = path.rsplit('/').next()?;
    let stem = Path::new(name).file_stem()?.to_str()?;
    let directory_len = path.len() - name.len();
    for (candidate, base) in [(name, directory_len), (path, 0)] {
        if let Some(m) = literal.find(candidate) {
            let tier = if base == directory_len {
                match (m.start(), m.end()) {
                    (0, end) if end == stem.len() || end == name.len() => 0,
                    (0, _) => 1,
                    _ => 2,
                }
            } else {
                3
            };
            let start = path[..base + m.start()].chars().count();
            return Some((tier, (start..start + m.as_str().chars().count()).collect()));
        }
    }
    for (candidate, base, tier) in [(name, directory_len, 4), (path, 0, 6)] {
        let mut chars = candidate.chars().enumerate();
        let offset = path[..base].chars().count();
        let marks: Option<Vec<_>> = needle
            .chars()
            .map(|q| {
                chars
                    .find(|(_, c)| c.to_lowercase().eq(q.to_lowercase()))
                    .map(|(i, _)| offset + i)
            })
            .collect();
        if let Some(marks) = marks {
            return Some((tier, marks));
        }
    }
    None
}

fn excerpt(source: &str, literal: &Regex) -> Option<Excerpt> {
    let m = literal.find(source)?;
    let before = source[..m.start()].rsplit('\n').next()?.trim_start();
    let after = source[m.end()..].split('\n').next()?.trim_end();
    let start = before.char_indices().rev().nth(33).map(|(i, _)| i);
    let end = after.char_indices().nth(76).map(|(i, _)| i);
    Some(Excerpt {
        line: source.as_bytes()[..m.start()]
            .iter()
            .filter(|&&c| c == b'\n')
            .count()
            + 1,
        before: match start {
            Some(i) if i > 0 => format!("…{}", &before[i..]),
            _ => before.to_owned(),
        },
        matched: m.as_str().to_owned(),
        after: match end {
            Some(i) => format!("{}…", &after[..i]),
            None => after.to_owned(),
        },
    })
}

// Field components are strings for mapping keys and numbers for sequence indexes.
fn yaml_match(value: &Value, field: &mut Vec<Value>, literal: &Regex) -> Option<Found> {
    let mut child = |key: Value, value: &Value| {
        field.push(key);
        let found = yaml_match(value, field, literal);
        field.pop();
        found
    };
    let snippet = match value {
        Value::Object(map) => return map.iter().find_map(|(k, v)| child(k.as_str().into(), v)),
        Value::Array(list) => {
            return list
                .iter()
                .enumerate()
                .find_map(|(i, v)| child(i.into(), v));
        }
        Value::String(s) => excerpt(s, literal),
        scalar => excerpt(&scalar.to_string(), literal),
    }?;
    Some(Found::Yaml {
        field: field.clone(),
        excerpt: snippet,
    })
}

/// Find the end byte offset of a leading YAML metadata block without invoking Markdown parsing.
fn raw_frontmatter_end(source: &str) -> usize {
    let trimmed = source.trim_start_matches('\u{feff}');
    let bom = source.len() - trimmed.len();
    let Some(rest) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return 0;
    };
    let mut offset = source.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        let bare = line.trim_end_matches(['\r', '\n']);
        if bare == "---" || bare == "..." {
            return offset;
        }
    }
    0.max(bom)
}

fn note_match(source: &str, literal: &Regex) -> Option<Found> {
    let has_frontmatter = source.trim_start_matches('\u{feff}').starts_with("---");
    // Skip Markdown and YAML parsing completely when the needle cannot match raw text
    // and frontmatter contains no YAML escape or folded-block indicators.
    if !literal.is_match(source) {
        if !has_frontmatter {
            return None;
        }
        let header_end = raw_frontmatter_end(source);
        if header_end == 0 || !source[..header_end].contains(['\\', '\'', '>', '|']) {
            return None;
        }
    }
    let mut start = 0;
    if has_frontmatter {
        let mut events = sb_markdown::events(source).into_offset_iter().peekable();
        if let Some((yaml, range)) = sb_markdown::take_frontmatter(source, &mut events) {
            start = range.end;
            if let Ok(value) = serde_saphyr::from_str::<Value>(&yaml)
                && !yaml.trim().is_empty()
                && let Some(found) = yaml_match(&value, &mut Vec::new(), literal)
            {
                return Some(found);
            }
        }
    }
    let mut excerpt = excerpt(&source[start..], literal)?;
    excerpt.line += source[..start].bytes().filter(|&b| b == b'\n').count();
    Some(Found::Body { excerpt })
}

pub struct Search {
    needle: String,
    literal: Regex,
    top: BinaryHeap<RankedHit>,
    total: usize,
}

impl Search {
    pub fn new(query: &str) -> Result<Option<Self>, &'static str> {
        let needle = query.trim();
        if needle.is_empty() {
            return Ok(None);
        }
        if needle.chars().count() > 256 || needle.contains(['\n', '\r']) {
            return Err("Use a single line of up to 256 characters");
        }
        let literal = RegexBuilder::new(&regex::escape(needle))
            .case_insensitive(true)
            .build()
            .map_err(|_| "Invalid search term")?;
        Ok(Some(Self {
            needle: needle.to_owned(),
            literal,
            top: BinaryHeap::with_capacity(MAX_HITS + 1),
            total: 0,
        }))
    }

    /// Visit one visible file. Only ask for source if path matching failed.
    /// The URL callback can reject inaccessible files, including broken links.
    pub fn visit<'a>(
        &mut self,
        path: &str,
        source: impl FnOnce() -> Option<&'a str>,
        url: impl FnOnce() -> Option<String>,
    ) {
        let (tier, found) = if let Some((tier, marks)) =
            filename_match(path, &self.needle, &self.literal)
        {
            (tier, Found::Path { marks })
        } else {
            let Some(found) = source().and_then(|source| note_match(source, &self.literal)) else {
                return;
            };
            let tier = match &found {
                Found::Yaml { .. } => 7,
                Found::Body { excerpt } if excerpt.before.trim_start().starts_with('#') => 8,
                _ => 9,
            };
            (tier, found)
        };
        let Some(url) = url() else { return };
        self.total += 1;
        let candidate = RankedHit {
            rank: (tier, path.chars().count()),
            hit: Hit {
                path: path.to_owned(),
                url,
                found,
            },
        };
        if self.top.len() < MAX_HITS {
            self.top.push(candidate);
        } else if self.top.peek().is_some_and(|worst| candidate < *worst) {
            self.top.pop();
            self.top.push(candidate);
        }
    }

    pub fn finish(self) -> Results {
        Results {
            total: self.total,
            hits: self
                .top
                .into_sorted_vec()
                .into_iter()
                .map(|r| r.hit)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_fuzzy_marks_and_excerpts_preserve_unicode_and_literal_symbols() {
        let literal = Regex::new("(?i)rview").unwrap();
        let path = "café🦀/RecyclerView.md";
        let (tier, marks) = filename_match(path, "rview", &literal).unwrap();
        assert_eq!(tier, 2); // The suffix rView is contiguous here.
        assert_eq!(
            marks
                .iter()
                .map(|i| path.chars().nth(*i).unwrap())
                .collect::<String>(),
            "rView"
        );
        let (tier, _) = filename_match(
            "café🦀/ReadVolume.md",
            "rvl",
            &Regex::new("(?i)rvl").unwrap(),
        )
        .unwrap();
        assert_eq!(tier, 4);
        let snip = excerpt(
            &format!("# Title\n{}a[i]{}", "é".repeat(120), "λ".repeat(180)),
            &Regex::new(&regex::escape("a[i]")).unwrap(),
        )
        .unwrap();
        assert_eq!((snip.line, snip.matched.as_str()), (2, "a[i]"));
        assert!(snip.before.starts_with('…') && snip.after.ends_with('…'));
    }

    #[test]
    fn yaml_prefilter_still_matches_escaped_and_folded_values() {
        let escaped = "---\ntitle: \"foo\\u0042ar\"\n---\nbody\n";
        let literal = RegexBuilder::new("foobar")
            .case_insensitive(true)
            .build()
            .unwrap();
        assert!(matches!(
            note_match(escaped, &literal),
            Some(Found::Yaml { .. })
        ));
    }
}
