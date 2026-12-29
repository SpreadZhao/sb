//! Byte arrays cross JNI once per note or directory. Paths and source stay UTF-8,
//! including supplementary characters that JNI's modified UTF-8 cannot represent.
mod annex;
mod markup;
mod query;
mod search;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass},
    sys::jbyteArray,
};
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Tag, TagEnd, TextMergeWithOffset};
use serde_json::Value;
use std::{panic::catch_unwind, ptr};

/// Flat (event, argument) pairs for Android's streaming JsonReader. In particular,
/// no HTML document, syntax tree or per-event JNI calls are needed.
fn parse(bytes: &[u8]) -> Vec<u8> {
    let source = String::from_utf8_lossy(bytes);
    parse_expanded(&source, &[])
}

fn line_offset(source: &str, line: i32) -> Option<usize> {
    match line {
        1 => Some(0),
        2.. => source
            .match_indices('\n')
            .nth(line as usize - 2)
            .map(|(i, _)| i + 1),
        _ => None,
    }
}

fn parse_expanded(source: &str, outputs: &[std::ops::Range<usize>]) -> Vec<u8> {
    parse_target(source, outputs, None)
}

fn parse_target(
    source: &str,
    outputs: &[std::ops::Range<usize>],
    mut target: Option<usize>,
) -> Vec<u8> {
    let mut input = sb_markdown::events(source).into_offset_iter().peekable();
    let mut out = Vec::with_capacity(source.len() + 64);
    out.push(b'[');
    let mut emit = |name: &str, value: &str| {
        if out.len() > 1 {
            out.push(b',');
        }
        serde_json::to_writer(&mut out, name).unwrap();
        out.push(b',');
        serde_json::to_writer(&mut out, value).unwrap();
    };
    if let Some((yaml, _)) = sb_markdown::take_frontmatter(source, &mut input) {
        match serde_saphyr::from_str::<Value>(&yaml) {
            Ok(v) if v.is_object() => emit("meta", &v.to_string()),
            _ => emit("yaml", &yaml),
        }
    }
    let mut stream = TextMergeWithOffset::new(input).peekable();
    let mut linked = false;
    while let Some((event, range)) = stream.next() {
        if target.is_some_and(|pos| range.end > pos)
            && !matches!(
                event,
                Event::Start(Tag::List(_) | Tag::BlockQuote(_) | Tag::Table(_) | Tag::Item)
                    | Event::End(_)
                    | Event::SoftBreak
                    | Event::HardBreak
            )
        {
            emit("target", "");
            target = None;
        }
        match event {
            Event::Start(tag @ (Tag::HtmlBlock | Tag::Paragraph)) => {
                // CommonMark can split a single widget into HTML blocks and
                // paragraphs such as <button>…</button>. Only combine adjacent
                // siblings wholly inside the same successful shell result.
                let origin = outputs.get(outputs.partition_point(|r| r.end <= range.start));
                let belongs = |span: &std::ops::Range<usize>| {
                    origin.is_some_and(|r| {
                        r.contains(&span.start)
                            && (span.end <= r.end || source[r.end..span.end].trim().is_empty())
                    })
                };
                let markup = |tag: &Tag, span: &std::ops::Range<usize>| match tag {
                    Tag::HtmlBlock => true,
                    Tag::Paragraph => {
                        let raw = source[span.clone()].trim();
                        raw.starts_with('<')
                            && raw.ends_with('>')
                            && raw[1..]
                                .split([' ', '>', '\n', '\t'])
                                .next()
                                .is_some_and(|s| {
                                    s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                                })
                    }
                    _ => false,
                };
                let query = belongs(&range);
                if tag == Tag::Paragraph && !(query && markup(&tag, &range)) {
                    continue;
                }
                let mut html = String::new();
                let mut end = tag.to_end();
                let mut current = range;
                loop {
                    if end == TagEnd::Paragraph {
                        html.push_str(&source[current]);
                    }
                    for (part, _) in stream.by_ref() {
                        match part {
                            Event::Html(s) if end == TagEnd::HtmlBlock => html.push_str(&s),
                            Event::End(t) if t == end => break,
                            _ => {}
                        }
                    }
                    let Some((Event::Start(next), span)) = stream.peek() else {
                        break;
                    };
                    if !query || !belongs(span) || !markup(next, span) {
                        break;
                    }
                    end = next.to_end();
                    current = span.clone();
                    stream.next();
                    html.push('\n');
                }
                markup::block(&html, query, &mut emit);
                emit("break", "");
            }
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => emit("heading", &(level as u8).to_string()),
                Tag::BlockQuote(kind) => {
                    emit("quote", &kind.map(|k| format!("{k:?}")).unwrap_or_default())
                }
                Tag::List(start) => emit("list", &start.map(|i| i.to_string()).unwrap_or_default()),
                Tag::Item => emit("item", ""),
                Tag::Table(_) => emit("table", ""),
                Tag::TableHead => emit("header", ""),
                Tag::TableRow => emit("row", ""),
                Tag::FootnoteDefinition(id) => emit("footnote", &id),
                Tag::Emphasis => emit("em", ""),
                Tag::Strong => emit("strong", ""),
                Tag::Strikethrough => emit("strike", ""),
                Tag::Link {
                    dest_url,
                    link_type,
                    ..
                } => {
                    linked = true;
                    if link_type == LinkType::Email {
                        emit("link", &format!("mailto:{dest_url}"));
                    } else {
                        emit("link", &dest_url);
                    }
                }
                Tag::Image { dest_url, .. } => emit("image", &dest_url),
                Tag::CodeBlock(kind) => {
                    let lang = match &kind {
                        CodeBlockKind::Fenced(lang) => lang.split_whitespace().next().unwrap_or(""),
                        _ => "",
                    };
                    emit("fence", lang);
                    let code = sb_markdown::block_text(
                        &mut stream.by_ref().map(|(e, _)| e),
                        TagEnd::CodeBlock,
                    );
                    emit("source", code.strip_suffix('\n').unwrap_or(&code));
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::BlockQuote(_) => emit("/quote", ""),
                TagEnd::List(_) => emit("/list", ""),
                TagEnd::Table => emit("/table", ""),
                TagEnd::TableHead | TagEnd::TableRow => emit("/row", ""),
                TagEnd::TableCell => emit("/cell", ""),
                TagEnd::Link => {
                    linked = false;
                    emit("/link", "");
                }
                TagEnd::Image => emit("/image", ""),
                TagEnd::Emphasis => emit("/em", ""),
                TagEnd::Strong => emit("/strong", ""),
                TagEnd::Strikethrough => emit("/strike", ""),
                TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::Heading(_)
                | TagEnd::HtmlBlock
                | TagEnd::FootnoteDefinition => emit("break", ""),
                _ => {}
            },
            Event::Text(s) if !linked && s.contains("://") => {
                let mut from = 0;
                for range in sb_markdown::url_ranges(&s) {
                    let link = &s[range.clone()];
                    if link.starts_with("https://") || link.starts_with("http://") {
                        emit("text", &s[from..range.start]);
                        emit("link", link);
                        emit("text", link);
                        emit("/link", "");
                        from = range.end;
                    }
                }
                emit("text", &s[from..]);
            }
            Event::Text(s) => emit("text", &s),
            Event::FootnoteReference(s) => emit("reference", &s),
            Event::Html(s) | Event::InlineHtml(s) => emit("html", &s),
            Event::InlineMath(s) => emit("math", &s),
            Event::DisplayMath(s) => emit("displayMath", &s),
            Event::Code(s) => emit("code", &s),
            Event::TaskListMarker(done) => emit("task", if done { "☑" } else { "☐" }),
            Event::SoftBreak => emit("text", " "),
            Event::HardBreak => emit("text", "\n"),
            Event::Rule => emit("rule", ""),
        }
    }
    out.push(b']');
    out
}

fn rules(base: &str, text: &str) -> Gitignore {
    let mut builder = GitignoreBuilder::new(base);
    for line in text.lines() {
        let _ = builder.add_line(None, line);
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

/// SAF document IDs are opaque, so use logical paths and in-memory ignore files.
/// A matching .sb rule (including a negation) wins over nested Git rules.
fn hidden(bytes: &[u8]) -> Vec<u8> {
    // Rules and filenames can contain escaped characters, so deserialize to owned strings.
    let (project, git, entries): (String, Vec<(String, String)>, Vec<(String, bool)>) =
        serde_json::from_slice(bytes).unwrap();
    let project = rules("", &project);
    let git: Vec<_> = git
        .iter()
        .rev()
        .map(|(base, src)| rules(base, src))
        .collect();
    entries
        .into_iter()
        .map(|(path, dir)| {
            let mut matched = project.matched(&path, dir);
            for rule in &git {
                if !matched.is_none() {
                    break;
                }
                matched = rule.matched(&path, dir);
            }
            u8::from(matched.is_ignore())
        })
        .collect()
}

fn bridge(
    mut env: JNIEnv,
    input: JByteArray,
    run: impl FnOnce(&[u8]) -> Vec<u8> + std::panic::UnwindSafe,
) -> jbyteArray {
    let Ok(bytes) = env.convert_byte_array(input) else {
        return ptr::null_mut();
    };
    match catch_unwind(|| run(&bytes)) {
        Ok(result) => env
            .byte_array_from_slice(&result)
            .map_or(ptr::null_mut(), |a| a.into_raw()),
        Err(_) => {
            let _ = env.throw_new("java/io/IOException", "Invalid note or directory");
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_parse(
    env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
    line: jni::sys::jint,
) -> jbyteArray {
    bridge(env, bytes, |data| {
        if line <= 0 {
            return parse(data);
        }
        let text = String::from_utf8_lossy(data);
        parse_target(&text, &[], line_offset(&text, line))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_hidden(
    env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
) -> jbyteArray {
    bridge(env, bytes, hidden)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_annexKey(
    env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
) -> jbyteArray {
    bridge(env, bytes, annex::identify)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_annexScan(
    mut env: JNIEnv,
    _: JClass,
    bytes: JByteArray,
) -> jbyteArray {
    let Ok(root) = env.convert_byte_array(bytes) else {
        return ptr::null_mut();
    };
    let result = catch_unwind(|| {
        let path = std::str::from_utf8(&root).map_err(std::io::Error::other)?;
        annex::scan(std::path::Path::new(path))
    });
    match result {
        Ok(Ok(data)) => env
            .byte_array_from_slice(&data)
            .map_or(ptr::null_mut(), |a| a.into_raw()),
        _ => {
            let _ = env.throw_new(
                "java/io/IOException",
                "Cannot scan local attachment folders",
            );
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_stream() {
        let data = parse(
            "---\ntitle: 你好 🐱\n---\n# A\n\n- [x] **[B](a.md#x)**\n\n~~~sb-query\necho no\n~~~"
                .as_bytes(),
        );
        let events: Vec<String> = serde_json::from_slice(&data).unwrap();
        assert_eq!(
            &events[..4],
            &["meta", r#"{"title":"你好 🐱"}"#, "heading", "1"]
        );
        assert!(
            events
                .windows(4)
                .any(|w| w == ["strong", "", "link", "a.md#x"])
        );
        assert!(events.contains(&"☑".to_owned()));
        assert!(events.ends_with(&[
            "fence".into(),
            "sb-query".into(),
            "source".into(),
            "echo no".into()
        ]));
    }

    #[test]
    fn math_and_literal_code_are_distinct() {
        let source = r#"before $x^2$ after `$not_math$`

$$\frac{1}{n}$$

~~~tex
$sample$
~~~"#;
        let events: Vec<String> = serde_json::from_slice(&parse(source.as_bytes())).unwrap();
        let pairs: Vec<_> = events
            .chunks_exact(2)
            .map(|v| (v[0].as_str(), v[1].as_str()))
            .collect();
        assert!(pairs.contains(&("math", "x^2")));
        assert!(pairs.contains(&("displayMath", r"\frac{1}{n}")));
        assert!(pairs.contains(&("code", "$not_math$")));
        assert!(pairs.contains(&("fence", "tex")));
        assert!(pairs.contains(&("source", "$sample$")));
    }

    #[test]
    fn tables_urls_and_attachments() {
        let source = "|A|B|\n|---|---|\n|网址 https://example.org，结束|![图](a%20b.png)|\n";
        let tokens: Vec<String> = serde_json::from_slice(&parse(source.as_bytes())).unwrap();
        let pairs: Vec<_> = tokens
            .chunks_exact(2)
            .map(|pair| (pair[0].as_str(), pair[1].as_str()))
            .collect();
        assert!(pairs.contains(&("link", "https://example.org")));
        assert!(pairs.contains(&("image", "a%20b.png")));
        assert_eq!(pairs.iter().filter(|p| p.0 == "/cell").count(), 4);
        assert_eq!(pairs.iter().filter(|p| p.0 == "/row").count(), 2);
    }

    #[test]
    fn directory_filters() {
        let data = serde_json::json!([
            "**/resources/\n!keep.md\n/skills/",
            [["", "*.md"], ["a", "!/child.md"]],
            [
                ["a/resources", true],
                ["a/keep.md", false],
                ["a/other.md", false],
                ["a/child.md", false],
                ["skills", true],
                ["a/skills", true]
            ]
        ]);
        assert_eq!(hidden(data.to_string().as_bytes()), [1, 0, 1, 0, 1, 0]);
    }
}

#[cfg(test)]
mod web_tests {
    use super::*;

    fn web_blocks(source: &str, ranges: &[std::ops::Range<usize>]) -> Vec<String> {
        let tokens: Vec<String> = serde_json::from_slice(&parse_expanded(source, ranges)).unwrap();
        tokens
            .chunks_exact(2)
            .filter(|p| p[0] == "web")
            .map(|p| p[1].clone())
            .collect()
    }

    #[test]
    fn only_query_html_can_execute() {
        let html = "<div><input type=search></div>\n<nav><button>More</button></nav>\n<table><tr><td>One</td></tr></table>\n\n<script>filter()</script>";
        let source = format!("## Example\n\n{html}\n\n<script>untrusted()</script>\n");
        assert!(web_blocks(&source, &[]).is_empty());
        let start = source.find(html).unwrap();
        let widgets = web_blocks(&source, &[start..start + html.len()]);
        assert_eq!(widgets.len(), 1);
        assert!(
            widgets[0].contains("input")
                && widgets[0].contains("One")
                && widgets[0].contains("filter()")
        );
        assert!(!widgets[0].contains("untrusted"));
        let joined = format!("{html}\n<script>untrusted()</script>\n");
        assert!(
            web_blocks(&joined, &[0..html.len()])
                .iter()
                .all(|h| !h.contains("untrusted"))
        );
    }

    #[test]
    fn static_tables_code_and_lists_stay_native() {
        let source = "<table><tr><td><a href='/one.md'>One</a></td></tr></table>\n<ul><li>Two</li></ul>\n\n~~~html\n<script>example</script>\n~~~";
        let tokens: Vec<String> =
            serde_json::from_slice(&parse_expanded(source, &[0..source.len()])).unwrap();
        for tag in ["table", "row", "link", "item", "fence"] {
            assert!(tokens.iter().any(|t| t == tag));
        }
        assert!(!tokens.iter().any(|t| t == "web"));
    }

    #[test]
    fn inline_controls_keep_their_script_and_escaped_text() {
        let source =
            "<button onclick='add()'>A &amp; B</button>\n<script>function add(){}</script>";
        let widgets = web_blocks(source, &[0..source.len()]);
        assert_eq!(widgets.len(), 1);
        assert!(widgets[0].contains("A &amp; B") && widgets[0].contains("function add"));
    }

    #[test]
    fn separate_queries_keep_separate_documents() {
        let a = "<div><input></div>\n<script>first()</script>\n";
        let b = "<div><select></select></div>\n<script>second()</script>\n";
        let source = format!("{a}\n{b}");
        let blocks = web_blocks(&source, &[0..a.len(), a.len() + 1..source.len()]);
        assert_eq!(blocks.len(), 2);
        assert!(!blocks[0].contains("second"));
    }
}
