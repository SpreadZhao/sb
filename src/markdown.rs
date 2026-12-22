//! CommonMark parsing and HTML rendering with lazy MathML, Mermaid SVG, and bare links.
use crate::links;
use base64::{Engine, engine::general_purpose::STANDARD};
use math_core::{LatexToMathML, MathDisplay};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};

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

/// Render an existing event stream with lazy math, diagram, and bare-URL handling.
pub fn render_events<'a>(input: impl Iterator<Item = Event<'a>>) -> String {
    let mut input = pulldown_cmark::TextMergeStream::new(input);
    let mut literal_depth = 0usize;
    let mut converter: Option<LatexToMathML> = None;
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
                    let converter = converter.get_or_insert_with(LatexToMathML::default);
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
