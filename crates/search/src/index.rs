//! One local notebook per index. Hosts choose when to refresh and expire it.
use crate::{Results, Search};
use sb_vault::{IgnoreRules, content_file, is_note, read_file_reused, url_path};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};
use walkdir::WalkDir;

const CACHE_BYTES: usize = 48 * 1024 * 1024;
// Compare identity and change time as well as mtime: editors can replace a
// file atomically or preserve its modification time across an edit.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Stamp {
    fn from_metadata(meta: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            bytes: meta.len(),
            modified: meta.modified().ok()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }
}

#[derive(Default)]
pub struct Index {
    root: PathBuf,
    // Every visible file participates in path matching. Only cached Markdown
    // carries a stamp and body. Ranking is independent of iteration order.
    files: HashMap<String, Option<(Stamp, Arc<str>)>>,
}

fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Search cancelled")
}

impl Index {
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reapply ignore rules and check each visible file, reusing unchanged text.
    /// Returns the number of files scheduled for reading.
    pub fn refresh(&mut self, root: &Path, cancel: impl FnMut() -> bool) -> io::Result<usize> {
        self.refresh_with_budget(root, cancel, CACHE_BYTES)
    }

    fn refresh_with_budget(
        &mut self,
        root: &Path,
        mut cancel: impl FnMut() -> bool,
        budget: usize,
    ) -> io::Result<usize> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::other("Notebook folder unavailable"));
        }
        let mut rules = IgnoreRules::load(&root);
        let mut next = Index {
            root: root.clone(),
            ..Index::default()
        };
        let mut bytes = 0;
        let mut jobs = Vec::new();
        let entries = WalkDir::new(&root).into_iter().filter_entry(|entry| {
            entry
                .path()
                .strip_prefix(&root)
                .is_ok_and(|p| !rules.is_ignored(p, entry.file_type().is_dir()))
        });
        for entry in entries.filter_map(Result::ok) {
            if cancel() {
                return Err(interrupted());
            }
            if entry.file_type().is_dir() {
                continue;
            }
            let Ok(relative) = entry.path().strip_prefix(&root) else {
                continue;
            };
            let Some(path) = relative.to_str() else {
                continue;
            };
            let resolved;
            let file = if entry.file_type().is_symlink() {
                let Ok(target) = content_file(&root, relative) else {
                    continue;
                };
                resolved = target;
                &resolved
            } else if entry.file_type().is_file() {
                entry.path()
            } else {
                continue;
            };
            #[cfg(windows)]
            let path = &path.replace(std::path::MAIN_SEPARATOR, "/")[..];
            let entry = next.files.entry(path.to_owned()).or_default();
            if !is_note(relative) {
                continue;
            }
            let Ok(meta) = file.metadata() else { continue };
            if meta.len() > (budget - bytes) as u64 {
                continue;
            }
            let Some(stamp) = Stamp::from_metadata(&meta) else {
                continue;
            };
            bytes += meta.len() as usize;
            if self.root == root
                && let Some(Some((old, source))) = self.files.get(path)
                && *old == stamp
            {
                *entry = Some((stamp, Arc::clone(source)));
            } else {
                jobs.push((path.to_owned(), stamp));
            }
        }
        // Commit the new path set only after the walk completes. Drop obsolete
        // bodies before reading replacements. If cancelled during the reads,
        // missing bodies still use the streaming fallback in find().
        *self = next;
        let loaded = jobs.len();
        if jobs.is_empty() {
            return Ok(0);
        }
        let stop = AtomicBool::new(false);
        let lanes = loaded.min(6);
        thread::scope(|scope| -> io::Result<()> {
            let (tx, rx) = mpsc::channel();
            for lane in 0..lanes {
                let tx = tx.clone();
                let stop = &stop;
                let root = &root;
                let jobs = jobs.iter().skip(lane).step_by(lanes);
                scope.spawn(move || {
                    for (name, stamp) in jobs {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        // Resolve again at read time in case a name was replaced
                        // with a symlink since the directory walk.
                        let text = content_file(root, Path::new(name))
                            .and_then(fs::read_to_string)
                            .ok()
                            .filter(|s| s.len() as u64 == stamp.bytes)
                            .map(Arc::<str>::from);
                        if tx.send((name, stamp, text)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            for (name, stamp, text) in rx {
                if cancel() {
                    stop.store(true, Ordering::Relaxed);
                    return Err(interrupted());
                }
                if let Some(text) = text {
                    *self.files.get_mut(name).unwrap() = Some((*stamp, text));
                }
            }
            Ok(())
        })?;
        Ok(loaded)
    }

    pub fn find(
        &self,
        mut search: Search,
        mut cancel: impl FnMut() -> bool,
    ) -> io::Result<Results> {
        let mut buffer = String::new();
        for (path, cached) in &self.files {
            if cancel() {
                return Err(interrupted());
            }
            let relative = Path::new(path);
            search.visit(
                path,
                || {
                    if !is_note(relative) {
                        return None;
                    }
                    if let Some((_, source)) = cached {
                        return Some(source.as_ref());
                    }
                    // Files over the cache budget remain searchable.
                    let file = content_file(&self.root, relative).ok()?;
                    read_file_reused(&file, &mut buffer).ok()?;
                    Some(buffer.as_str())
                },
                || url_path(relative).ok(),
            );
        }
        Ok(search.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn matches(index: &Index, term: &str) -> serde_json::Value {
        serde_json::to_value(
            index
                .find(Search::new(term).unwrap().unwrap(), || false)
                .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn incremental_changes_and_ignores() {
        let root = std::env::temp_dir().join(format!("sb-search-{}", std::process::id()));
        fs::create_dir_all(root.join(".sb")).unwrap();
        fs::write(root.join(".sb/ignore"), "hide.md\n").unwrap();
        fs::write(root.join("hide.md"), "needle").unwrap();
        fs::write(
            root.join("one.md"),
            "---\nteam: [{name: Needle}]\n---\nneedle",
        )
        .unwrap();
        fs::write(root.join("two.md"), "needle").unwrap();
        fs::write(root.join("needle.txt"), "body").unwrap();
        let mut index = Index::default();
        assert_eq!(index.refresh(&root, || false).unwrap(), 2);
        assert_eq!(index.refresh(&root, || false).unwrap(), 0);
        let hits = matches(&index, "needle");
        assert_eq!(hits["total"], 3);
        assert_eq!(
            hits["hits"][1]["field"],
            serde_json::json!(["team", 0, "name"])
        );
        fs::write(root.join("two.md"), "changed").unwrap();
        fs::remove_file(root.join("one.md")).unwrap();
        assert_eq!(index.refresh(&root, || false).unwrap(), 1);
        assert_eq!(matches(&index, "needle")["total"], 1);
        fs::write(root.join(".sb/ignore"), "").unwrap();
        assert_eq!(index.refresh(&root, || false).unwrap(), 1);
        assert_eq!(matches(&index, "needle")["total"], 2);
        assert!(index.refresh(&root, || true).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn over_budget_files_and_cancelled_refresh_remain_searchable() {
        let root = std::env::temp_dir().join(format!("sb-budget-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.md"), "old").unwrap();
        fs::write(root.join("big.md"), "streaming body").unwrap();
        fs::write(root.join("attachment.bin"), "streaming body").unwrap();
        let mut index = Index::default();
        assert_eq!(index.refresh_with_budget(&root, || false, 3).unwrap(), 1);
        assert_eq!(matches(&index, "streaming")["total"], 1);
        assert_eq!(matches(&index, "attachment")["total"], 1);
        assert_eq!(
            index
                .find(Search::new("a").unwrap().unwrap(), || true)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let mut visited = 0;
        assert!(
            index
                .refresh(&root, || {
                    visited += 1;
                    visited > 2
                })
                .is_err()
        );
        assert_eq!(index.refresh_with_budget(&root, || false, 3).unwrap(), 0);

        fs::write(root.join("replacement"), "new").unwrap();
        fs::rename(root.join("replacement"), root.join("a.md")).unwrap();
        assert_eq!(index.refresh_with_budget(&root, || false, 3).unwrap(), 1);
        assert_eq!(matches(&index, "old")["total"], 0);
        assert_eq!(matches(&index, "new")["total"], 1);
        fs::rename(root.join("a.md"), root.join("renamed.md")).unwrap();
        index.refresh(&root, || false).unwrap();
        assert_eq!(matches(&index, "new")["hits"][0]["path"], "renamed.md");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_stay_in_the_notebook_and_keep_their_public_urls() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("sb-links-{}", std::process::id()));
        let root = dir.join("repo");
        fs::create_dir_all(root.join(".git/annex/objects")).unwrap();
        fs::write(dir.join("outside.md"), "needle").unwrap();
        fs::write(root.join(".git/private.md"), "needle").unwrap();
        fs::write(root.join(".git/annex/objects/blob"), "needle").unwrap();
        symlink("../outside.md", root.join("escape.md")).unwrap();
        symlink(".git/private.md", root.join("hidden.md")).unwrap();
        symlink(".git/annex/objects/blob", root.join("a #1.md")).unwrap();
        symlink("missing", root.join("broken.md")).unwrap();
        let mut index = Index::default();
        assert_eq!(index.refresh(&root, || false).unwrap(), 1);
        let hits = matches(&index, "needle");
        assert_eq!(hits["total"], 1);
        assert_eq!(hits["hits"][0]["url"], "/a%20%231.md");
        assert_eq!(matches(&index, ".md")["total"], 1);
        fs::remove_file(root.join("a #1.md")).unwrap();
        symlink("../outside.md", root.join("a #1.md")).unwrap();
        index.refresh(&root, || false).unwrap();
        assert_eq!(matches(&index, "needle")["total"], 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
