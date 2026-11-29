//! CommonMark notes and the in-memory reverse link index.
pub mod document;
pub mod links;
use base64::{Engine, engine::general_purpose::STANDARD};
use math_core::{LatexToMathML, MathDisplay};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};
use url::Url;
use walkdir::WalkDir;

pub(crate) static SITE: LazyLock<Url> = LazyLock::new(|| Url::parse("http://sb.invalid/").unwrap());

/// Parse a note with the same Markdown extensions as the reader.
pub fn events(source: &str) -> Parser<'_> {
    Parser::new_ext(
        source,
        Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
            | Options::ENABLE_TABLES
            | Options::ENABLE_MATH
            | Options::ENABLE_GFM
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_FOOTNOTES,
    )
}

pub(crate) fn block_text<'a>(events: &mut impl Iterator<Item = Event<'a>>, end: TagEnd) -> String {
    let mut text = String::new();
    for event in events {
        match event {
            Event::End(tag) if tag == end => break,
            Event::Text(part) => text.push_str(&part),
            _ => {}
        }
    }
    text
}

fn mermaid(source: &str) -> String {
    match mermaid_rs_renderer::render(source) {
        Ok(svg) => {
            // Each SVG has its own document so marker IDs in different diagrams cannot collide.
            let data = STANDARD.encode(svg);
            maud::html! { img alt="Mermaid" src=(format!("data:image/svg+xml;base64,{data}")); }
        }
        Err(_) => maud::html! { pre { code class="language-mermaid" { (source) } } },
    }
    .into_string()
}

pub fn render(source: &str) -> String {
    render_events(events(source))
}

/// Render an existing event stream with math, diagram, and bare-URL handling.
pub fn render_events<'a>(input: impl Iterator<Item = Event<'a>>) -> String {
    let mut input = pulldown_cmark::TextMergeStream::new(input);
    let mut literal_depth = 0usize;
    let converter = LatexToMathML::default();
    let stream = std::iter::from_fn(|| {
        loop {
            let event = input.next()?;
            let output = match event {
                Event::Start(Tag::MetadataBlock(kind)) => {
                    input.find(|e| *e == Event::End(TagEnd::MetadataBlock(kind)));
                    continue;
                }
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                    if lang.split_whitespace().next() == Some("mermaid") =>
                {
                    Event::Html(mermaid(&block_text(&mut input, TagEnd::CodeBlock)).into())
                }
                Event::InlineMath(ref tex) | Event::DisplayMath(ref tex) => {
                    let display = if matches!(event, Event::InlineMath(_)) {
                        MathDisplay::Inline
                    } else {
                        MathDisplay::Block
                    };
                    match converter.convert_with_local_state(tex, display) {
                        Ok(result) => Event::Html(result.mathml.into()),
                        Err(_) => event,
                    }
                }
                Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => {
                    literal_depth += 1;
                    event
                }
                Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => {
                    literal_depth = literal_depth.saturating_sub(1);
                    event
                }
                Event::InlineHtml(ref raw) => {
                    // Inline HTML tags and their text arrive as separate Markdown events.
                    let tag = raw.trim_start_matches('<');
                    let name = tag
                        .trim_start_matches('/')
                        .split([' ', '\t', '\n', '\r', '>', '/'])
                        .next()
                        .unwrap_or("");
                    if ["a", "code", "pre", "kbd", "script", "style", "textarea"]
                        .iter()
                        .any(|s| name.eq_ignore_ascii_case(s))
                    {
                        if tag.starts_with('/') {
                            literal_depth = literal_depth.saturating_sub(1);
                        } else if !tag.ends_with("/>") {
                            literal_depth += 1;
                        }
                    }
                    event
                }
                Event::Text(ref s) if literal_depth == 0 => match links::web_links(s) {
                    Some(markup) => Event::InlineHtml(markup.into_string().into()),
                    None => event,
                },
                other => other,
            };
            return Some(output);
        }
    });
    let mut html = String::new();
    html::push_html(&mut html, stream);
    html
}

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

fn git_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
}

/// Resolve a public file or directory under a canonical repository root. Locked git-annex
/// files resolve into .git/annex/objects; only their public aliases are served.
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

/// Keys and sources are browser URL paths. The snapshot only contains links
/// between notes present in the repository at scan time.
#[derive(Default)]
pub struct Backlinks(BTreeMap<String, BTreeSet<String>>);

impl Backlinks {
    pub fn scan(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let mut notes = BTreeSet::new();
        let mut incoming = BTreeMap::<String, BTreeSet<String>>::new();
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
            let markdown = std::fs::read_to_string(&file)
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

    pub fn sources(&self, url_path: &str) -> impl Iterator<Item = &str> {
        self.0
            .get(url_path)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }
}

pub fn request_path(url_path: &str) -> io::Result<PathBuf> {
    let path = percent_encoding::percent_decode_str(url_path.trim_start_matches('/'))
        .decode_utf8()
        .map_err(io::Error::other)?;
    Ok(PathBuf::from(path.as_ref()))
}
