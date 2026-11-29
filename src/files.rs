use super::{Reader, page};
use axum::response::{Html, IntoResponse, Response};
use ignore::WalkBuilder;
use maud::{Markup, html};
use secondbrain::{content_path, is_note, note_url, request_path};
use std::{
    io,
    path::{Path, PathBuf},
};

const PAGE_SIZE: usize = 50;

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

fn entries(reader: &Reader, relative: &Path) -> io::Result<Vec<Entry>> {
    if relative.iter().any(|name| name == ".sb") {
        return Ok(Vec::new());
    }
    let directory = content_path(&reader.root, relative)?;
    let in_repo = reader.root.ancestors().any(|dir| dir.join(".git").exists());
    let mut rules = WalkBuilder::new(&reader.root)
        .current_dir(&reader.root)
        .hidden(false)
        .ignore(false)
        .parents(in_repo)
        .require_git(in_repo)
        .build_matchers()
        .pop()
        .expect("one matcher for the repository root");
    let mut entries = Vec::new();
    if rules.matched(relative, true).is_ignore() {
        return Ok(entries);
    }
    for item in directory.read_dir()? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.eq_ignore_ascii_case(".git") || matches!(name, ".gitignore" | ".sb") {
            continue;
        }
        let kind = item.file_type()?;
        let path = relative.join(name);
        if rules.matched(&path, kind.is_dir()).is_ignore() {
            continue;
        }
        let target = if kind.is_symlink() {
            let Ok(file) = content_path(&reader.root, &path).and_then(|p| p.metadata()) else {
                continue;
            };
            file.file_type()
        } else {
            kind
        };
        let folder = target.is_dir();
        if !folder && !(target.is_file() && browsable(&path)) {
            continue;
        }
        let mut href = note_url(&reader.site, &path)?.path().to_owned();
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
                nav class="sb-pages" aria-label="目录分页" {
                    @if number > 1 {
                        a rel="prev" href=(format!("{href}?page={}", number - 1)) { "上一页" }
                    }
                    span { (number) " / " (self.count) }
                    @if number < self.count {
                        a rel="next" href=(format!("{href}?page={}", number + 1)) { "下一页" }
                    }
                }
            }
        }
    }
}

pub(super) fn tree(
    reader: &Reader,
    relative: &Path,
    current: &Path,
    selected: Option<(&Path, usize)>,
) -> io::Result<Markup> {
    let entries = entries(reader, relative)?;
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
    let url = note_url(&reader.site, relative)?;
    Ok(html! {
        div class="sb-branch" {
            (page.links(url.path()))
            ul {
                @for entry in page.entries {
                    li {
                        @if entry.expandable {
                            @let open = current.starts_with(&entry.path);
                            details open[open] {
                                summary { (entry.label) }
                                @if open && let Ok(branch) = tree(reader, &entry.path, current, selected) {
                                    (branch)
                                } @else {
                                    a class="sb-folder-link" href=(&entry.href) { "打开目录" }
                                }
                            }
                        } @else {
                            a href=(&entry.href) aria-current=[(entry.path == current).then_some("page")] { (&entry.label) }
                        }
                    }
                }
            }
            (page.links(url.path()))
        }
    })
}

pub(super) fn listing(reader: &Reader, relative: &Path, options: Options) -> io::Result<Response> {
    let selected = options.page.map(|n| (relative, n));
    if options.view.as_deref() == Some("tree") {
        let current = request_path(options.current.as_deref().unwrap_or(""))?;
        return Ok(Html(tree(reader, relative, &current, selected)?.into_string()).into_response());
    }
    let entries = entries(reader, relative)?;
    let slice = DirectoryPage::new(&entries, options.page.unwrap_or(1));
    let url = note_url(&reader.site, relative)?;
    let parent = relative
        .parent()
        .map(|p| note_url(&reader.site, p))
        .transpose()?;
    let body = html! {
        main {
            ul {
                @if let Some(parent) = parent { li { a href=(parent.path()) { "../" } } }
                @for entry in slice.entries { li { a href=(&entry.href) { (&entry.label) } } }
            }
            (slice.links(url.path()))
        }
    };
    page(
        reader,
        tree(reader, Path::new(""), relative, selected).ok(),
        body,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn navigation_filters_before_paging_and_reloads_ignore_rules() {
        let root = std::env::temp_dir().join(format!("sb-file-navigation-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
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
            site: url::Url::parse("http://localhost/").unwrap(),
            extra_styles: vec![],
        };
        let folder = Path::new("posts");
        let current = folder.join("post-100.md");
        let visible = entries(&reader, folder).unwrap();
        assert_eq!(visible.len(), 105);
        assert!(entries(&reader, &folder.join("drafts")).unwrap().is_empty());
        assert!(
            entries(&reader, &folder.join(".sb/nested"))
                .unwrap()
                .is_empty()
        );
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
            entries(&reader, folder)
                .unwrap()
                .iter()
                .any(|e| e.label == "local-drop.md")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
