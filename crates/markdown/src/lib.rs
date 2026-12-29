//! Shared, renderer-independent parser for Second Brain notes.
use linkify::{LinkFinder, LinkKind};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{ops::Range, sync::LazyLock};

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

pub fn block_text<'a>(events: &mut impl Iterator<Item = Event<'a>>, end: TagEnd) -> String {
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

/// Consume the file's YAML header, leaving the first body event in the iterator.
pub fn take_frontmatter<'a>(
    source: &str,
    events: &mut std::iter::Peekable<impl Iterator<Item = (Event<'a>, Range<usize>)>>,
) -> Option<(String, Range<usize>)> {
    let (Event::Start(Tag::MetadataBlock(kind)), range) = events.peek()? else {
        return None;
    };
    if !source[..range.start]
        .trim_start_matches('\u{feff}')
        .is_empty()
    {
        return None;
    }
    let end = TagEnd::MetadataBlock(*kind);
    let range = range.clone();
    events.next();
    let yaml = block_text(&mut events.map(|(event, _)| event), end);
    Some((yaml, range))
}

static FINDER: LazyLock<LinkFinder> = LazyLock::new(|| {
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
});

/// Byte ranges of bare URLs in prose. The renderer chooses which schemes to handle.
pub fn url_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut offset = 0;
    // Fullwidth CJK punctuation and closing brackets that terminate a bare URL in prose.
    const PUNCTUATION: &[char] = &[
        '\u{ff0c}', '\u{3002}', '\u{ff1b}', '\u{ff01}', '\u{ff1f}', '\u{3001}', '\u{ff09}',
        '\u{3011}', '\u{300b}', '\u{300d}', '\u{300f}',
    ];
    text.split_inclusive(PUNCTUATION).flat_map(move |part| {
        let base = offset;
        offset += part.len();
        FINDER
            .links(part.trim_end_matches(PUNCTUATION))
            .map(move |link| base + link.start()..base + link.end())
    })
}
