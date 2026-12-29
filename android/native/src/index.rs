//! Ordered, bounded parallel reads on Android shared storage. The output of
//! Document::record stays byte-for-byte the same as desktop JSONL.
use crate::{content_path, document::Document, is_note};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::sync_channel,
    },
    thread,
};

const WORKERS: usize = 6;
const MAX_CACHE: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Row {
    stamp: Stamp,
    json: String,
}
type Stamp = (u64, u64, i64, i64, i64, i64);
type Records = HashMap<PathBuf, Row>;
type Directories = Vec<(PathBuf, Stamp)>;

#[derive(Deserialize, Serialize)]
struct Snapshot {
    render: String,
    directories: Directories,
    rows: Vec<(PathBuf, Row)>,
}

fn record(root: &Path, relative: &Path, fields: &[&str], old: &Records) -> io::Result<Row> {
    let path = root.join(relative);
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() {
        return Err(io::Error::other("Expected regular note"));
    }
    let stamp = stamp(&meta);
    if let Some(hit) = old.get(relative).filter(|r| r.stamp == stamp) {
        return Ok(Row {
            stamp,
            json: hit.json.clone(),
        });
    }
    let source = fs::read_to_string(path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", relative.display())))?;
    let json = serde_json::to_string(
        &Document::parse(required_source(&source, fields)).record(relative, fields)?,
    )?;
    Ok(Row { stamp, json })
}

fn stamp(meta: &fs::Metadata) -> Stamp {
    (
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

// Changes to directory entries update the parent directory. A content edit
// may not, so record() still checks each note on every new render.
fn unchanged(root: &Path, directories: &Directories) -> bool {
    let cursor = AtomicUsize::new(0);
    !directories.is_empty()
        && thread::scope(|scope| {
            let check = || {
                while let Some((dir, expected)) =
                    directories.get(cursor.fetch_add(1, Ordering::Relaxed))
                {
                    if !fs::symlink_metadata(root.join(dir))
                        .is_ok_and(|meta| meta.is_dir() && stamp(&meta) == *expected)
                    {
                        return false;
                    }
                }
                true
            };
            let tasks: Vec<_> = (0..WORKERS.min(directories.len()))
                .map(|_| scope.spawn(check))
                .collect();
            tasks.into_iter().all(|task| task.join().unwrap())
        })
}

/// A projection of path, URL, metadata and absent todos does not need a
/// Markdown body. Leave ambiguous headers and actual todo markup to Document.
fn required_source<'a>(source: &'a str, fields: &[&str]) -> &'a str {
    if fields
        .iter()
        .any(|f| !matches!(*f, "path" | "url" | "meta" | "todos"))
        || fields.contains(&"todos") && source.to_ascii_lowercase().contains("data-todo")
    {
        return source;
    }
    if !fields.contains(&"meta") {
        return "";
    }
    if !source.trim_start_matches('\u{feff}').starts_with("---") {
        return if source.trim_start().starts_with("---") {
            source
        } else {
            ""
        };
    }
    let mut lines = source.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    if first.trim_start_matches('\u{feff}').trim_end() != "---" {
        return source;
    }
    let mut end = first.len();
    for line in lines {
        end += line.len();
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return &source[..end];
        }
    }
    source
}

/// Read independent directories concurrently. Sorting component by component
/// afterwards preserves the depth-first order of WalkDir::sort_by_file_name.
fn collect_paths(root: &Path, start: &Path) -> io::Result<Option<(Vec<PathBuf>, Directories)>> {
    let mut dirs = vec![start.to_path_buf()];
    let mut paths = Vec::new();
    let mut directories = Vec::new();
    while !dirs.is_empty() {
        let mut children = Vec::new();
        let cursor = AtomicUsize::new(0);
        let regular = thread::scope(|scope| -> io::Result<bool> {
            let mut tasks = Vec::new();
            for _ in 0..WORKERS.min(dirs.len()) {
                let dirs = &dirs;
                let cursor = &cursor;
                tasks.push(scope.spawn(move || -> io::Result<_> {
                    let mut folders = Vec::new();
                    let mut files = Vec::new();
                    let mut visited = Vec::new();
                    while let Some(dir) = dirs.get(cursor.fetch_add(1, Ordering::Relaxed)) {
                        let meta = fs::symlink_metadata(dir)?;
                        if !meta.is_dir() {
                            return Ok(None);
                        }
                        visited.push((dir.strip_prefix(root).unwrap().to_owned(), stamp(&meta)));
                        for item in fs::read_dir(dir)? {
                            let item = item?;
                            if item.file_name().eq_ignore_ascii_case(".git") {
                                continue;
                            }
                            let kind = item.file_type()?;
                            if kind.is_symlink() {
                                return Ok(None);
                            }
                            if kind.is_dir() {
                                folders.push(item.path());
                            } else if kind.is_file() && is_note(Path::new(&item.file_name())) {
                                files.push(item.path().strip_prefix(root).unwrap().to_owned());
                            }
                        }
                    }
                    Ok(Some((folders, files, visited)))
                }));
            }
            let mut regular = true;
            for task in tasks {
                if let Some((folders, files, visited)) = task.join().unwrap()? {
                    directories.extend(visited);
                    children.extend(folders);
                    paths.extend(files);
                } else {
                    regular = false;
                }
            }
            Ok(regular)
        })?;
        if !regular {
            return Ok(None);
        }
        dirs = children;
    }
    paths.sort_unstable();
    Ok(Some((paths, directories)))
}

fn cache_file(dir: &Path, root: &Path, path: &Path, fields: &[&str]) -> PathBuf {
    let mut key = DefaultHasher::new();
    (root, path, fields).hash(&mut key);
    dir.join(format!("{:016x}.json", key.finish()))
}

fn load(path: &Path) -> Option<Snapshot> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_CACHE as u64)
        .read_to_end(&mut data)
        .ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&data).ok()?;
    let valid = |name: &Path| {
        name.components().all(|c| match c {
            Component::Normal(s) => !s.eq_ignore_ascii_case(".git"),
            Component::CurDir => true,
            _ => false,
        })
    };
    (snapshot.directories.iter().all(|(dir, _)| valid(dir))
        && snapshot
            .rows
            .iter()
            .all(|(name, _)| valid(name) && is_note(name)))
    .then_some(snapshot)
}

fn save(path: &Path, records: &Snapshot) -> io::Result<()> {
    let data = serde_json::to_vec(records)?;
    if data.len() <= MAX_CACHE {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, data)?;
        fs::rename(tmp, path)?;
    }
    Ok(())
}

pub fn read(
    root: &Path,
    path: &Path,
    fields: &[&str],
    cache: &Path,
    mut out: impl Write,
) -> io::Result<()> {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let target = content_path(root, relative)?;
    // Preserve the CLI's symlink and git-annex rules outside emulated shared
    // storage. Queries asking for full source or syntax trees stream directly.
    if !target.is_dir()
        || fields
            .iter()
            .any(|field| matches!(*field, "nodes" | "source"))
    {
        return crate::document::read(root, path, fields, out);
    }
    // A single note can contain several views of the same directory. They
    // share one ordered snapshot. The next render revalidates every file.
    let file = cache_file(cache, root, relative, fields);
    let render = std::env::var("SB_RENDER").unwrap_or_default();
    let old = load(&file);
    if let Some(hit) = old
        .as_ref()
        .filter(|s| !render.is_empty() && s.render == render)
    {
        for (_, row) in &hit.rows {
            writeln!(out, "{}", row.json)?;
        }
        return out.flush();
    }
    let (paths, directories) =
        if let Some(hit) = old.as_ref().filter(|s| unchanged(root, &s.directories)) {
            (
                hit.rows.iter().map(|(name, _)| name.clone()).collect(),
                hit.directories.clone(),
            )
        } else if let Some(scan) = collect_paths(root, &root.join(relative))? {
            scan
        } else {
            return crate::document::read(root, path, fields, out);
        };
    let old = old
        .map(|s| s.rows.into_iter().collect::<Records>())
        .unwrap_or_default();
    let mut next = Snapshot {
        render,
        directories,
        rows: Vec::new(),
    };
    let mut size = 0;
    thread::scope(|scope| -> io::Result<()> {
        // A short queue per lane bounds outstanding rows and preserves path order.
        let mut lanes = Vec::new();
        for i in 0..WORKERS.min(paths.len()) {
            let (tx, rx) = sync_channel(2);
            lanes.push(rx);
            let jobs = paths.iter().skip(i).step_by(WORKERS);
            let old = &old;
            scope.spawn(move || {
                for name in jobs {
                    if tx.send(record(root, name, fields, old)).is_err() {
                        break;
                    }
                }
            });
        }
        for (i, name) in paths.iter().enumerate() {
            let row = lanes[i % WORKERS].recv().map_err(io::Error::other)??;
            writeln!(out, "{}", row.json)?;
            size += row.json.len();
            if size <= MAX_CACHE {
                next.rows.push((name.clone(), row));
            }
        }
        out.flush()
    })?;
    if size <= MAX_CACHE {
        let _ = save(&file, &next);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_records_match_full_document() {
        for text in [
            "body only",
            "---\ntitle: title\n---\n# Body",
            "---\ntitle: [\n---\n# Bad",
            "---\nfoo: bar\n...\n# Body",
            "\u{feff}---\r\ntags: [a,b]\r\n---\r\nbody",
            "title\n---\n## Section",
            "<span DATA-TODO id='a'>Task</span>",
            "~~~html\n<span data-todo>task</span>\n~~~",
        ] {
            for fields in [
                &["path", "url", "meta"][..],
                &["path", "todos"],
                &["meta", "todos"],
                &["tasks"],
            ] {
                let record = |source: &str| {
                    Document::parse(source)
                        .record(Path::new("test.md"), fields)
                        .unwrap()
                };
                assert_eq!(
                    record(text),
                    record(required_source(text, fields)),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn cold_warm_and_changed_records_match_desktop() {
        let root = std::env::temp_dir().join(format!("sb-android-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let cache = root.join(".git");
        fs::create_dir(&cache).unwrap();
        fs::write(cache.join("ignored.md"), "hidden").unwrap();
        for i in 0..19 {
            fs::write(
                root.join(format!("第 {i}.md")),
                format!("---\ntitle: {i}\n---\n"),
            )
            .unwrap();
        }
        for dir in ["a", "a-1", "a/b", "中文/D"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("nested.md"), "# test").unwrap();
        }
        fs::write(root.join("a.md"), "body").unwrap();
        let compare = || {
            let fields = ["path", "url", "meta", "todos"];
            let mut expected = vec![];
            let mut actual = vec![];
            crate::document::read(&root, Path::new("."), &fields, &mut expected).unwrap();
            read(&root, Path::new("."), &fields, &cache, &mut actual).unwrap();
            assert_eq!(actual, expected);
        };
        compare();
        compare();
        fs::write(root.join("第 5.md"), "---\ntitle: Changed\n---\n").unwrap();
        compare();
        fs::write(root.join("a/b/nested.md"), "---\ntitle: inner\n---\n").unwrap();
        compare();
        fs::rename(root.join("a/b/nested.md"), root.join("a/b/moved.md")).unwrap();
        compare();
        fs::remove_file(root.join("第 13.md")).unwrap();
        fs::write(root.join("new.md"), "# new").unwrap();
        compare();
        fs::remove_dir_all(root).unwrap();
    }
}
