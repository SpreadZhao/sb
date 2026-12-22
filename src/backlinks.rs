//! Reverse link indexing (full-repository snapshot and streaming single-target lookup).
use crate::{
    markdown::events,
    vault::{SITE, content_file, is_note, note_url, read_file_reused, request_path, url_path},
};
use pulldown_cmark::{Event, Tag};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
use walkdir::WalkDir;

/// Keys and sources are browser URL paths. The snapshot only contains links
/// between notes present in the repository at scan time.
#[derive(Default)]
pub struct Backlinks(BTreeMap<String, BTreeSet<String>>);

fn is_uri_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
}

fn contains_ascii_case_insensitive(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Fast byte prefilter before running Markdown parsing for a single backlink target.
/// For plain URI-unreserved ASCII filenames (the common case), the filename appears
/// verbatim in any standard Markdown link; for filenames with spaces, symbols, or
/// non-ASCII characters, fall back to checking for any `.md` reference so percent-
/// encoded, entity-encoded, or escaped links are never missed.
fn might_link_to(markdown: &str, target_file_name: Option<&str>) -> bool {
    match target_file_name {
        Some(name) if name.bytes().all(is_uri_unreserved) => markdown.contains(name),
        _ => contains_ascii_case_insensitive(markdown.as_bytes(), b".md"),
    }
}

impl Backlinks {
    pub fn scan(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let mut notes = BTreeSet::new();
        let mut incoming = BTreeMap::<String, BTreeSet<String>>::new();
        let mut markdown = String::new();
        for entry in WalkDir::new(&root)
            .into_iter()
            .filter_entry(|e| !e.file_name().eq_ignore_ascii_case(".git"))
        {
            let entry = entry?;
            if entry.file_type().is_dir() || !is_note(entry.path()) {
                continue;
            }
            let relative = entry.path().strip_prefix(&root).expect("walked from root");
            let file = match content_file(&root, relative) {
                Ok(path) => path,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let source = note_url(relative)?;
            let source_path = source.path().to_owned();
            read_file_reused(&file, &mut markdown)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
            for event in events(&markdown) {
                if let Event::Start(Tag::Link { dest_url, .. }) = event
                    && let Ok(target) = source.join(&dest_url)
                    && target.origin() == SITE.origin()
                    && let Ok(path) = request_path(target.path())
                    && is_note(&path)
                    && let Ok(key) = url_path(&path)
                {
                    incoming.entry(key).or_default().insert(source_path.clone());
                }
            }
            notes.insert(source_path);
        }
        incoming.retain(|url, _| notes.contains(url));
        Ok(Self(incoming))
    }

    /// Stream notes using a single reused read buffer to find all notes linking to `target_url`,
    /// excluding self-links. Returns browser URL paths in deterministic sorted order.
    pub fn sources_for(root: &Path, target_url: &str) -> io::Result<Vec<String>> {
        let root = root.canonicalize()?;
        let target_relative = request_path(target_url)?;
        if !is_note(&target_relative) || content_file(&root, &target_relative).is_err() {
            return Ok(Vec::new());
        }
        let target_key = url_path(&target_relative)?;
        let target_file_name = target_relative.file_name().and_then(|n| n.to_str());

        let mut sources = Vec::new();
        let mut markdown = String::new();
        for entry in WalkDir::new(&root)
            .into_iter()
            .filter_entry(|e| !e.file_name().eq_ignore_ascii_case(".git"))
        {
            let entry = entry?;
            if entry.file_type().is_dir() || !is_note(entry.path()) {
                continue;
            }
            let relative = entry.path().strip_prefix(&root).expect("walked from root");
            let file = match content_file(&root, relative) {
                Ok(path) => path,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let source = note_url(relative)?;
            if source.path() == target_key {
                continue;
            }
            read_file_reused(&file, &mut markdown)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
            if !might_link_to(&markdown, target_file_name) {
                continue;
            }
            let links_to_target = events(&markdown).any(|event| {
                matches!(
                    event,
                    Event::Start(Tag::Link { dest_url, .. })
                        if source
                            .join(&dest_url)
                            .is_ok_and(|target| {
                                target.origin() == SITE.origin()
                                    && request_path(target.path())
                                        .ok()
                                        .filter(|path| is_note(path))
                                        .and_then(|path| url_path(&path).ok())
                                        .is_some_and(|key| key == target_key)
                            })
                )
            });
            if links_to_target {
                sources.push(source.path().to_owned());
            }
        }
        sources.sort();
        Ok(sources)
    }

    pub fn sources(&self, url_path: &str) -> impl Iterator<Item = &str> {
        self.0
            .get(url_path)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }
}
