use super::Reader;
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use regex::{Regex, RegexBuilder};
use secondbrain::{content_file, is_note, note_url};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, sync::Arc};
use walkdir::WalkDir;

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    All,
    Files,
    Content,
}

#[derive(Deserialize)]
pub(super) struct Search {
    q: String,
    #[serde(default)]
    scope: Scope,
}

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
    marks: Vec<usize>,
    excerpt: Option<Excerpt>,
}

#[derive(Serialize)]
pub(super) struct Results {
    total: usize,
    hits: Vec<Hit>,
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
                    .find(|(_, c)| {
                        c.eq_ignore_ascii_case(&q) || c.to_lowercase().eq(q.to_lowercase())
                    })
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

fn scan(reader: &Reader, needle: &str, scope: Scope, literal: &Regex) -> Results {
    let mut hits = Vec::new();
    let entries = WalkDir::new(&reader.root)
        .into_iter()
        .filter_entry(|e| !e.file_name().eq_ignore_ascii_case(".git"));
    for entry in entries.filter_map(Result::ok) {
        if entry.file_type().is_dir() {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(&reader.root) else {
            continue;
        };
        let Some(raw_path) = relative.to_str() else {
            continue;
        };
        let path = raw_path.replace(std::path::MAIN_SEPARATOR, "/");
        let name_match = if scope == Scope::Content {
            None
        } else {
            filename_match(&path, needle, literal)
        };
        let read_body = scope != Scope::Files && is_note(relative);
        if !read_body && name_match.is_none() {
            continue;
        }
        let Ok(file) = content_file(&reader.root, relative) else {
            continue;
        };
        let text = if read_body {
            fs::read_to_string(file)
                .ok()
                .and_then(|s| excerpt(&s, literal))
        } else {
            None
        };
        if name_match.is_none() && text.is_none() {
            continue;
        }
        let Ok(url) = note_url(&reader.site, relative) else {
            continue;
        };
        let (tier, marks) = name_match.unwrap_or((5, Vec::new()));
        // A section heading or note title is usually a better entry point than a passing mention.
        let in_title = text.as_ref().is_some_and(|e| {
            let prefix = e.before.trim_start();
            prefix.starts_with('#') || prefix.starts_with("title:")
        });
        let rank = (tier, text.is_none(), !in_title, path.chars().count());
        hits.push((
            rank,
            Hit {
                path,
                url: url.path().to_owned(),
                marks,
                excerpt: text,
            },
        ));
    }
    hits.sort_unstable_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.path.cmp(&y.path)));
    let total = hits.len();
    Results {
        total,
        hits: hits.into_iter().take(50).map(|(_, hit)| hit).collect(),
    }
}

pub(super) async fn results(
    State(reader): State<Arc<Reader>>,
    Query(req): Query<Search>,
) -> Result<Json<Results>, StatusCode> {
    let needle = req.q.trim();
    if needle.is_empty() {
        return Ok(Json(Results {
            total: 0,
            hits: vec![],
        }));
    }
    if needle.chars().count() > 256 || needle.contains(['\n', '\r']) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let literal = RegexBuilder::new(&regex::escape(needle))
        .case_insensitive(true)
        .build()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let needle = needle.to_owned();
    tokio::task::spawn_blocking(move || Json(scan(&reader, &needle, req.scope, &literal)))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_fuzzy_marks_and_excerpts_preserve_unicode_and_literal_symbols() {
        let literal = Regex::new("(?i)rview").unwrap();
        let path = "研究🦀/RecyclerView.md";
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
            "研究🦀/ReadVolume.md",
            "rvl",
            &Regex::new("(?i)rvl").unwrap(),
        )
        .unwrap();
        assert_eq!(tier, 4);
        let snip = excerpt(
            &format!("# Title\n{}a[i]{}", "图".repeat(120), "中".repeat(180)),
            &Regex::new(&regex::escape("a[i]")).unwrap(),
        )
        .unwrap();
        assert_eq!((snip.line, snip.matched.as_str()), (2, "a[i]"));
        assert!(snip.before.starts_with('…') && snip.after.ends_with('…'));
    }
}
