use pulldown_cmark::{Event, Tag, TagEnd, html};
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Result, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;
use url::Url;
use walkdir::WalkDir;

use crate::{content_file, content_path, is_note, note_url};

pub const FIELDS: &[&str] = &[
    "path",
    "url",
    "source",
    "nodes",
    "references",
    "meta",
    "tags",
    "tasks",
];
static SITE: LazyLock<Url> = LazyLock::new(|| Url::parse("http://localhost/").unwrap());
static TAG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("span.tag").unwrap());

type Located<'a> = (Event<'a>, Range<usize>);

pub struct Document<'a> {
    source: &'a str,
    pub events: Vec<Located<'a>>,
    references: BTreeMap<String, Value>,
}

#[derive(Serialize)]
struct Node {
    #[serde(rename = "type")]
    kind: String,
    range: [usize; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<Node>>,
}

impl Node {
    fn new(
        variant: impl Serialize,
        range: &Range<usize>,
        children: Option<Vec<Node>>,
    ) -> Result<Node> {
        let (kind, data) = match serde_json::to_value(variant)? {
            Value::String(kind) => (kind, None),
            Value::Object(fields) if fields.len() == 1 => {
                let (kind, mut value) = fields.into_iter().next().expect("one variant");
                if let Value::Object(attrs) = &mut value {
                    attrs.retain(|key, v| {
                        key == "dest_url"
                            || !(v.is_null()
                                || v.as_str() == Some("")
                                || v.as_array().is_some_and(Vec::is_empty))
                    });
                }
                (kind, (!value.is_null()).then_some(value))
            }
            _ => return Err(io::Error::other("unknown Markdown enum representation")),
        };
        Ok(Node {
            kind,
            range: [range.start, range.end],
            data,
            children,
        })
    }
}

fn nodes(events: &[Located<'_>]) -> Result<Vec<Node>> {
    let mut roots = Vec::new();
    let mut open = Vec::<Node>::new();
    for (event, range) in events {
        let node = match event {
            Event::Start(kind) => {
                open.push(Node::new(kind, range, Some(Vec::new()))?);
                continue;
            }
            Event::End(_) => open.pop().expect("balanced Markdown events"),
            leaf => Node::new(leaf, range, None)?,
        };
        match open.last_mut() {
            Some(parent) => parent.children.as_mut().expect("container node").push(node),
            None => roots.push(node),
        }
    }
    Ok(roots)
}

fn tag_names(fragment: &Html) -> Vec<String> {
    let mut seen = BTreeSet::new();
    fragment
        .select(&TAG)
        .map(|element| element.text().collect::<String>())
        .filter(|name| !name.is_empty() && seen.insert(name.clone()))
        .collect()
}

fn task_html(body: Vec<Event<'_>>, base: &Url) -> String {
    let mut markup = String::new();
    let content = body.into_iter().filter_map(|mut event| {
        match &mut event {
            Event::TaskListMarker(_) => return None,
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                if let Ok(url) = base.join(dest_url)
                    && url.origin() == base.origin()
                {
                    *dest_url = url[url::Position::BeforePath..].to_owned().into();
                }
            }
            _ => {}
        }
        Some(event)
    });
    html::push_html(&mut markup, content);
    markup.trim().to_owned()
}

struct Item<'a> {
    start: usize,
    checked: Option<bool>,
    body: Vec<Event<'a>>,
}

impl<'a> Document<'a> {
    pub fn parse(source: &'a str) -> Self {
        let parser = crate::events(source);
        let references = parser
            .reference_definitions()
            .iter()
            .map(|(label, def)| {
                let mut record =
                    json!({"dest_url":def.dest, "range":[def.span.start,def.span.end]});
                if let Some(title) = &def.title {
                    record["title"] = json!(title);
                }
                (label.to_owned(), record)
            })
            .collect();
        Self {
            source,
            references,
            events: parser.into_offset_iter().collect(),
        }
    }

    fn frontmatter(&self) -> (Value, Vec<Value>) {
        let Some((Event::Start(Tag::MetadataBlock(_)), range)) = self.events.first() else {
            return (json!({}), Vec::new());
        };
        if !self.source[..range.start]
            .trim_start_matches('\u{feff}')
            .is_empty()
        {
            return (json!({}), Vec::new());
        }
        let mut yaml = String::new();
        for (event, _) in self.events.iter().skip(1) {
            match event {
                Event::Text(text) => yaml.push_str(text),
                Event::End(TagEnd::MetadataBlock(_)) => break,
                _ => {}
            }
        }
        if yaml.trim().is_empty() {
            return (json!({}), Vec::new());
        }
        match serde_saphyr::from_str(&yaml) {
            Ok(value) => (value, Vec::new()),
            Err(error) => (
                Value::Null,
                vec![
                    json!({"field":"meta", "range":[range.start,range.end], "message":error.to_string()}),
                ],
            ),
        }
    }

    fn tasks(&self, base: &Url) -> Vec<Value> {
        let newlines: Vec<_> = self
            .source
            .match_indices('\n')
            .map(|(offset, _)| offset)
            .collect();
        let mut items = Vec::<Item>::new();
        let mut tasks = Vec::new();
        for (event, range) in &self.events {
            match event {
                Event::Start(Tag::Item) => {
                    items.push(Item {
                        start: range.start,
                        checked: None,
                        body: Vec::new(),
                    });
                }
                Event::End(TagEnd::Item) => {
                    let item = items.pop().expect("balanced list items");
                    if let Some(checked) = item.checked {
                        let line = 1 + newlines.partition_point(|&offset| offset < item.start);
                        let html = task_html(item.body, base);
                        let fragment = Html::parse_fragment(&html);
                        let text: String = fragment.root_element().text().collect();
                        let task = json!({
                            "line": line,
                            "checked": checked,
                            "text": text.trim(),
                            "html": html,
                            "tags": tag_names(&fragment),
                        });
                        tasks.push((item.start, task));
                    }
                }
                // Each nested item owns its own body. Its list wrapper belongs to neither task.
                Event::Start(Tag::List(_)) | Event::End(TagEnd::List(_)) => {}
                other => {
                    let Some(item) = items.last_mut() else {
                        continue;
                    };
                    item.body.push(other.clone());
                    if let Event::TaskListMarker(checked) = other {
                        item.checked = Some(*checked);
                    }
                }
            }
        }
        tasks.sort_by_key(|(offset, _)| *offset);
        tasks.into_iter().map(|(_, task)| task).collect()
    }

    pub fn record(&self, relative: &Path, fields: &[&str]) -> Result<Value> {
        let mut record = json!({});
        for &field in fields {
            record[field] = match field {
                "path" => json!(relative),
                "url" => json!(note_url(&SITE, relative)?.path()),
                "source" => json!(self.source),
                "nodes" => json!(nodes(&self.events)?),
                "references" if self.references.is_empty() => continue,
                "references" => json!(self.references),
                "meta" => {
                    let (meta, diagnostics) = self.frontmatter();
                    if !diagnostics.is_empty() {
                        record["diagnostics"] = json!(diagnostics);
                    }
                    meta
                }
                "tags" => {
                    let mut markup = String::new();
                    if self
                        .events
                        .iter()
                        .any(|(e, _)| matches!(e, Event::Html(_) | Event::InlineHtml(_)))
                    {
                        html::push_html(&mut markup, self.events.iter().map(|(e, _)| e.clone()));
                    }
                    json!(tag_names(&Html::parse_fragment(&markup)))
                }
                "tasks" => json!(self.tasks(&note_url(&SITE, relative)?)),
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("unknown field {field}"),
                    ));
                }
            };
        }
        Ok(record)
    }
}

/// Stream each selected Markdown file as one JSON line, using the public repository path.
pub fn read(root: &Path, path: &Path, fields: &[&str], mut out: impl Write) -> Result<()> {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let target = content_path(root, relative)?;
    if target.is_file() && !is_note(relative) {
        return Err(io::Error::other("expected a Markdown file or directory"));
    }
    let entries = WalkDir::new(root.join(relative))
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| !entry.file_name().eq_ignore_ascii_case(".git"));
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_dir() || !is_note(path) {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .expect("walked from repository root");
        let file = match content_file(root, relative) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound && entry.file_type().is_symlink() => {
                continue;
            }
            Err(e) => return Err(e),
        };
        let source = std::fs::read_to_string(file)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", relative.display())))?;
        serde_json::to_writer(
            &mut out,
            &Document::parse(&source).record(relative, fields)?,
        )?;
        writeln!(out)?;
    }
    out.flush()
}
