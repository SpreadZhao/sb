use super::{Reader, page};
use axum::response::{Html, IntoResponse, Response};
use ignore::{
    IncrementalIgnore, Match, WalkBuilder,
    gitignore::{Gitignore, GitignoreBuilder},
};
use maud::{Markup, html};
use secondbrain::{content_file, content_path, is_note, request_path, url_path};
use std::{
    io,
    path::{Component, Path, PathBuf},
};

const PAGE_SIZE: usize = 50;
const IGNORE_FILE: &str = ".sb/ignore";

pub(super) struct Rules {
    project: Gitignore,
    git: IncrementalIgnore,
}

impl Rules {
    pub(super) fn load(root: &Path) -> Self {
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
        Self { project, git }
    }

    pub(super) fn is_ignored(&mut self, relative: &Path, is_dir: bool) -> bool {
        let mut prefix = PathBuf::new();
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
            prefix.push(name);
            match self.project.matched(&prefix, dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => {
                    if !overridden && self.git.matched(&prefix, dir).is_ignore() {
                        overridden = true;
                    }
                }
                Match::None if !overridden && self.git.matched(&prefix, dir).is_ignore() => {
                    return true;
                }
                Match::None => {}
            }
        }
        false
    }
}

#[derive(serde::Deserialize)]
pub(super) struct Options {
    page: Option<usize>,
    view: Option<String>,
    current: Option<String>,
}

fn browsable(path: &Path) -> bool {
    const INLINE_EXTENSIONS: &[&str] = &[
        "txt", "pdf", "avif", "bmp", "gif", "ico", "jpeg", "jpg", "png", "svg", "webp", "aac",
        "flac", "m4a", "mp3", "oga", "ogg", "opus", "wav", "weba", "m4v", "mp4", "ogv", "webm",
    ];
    is_note(path)
        || path.extension().is_some_and(|ext| {
            INLINE_EXTENSIONS
                .iter()
                .any(|supported| ext.eq_ignore_ascii_case(supported))
        })
}

struct Entry {
    label: String,
    path: PathBuf,
    href: String,
    folder: bool,
    expandable: bool,
}

fn entries(root: &Path, relative: &Path, rules: &mut Rules) -> io::Result<Vec<Entry>> {
    if rules.is_ignored(relative, true) {
        return Ok(Vec::new());
    }
    let directory = content_path(root, relative)?;
    let mut entries = Vec::new();
    for item in directory.read_dir()? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        let kind = item.file_type()?;
        let path = relative.join(name);
        let target = if kind.is_symlink() {
            let Ok(file) = content_path(root, &path).and_then(|p| p.metadata()) else {
                continue;
            };
            file.file_type()
        } else {
            kind
        };
        let folder = target.is_dir();
        if rules.is_ignored(&path, folder) {
            continue;
        }
        if !folder && !(target.is_file() && browsable(&path)) {
            continue;
        }
        let mut href = url_path(&path)?;
        let mut label = name.to_owned();
        if folder {
            href.push('/');
            label.push('/');
        }
        // Directory symlinks remain navigable without expanding cycles in the tree.
        entries.push(Entry {
            label,
            path,
            href,
            folder,
            expandable: kind.is_dir(),
        });
    }
    entries.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.label.cmp(&b.label)));
    Ok(entries)
}

struct DirectoryPage<'a> {
    entries: &'a [Entry],
    number: usize,
    count: usize,
}

impl<'a> DirectoryPage<'a> {
    fn new(entries: &'a [Entry], number: usize) -> Self {
        let count = entries.len().div_ceil(PAGE_SIZE).max(1);
        let number = number.clamp(1, count);
        let start = (number - 1) * PAGE_SIZE;
        Self {
            entries: &entries[start..(start + PAGE_SIZE).min(entries.len())],
            number,
            count,
        }
    }

    fn links(&self, href: &str) -> Markup {
        let number = self.number;
        html! {
            @if self.count > 1 {
                nav class="sb-pages" aria-label="Pagination" {
                    @if number > 1 {
                        a rel="prev" href=(format!("{href}?page={}", number - 1)) { "Previous" }
                    }
                    span { (number) " / " (self.count) }
                    @if number < self.count {
                        a rel="next" href=(format!("{href}?page={}", number + 1)) { "Next" }
                    }
                }
            }
        }
    }
}

fn tree_branch(
    root: &Path,
    relative: &Path,
    current: &Path,
    selected: Option<(&Path, usize)>,
    rules: &mut Rules,
) -> io::Result<Markup> {
    let entries = entries(root, relative, rules)?;
    let number = selected
        .filter(|(dir, _)| *dir == relative)
        .map(|(_, n)| n)
        .unwrap_or_else(|| {
            entries
                .iter()
                .position(|e| current.starts_with(&e.path))
                .map_or(1, |i| i / PAGE_SIZE + 1)
        });
    let page = DirectoryPage::new(&entries, number);
    let href = url_path(relative)?;
    Ok(html! {
        div class="sb-branch" {
            (page.links(&href))
            ul {
                @for entry in page.entries {
                    li {
                        @if entry.expandable {
                            @let open = current.starts_with(&entry.path);
                            details open[open] {
                                summary { (entry.label) }
                                @if open && let Ok(branch) = tree_branch(root, &entry.path, current, selected, rules) {
                                    (branch)
                                } @else {
                                    a class="sb-folder-link" href=(&entry.href) { "Open folder" }
                                }
                            }
                        } @else {
                            a href=(&entry.href) aria-current=[(entry.path == current).then_some("page")] { (&entry.label) }
                        }
                    }
                }
            }
            (page.links(&href))
        }
    })
}

pub(super) fn tree(
    reader: &Reader,
    relative: &Path,
    current: &Path,
    selected: Option<(&Path, usize)>,
) -> io::Result<Markup> {
    let mut rules = Rules::load(&reader.root);
    tree_branch(&reader.root, relative, current, selected, &mut rules)
}

pub(super) fn listing(reader: &Reader, relative: &Path, options: Options) -> io::Result<Response> {
    let selected = options.page.map(|n| (relative, n));
    let mut rules = Rules::load(&reader.root);
    if options.view.as_deref() == Some("tree") {
        let current = request_path(options.current.as_deref().unwrap_or(""))?;
        return Ok(Html(
            tree_branch(&reader.root, relative, &current, selected, &mut rules)?.into_string(),
        )
        .into_response());
    }
    let entries = entries(&reader.root, relative, &mut rules)?;
    let slice = DirectoryPage::new(&entries, options.page.unwrap_or(1));
    let href = url_path(relative)?;
    let parent = relative.parent().map(url_path).transpose()?;
    let body = html! {
        main {
            ul {
                @if let Some(parent) = parent { li { a href=(parent) { "../" } } }
                @for entry in slice.entries { li { a href=(&entry.href) { (&entry.label) } } }
            }
            (slice.links(&href))
        }
    };
    page(
        reader,
        tree_branch(&reader.root, Path::new(""), relative, selected, &mut rules).ok(),
        body,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    fn temp_dir(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sb-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn list(reader: &Reader, relative: &Path) -> Vec<Entry> {
        let mut rules = Rules::load(&reader.root);
        entries(&reader.root, relative, &mut rules).unwrap()
    }

    #[test]
    fn navigation_filters_before_paging_and_reloads_ignore_rules() {
        let root = temp_dir("file-navigation");
        let posts = root.join("posts");
        fs::create_dir_all(posts.join("drafts")).unwrap();
        fs::create_dir_all(posts.join(".sb/nested")).unwrap();
        fs::write(root.join(".gitignore"), "/posts/drafts/\n/posts/secret*\n").unwrap();
        fs::write(posts.join(".gitignore"), "local-*\n!local-keep.MD\n").unwrap();
        for file in [
            "config.nix",
            "flake.lock",
            "unknown",
            "local-drop.md",
            "local-keep.MD",
            "secret.pdf",
            "cover.PNG",
            "clip.mp4",
            "paper.pdf",
            "drafts/note.md",
            ".sb/nested/internal.md",
        ] {
            fs::write(posts.join(file), "").unwrap();
        }
        for n in 0..101 {
            fs::write(posts.join(format!("post-{n:03}.md")), "").unwrap();
        }
        let reader = Reader {
            root: root.canonicalize().unwrap(),
            extra_styles: vec![],
        };
        let folder = Path::new("posts");
        let current = folder.join("post-100.md");
        let visible = list(&reader, folder);
        assert_eq!(visible.len(), 105);
        assert!(list(&reader, &folder.join("drafts")).is_empty());
        assert!(list(&reader, &folder.join(".sb/nested")).is_empty());
        for name in ["cover.PNG", "clip.mp4", "paper.pdf", "local-keep.MD"] {
            assert!(visible.iter().any(|e| e.label == name));
        }
        let closed = tree(&reader, Path::new(""), Path::new(""), None)
            .unwrap()
            .into_string();
        assert!(closed.contains("<summary>posts/</summary>"));
        assert!(!closed.contains("post-000.md"));
        let first = tree(&reader, folder, &current, Some((folder, 1)))
            .unwrap()
            .into_string();
        assert_eq!(first.matches("<li>").count(), PAGE_SIZE);
        assert!(first.contains("1 / 3") && !first.contains("post-100.md"));
        let active = tree(&reader, folder, &current, None).unwrap().into_string();
        assert!(active.contains("3 / 3") && active.contains("aria-current=\"page\">post-100.md"));
        fs::write(posts.join(".gitignore"), "").unwrap();
        assert!(
            list(&reader, folder)
                .iter()
                .any(|e| e.label == "local-drop.md")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_ignore_overlays_gitignore_and_supports_negation() {
        let root = temp_dir("project-ignore");
        for dir in [
            ".sb",
            ".agents/skills",
            ".claude",
            "skills/tutor",
            "posts/resources",
            "drafts",
            "target-dir",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in [
            ".agents/note.md",
            ".agents/skills/hidden.md",
            ".claude/note.md",
            "skills/tutor/SKILL.md",
            "posts/article.md",
            "posts/resources/diagram.png",
            "drafts/public.md",
            "drafts/private.md",
            "secret.md",
            "target-dir/item.md",
        ] {
            fs::write(root.join(file), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("target-dir"), root.join("linked-dir")).unwrap();
        fs::write(
            root.join(".gitignore"),
            "/.agents/skills/\n/drafts/\n/secret.md\n",
        )
        .unwrap();
        fs::write(
            root.join(".sb/ignore"),
            ".*\n!.agents/\n/skills/\n**/resources/\n!/drafts/\n/drafts/private.md\n!/secret.md\n/linked-dir/\n",
        )
        .unwrap();
        let reader = Reader {
            root: root.canonicalize().unwrap(),
            extra_styles: vec![],
        };
        let root_labels: Vec<_> = list(&reader, Path::new(""))
            .into_iter()
            .map(|e| e.label)
            .collect();
        assert_eq!(
            root_labels,
            vec![".agents/", "drafts/", "posts/", "target-dir/", "secret.md"]
        );
        // Un-ignoring .agents/ in .sb/ignore still honors .gitignore for .agents/skills/.
        let agent_labels: Vec<_> = list(&reader, Path::new(".agents"))
            .into_iter()
            .map(|e| e.label)
            .collect();
        assert_eq!(agent_labels, vec!["note.md"]);
        assert!(list(&reader, Path::new(".agents/skills")).is_empty());
        // Un-ignoring /drafts/ overrides .gitignore while still applying /drafts/private.md.
        let draft_labels: Vec<_> = list(&reader, Path::new("drafts"))
            .into_iter()
            .map(|e| e.label)
            .collect();
        assert_eq!(draft_labels, vec!["public.md"]);
        // **/resources/ and /skills/ are hidden, including direct subtree lookups.
        let post_labels: Vec<_> = list(&reader, Path::new("posts"))
            .into_iter()
            .map(|e| e.label)
            .collect();
        assert_eq!(post_labels, vec!["article.md"]);
        assert!(list(&reader, Path::new("posts/resources")).is_empty());
        assert!(list(&reader, Path::new("skills/tutor")).is_empty());
        // Changes to .sb/ignore take effect immediately on the next request.
        fs::write(root.join(".sb/ignore"), ".*\n").unwrap();
        assert!(
            list(&reader, Path::new(""))
                .iter()
                .any(|e| e.label == "skills/")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
