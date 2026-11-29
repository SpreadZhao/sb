use linkify::{LinkFinder, LinkKind};
use maud::{Markup, Render, html};
use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};
use std::sync::LazyLock;
use url::Url;

static FINDER: LazyLock<LinkFinder> = LazyLock::new(|| {
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
});

/// Return markup only when there is a web address to link.
pub(crate) fn web_links(text: &str) -> Option<Markup> {
    if !text.contains("://") {
        return None;
    }
    let mut out = String::new();
    let mut end = 0;
    let mut offset = 0;
    // CJK prose often places the next sentence directly after the URL.
    const PUNCTUATION: &[char] = &[
        '，', '。', '；', '！', '？', '、', '）', '】', '》', '」', '』',
    ];
    for part in text.split_inclusive(PUNCTUATION) {
        for link in FINDER.links(part.trim_end_matches(PUNCTUATION)) {
            let address = link.as_str();
            if !Url::parse(address).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
                continue;
            }
            text[end..offset + link.start()].render_to(&mut out);
            html! { a href=(address) { (address) } }.render_to(&mut out);
            end = offset + link.end();
        }
        offset += part.len();
    }
    if end == 0 {
        return None;
    }
    text[end..].render_to(&mut out);
    Some(maud::PreEscaped(out))
}

fn plain(text: &str) -> Markup {
    web_links(text).unwrap_or_else(|| html! { (text) })
}

/// Only links are interpreted in a YAML string. Keep the surrounding source literal.
pub fn property_text(text: &str) -> Markup {
    if !text.contains(['[', '<', '`']) {
        return plain(text);
    }
    let mut events = Parser::new(text).into_offset_iter();
    let mut out = String::new();
    let mut end = 0;
    while let Some((event, range)) = events.next() {
        if range.start < end {
            continue;
        }
        let markup = match event {
            Event::Start(Tag::Link {
                dest_url,
                link_type,
                title,
                ..
            }) => {
                let mut label = String::new();
                for (part, _) in events.by_ref() {
                    match part {
                        Event::Text(s) | Event::Code(s) => label.push_str(&s),
                        Event::SoftBreak | Event::HardBreak => label.push(' '),
                        Event::End(TagEnd::Link) => break,
                        _ => {}
                    }
                }
                let href = if link_type == LinkType::Email {
                    format!("mailto:{dest_url}")
                } else {
                    dest_url.to_string()
                };
                static BASE: LazyLock<Url> =
                    LazyLock::new(|| Url::parse("http://localhost/").unwrap());
                if BASE
                    .join(&href)
                    .is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "mailto"))
                {
                    html! { a href=(href) title=[(!title.is_empty()).then_some(title.as_ref())] { (label) } }
                } else {
                    html! { (&text[range.clone()]) }
                }
            }
            Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::Start(Tag::Image { .. } | Tag::CodeBlock(_)) => {
                html! { (&text[range.clone()]) }
            }
            _ => continue,
        };
        plain(&text[end..range.start]).render_to(&mut out);
        markup.render_to(&mut out);
        end = range.end;
    }
    plain(&text[end..]).render_to(&mut out);
    maud::PreEscaped(out)
}
