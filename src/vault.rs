//! Repository path safety, URL encoding, ignore matching, and reusable file reads.
use ignore::{
    IncrementalIgnore, Match, WalkBuilder,
    gitignore::{Gitignore, GitignoreBuilder},
};
use std::{
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};
use url::Url;

const IGNORE_FILE: &str = ".sb/ignore";

/// Maximum buffer capacity retained across files during sequential repository scans.
pub const SCAN_BUFFER_RETAIN: usize = 256 * 1024;

pub(crate) static SITE: LazyLock<Url> = LazyLock::new(|| Url::parse("http://sb.invalid/").unwrap());

pub fn is_note(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// Construct an internal URL for a repository-relative path, preserving literal '%' and '#'.
pub fn note_url(relative: &Path) -> io::Result<Url> {
    let mut url = SITE.clone();
    let mut segments = url.path_segments_mut().expect("HTTP base URL");
    segments.clear();
    for component in relative.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(name) => segments.push(name.to_str().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "filename is not UTF-8")
            })?),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "expected a repository-relative path",
                ));
            }
        };
    }
    drop(segments);
    Ok(url)
}

pub fn url_path(relative: &Path) -> io::Result<String> {
    Ok(note_url(relative)?.path().to_owned())
}

pub fn request_path(url_path: &str) -> io::Result<PathBuf> {
    let path = percent_encoding::percent_decode_str(url_path.trim_start_matches('/'))
        .decode_utf8()
        .map_err(io::Error::other)?;
    Ok(PathBuf::from(path.as_ref()))
}

fn git_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
}

/// Resolve a public file or directory under a canonical repository root. Locked git-annex
/// files resolve into `.git/annex/objects`; only their public aliases are served.
pub fn content_path(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let missing = || io::Error::from(io::ErrorKind::NotFound);
    if git_path(relative)
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(missing());
    }
    let file = root.join(relative).canonicalize()?;
    let inside = file.strip_prefix(root).map_err(|_| missing())?;
    if git_path(inside) && !(inside.starts_with(".git/annex/objects") && file.is_file()) {
        return Err(missing());
    }
    Ok(file)
}

pub fn content_file(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let file = content_path(root, relative)?;
    if file.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// Read a UTF-8 file into a reused buffer, shrinking oversized allocations between files.
pub fn read_file_reused(path: &Path, buf: &mut String) -> io::Result<()> {
    buf.clear();
    if buf.capacity() > SCAN_BUFFER_RETAIN {
        buf.shrink_to(SCAN_BUFFER_RETAIN);
    }
    File::open(path)?.read_to_string(buf)?;
    Ok(())
}

/// Layered ignore rules: `.sb/ignore` takes precedence over Git ignore files (including `!` negations).
pub struct IgnoreRules {
    project: Gitignore,
    git: IncrementalIgnore,
    prefix: PathBuf,
}

impl IgnoreRules {
    pub fn load(root: &Path) -> Self {
        let project = match content_file(root, Path::new(IGNORE_FILE)) {
            Ok(file) => {
                let mut builder = GitignoreBuilder::new(root);
                let _ = builder.add(file);
                builder.build().unwrap_or_else(|_| Gitignore::empty())
            }
            Err(_) => Gitignore::empty(),
        };
        let in_repo = root.ancestors().any(|dir| dir.join(".git").exists());
        let git = WalkBuilder::new(root)
            .current_dir(root)
            .hidden(false)
            .ignore(false)
            .parents(in_repo)
            .require_git(in_repo)
            .build_matchers()
            .pop()
            .expect("one matcher for the repository root");
        Self {
            project,
            git,
            prefix: PathBuf::new(),
        }
    }

    pub fn is_ignored(&mut self, relative: &Path, is_dir: bool) -> bool {
        self.prefix.clear();
        let mut components = relative
            .components()
            .filter_map(|component| match component {
                Component::Normal(name) => Some(name),
                _ => None,
            })
            .peekable();
        let mut overridden = false;
        while let Some(name) = components.next() {
            let dir = components.peek().is_some() || is_dir;
            if name.eq_ignore_ascii_case(".git") || name == ".gitignore" || name == ".sb" {
                return true;
            }
            self.prefix.push(name);
            match self.project.matched(&self.prefix, dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => {
                    if !overridden && self.git.matched(&self.prefix, dir).is_ignore() {
                        overridden = true;
                    }
                }
                Match::None if !overridden && self.git.matched(&self.prefix, dir).is_ignore() => {
                    return true;
                }
                Match::None => {}
            }
        }
        false
    }
}
