use secondbrain::{Backlinks, render};
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn links_in_note_text_and_properties_preserve_literal_contexts() {
    use secondbrain::links::property_text;
    let prose = "See https://example.org/page?q=1&b=2\u{3002}Also [another](other.md#part).";
    for html in [render(prose), property_text(prose).into_string()] {
        assert!(
            html.contains(
                "<a href=\"https://example.org/page?q=1&amp;b=2\">https://example.org/page?q=1&amp;b=2</a>\u{3002}"
            ),
            "{html}"
        );
        assert!(html.contains(r#"<a href="other.md#part">another</a>"#));
    }
    let sample = "Existing [https://example.org](other.md) and <a href='other.md'>https://example.org</a>\n\n`https://example.org`\n\n```text\nhttps://example.org\n```";
    assert_eq!(render(sample).matches("<a href=").count(), 2);
    assert!(
        !property_text("<img src=x onerror=oops>")
            .into_string()
            .contains("<img")
    );
    assert!(
        !property_text("[link](javascript:alert(1))")
            .into_string()
            .contains("<a ")
    );
}

#[test]
fn metadata_blocks_are_omitted_and_raw_html_is_kept() {
    let source = "---\nx: 1\n---\n\nText\n\n---\nx: [2, 3]\n---\n\n<video controls></video>";
    let html = render(source);
    assert!(html.contains("<p>Text</p>"));
    assert!(html.contains("<video controls></video>"));
    assert!(!html.contains("x:"));
}

#[test]
fn inline_tags_remain_html_in_prose_and_tasks_and_literal_in_code() {
    let html = render(
        r#"<span class="tag">courses/os</span> #plain

- [ ] Read scheduler <span class="tag">TODO</span>

`<span class="tag">inline-example</span>`

```html
<span class="tag">fenced-example</span>
```
"#,
    );
    assert!(html.contains(r#"<span class="tag">courses/os</span> #plain"#));
    assert!(html.contains(r#"Read scheduler <span class="tag">TODO</span></li>"#));
    assert_eq!(html.matches(r#"<span class="tag">"#).count(), 2);
    for example in ["inline-example", "fenced-example"] {
        assert!(html.contains(&format!("&gt;{example}&lt;/span&gt;")));
    }
}

#[test]
fn backlinks_use_browser_urls_and_only_real_markdown_links() {
    let root = std::env::temp_dir().join(format!(
        "secondbrain-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(root.join("a b.md"), "# Target\n\n[self](a%20b.md)").unwrap();
    fs::write(root.join("笔记.md"), "# CJK").unwrap();
    fs::write(root.join("plain.md"), "# Plain").unwrap();
    fs::write(
        root.join("notes/source.md"),
        "[relative](../a%20b.md#p) [root](/a%20b.md) [missing](/gone.md) [cjk](/%E7%AC%94%E8%AE%B0.md) [plain](../plain.md)",
    )
    .unwrap();
    fs::write(
        root.join("other.md"),
        "`[example](a%20b.md)` [external](https://example.org/a%20b.md) [local](http://localhost:8080/a%20b.md) [cjk2](笔记.md)",
    )
    .unwrap();
    let index = Backlinks::scan(&root).unwrap();
    assert_eq!(
        index.sources("/a%20b.md").collect::<Vec<_>>(),
        ["/a%20b.md", "/notes/source.md"]
    );
    assert_eq!(
        Backlinks::sources_for(&root, "/a%20b.md").unwrap(),
        ["/notes/source.md"]
    );
    assert_eq!(
        Backlinks::sources_for(&root, "/plain.md").unwrap(),
        ["/notes/source.md"]
    );
    assert_eq!(
        Backlinks::sources_for(&root, "/%E7%AC%94%E8%AE%B0.md").unwrap(),
        ["/notes/source.md", "/other.md"]
    );
    assert_eq!(index.sources("/gone.md").count(), 0);
    assert!(
        Backlinks::sources_for(&root, "/gone.md")
            .unwrap()
            .is_empty()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn render_tables_equations_and_only_mermaid_fences() {
    let html = render(
        r#"| equation |
| --- |
| $a^2$ |

$$
\frac{a}{b}
$$

`$literal$`

```mermaid
flowchart LR
A --> B
```

```text
flowchart LR
A --> B
```

$\unknownMacro$ after
"#,
    );
    assert!(html.contains("<table>"));
    assert!(html.contains("<msup>"));
    assert!(html.contains("<mfrac>"));
    assert!(html.contains("<code>$literal$</code>"));
    assert_eq!(html.matches("data:image/svg+xml;base64,").count(), 1);
    assert!(html.contains("<code class=\"language-text\">flowchart"));
    assert!(html.contains("\\unknownMacro"));
    assert!(html.contains(" after"));
}

#[test]
fn native_extensions_render_in_prose_and_leave_query_blocks_literal() {
    let body = render(
        "> [!TIP]\n> Usage\n\n- [x] ~~old~~ ~2~ ^2^ H<sub>2</sub>O m<sup>2</sup> [^1]\n\n[^1]: Footnote\n\n```tasks\n- [ ] ~~raw~~\n```",
    );
    for fragment in [
        "markdown-alert-tip",
        "type=\"checkbox\"",
        "<del>old</del>",
        "<del>2</del> ^2^ H<sub>2</sub>O m<sup>2</sup>",
        "footnote-definition",
        "<code class=\"language-tasks\">- [ ] ~~raw~~",
    ] {
        assert!(body.contains(fragment), "missing {fragment}: {body}");
    }
}
