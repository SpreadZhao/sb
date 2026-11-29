use secondbrain::{Backlinks, render};
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

#[test]
fn links_in_note_text_and_properties_preserve_literal_contexts() {
    use secondbrain::links::property_text;
    let prose = "见https://example.org/page?q=1&b=2。另见[另一篇](other.md#part)。";
    for html in [render(prose).html, property_text(prose).into_string()] {
        assert!(html.contains(r#"<a href="https://example.org/page?q=1&amp;b=2">https://example.org/page?q=1&amp;b=2</a>。"#), "{html}");
        assert!(html.contains(r#"<a href="other.md#part">另一篇</a>"#));
    }
    let sample = "已有 [https://example.org](other.md) 和 <a href='other.md'>https://example.org</a>\n\n`https://example.org`\n\n```text\nhttps://example.org\n```";
    assert_eq!(render(sample).html.matches("<a href=").count(), 2);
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
fn metadata_is_ordered_raw_text_and_html_is_kept() {
    let source = "---\nx: 1\n---\n\n文字\n\n---\nx: [2, 3]\n---\n\n<video controls></video>";
    let note = render(source);
    assert_eq!(note.metadata, ["x: 1\n", "x: [2, 3]\n"]);
    assert!(note.html.contains("<p>文字</p>"));
    assert!(note.html.contains("<video controls></video>"));
    assert!(!note.html.contains("x:"));
}

#[test]
fn inline_tags_remain_html_in_prose_and_tasks_and_literal_in_code() {
    let note = render(
        r#"<span class="tag">课程/操作系统</span> #普通文字

- [ ] 读调度器 <span class="tag">TODO</span>

`<span class="tag">行内示例</span>`

```html
<span class="tag">围栏示例</span>
```
"#,
    );
    assert!(
        note.html
            .contains(r#"<span class="tag">课程/操作系统</span> #普通文字"#)
    );
    assert!(
        note.html
            .contains(r#"读调度器 <span class="tag">TODO</span></li>"#)
    );
    assert_eq!(note.html.matches(r#"<span class="tag">"#).count(), 2);
    for example in ["行内示例", "围栏示例"] {
        assert!(note.html.contains(&format!("&gt;{example}&lt;/span&gt;")));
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
    fs::write(root.join("a b.md"), "# Target").unwrap();
    fs::write(
        root.join("notes/source.md"),
        "[relative](../a%20b.md#p) [root](/a%20b.md) [missing](/gone.md)",
    )
    .unwrap();
    fs::write(
        root.join("other.md"),
        "`[example](a%20b.md)` [external](https://example.org/a%20b.md)",
    )
    .unwrap();
    let site = Url::parse("http://localhost:12345/").unwrap();
    let index = Backlinks::scan(&root, &site).unwrap();
    assert_eq!(
        index.sources("/a%20b.md").collect::<Vec<_>>(),
        ["/notes/source.md"]
    );
    assert_eq!(index.sources("/gone.md").count(), 0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn render_tables_equations_and_only_mermaid_fences() {
    let note = render(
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
    assert!(note.html.contains("<table>"));
    assert!(note.html.contains("<msup>"));
    assert!(note.html.contains("<mfrac>"));
    assert!(note.html.contains("<code>$literal$</code>"));
    assert_eq!(note.html.matches("data:image/svg+xml;base64,").count(), 1);
    assert!(
        note.html
            .contains("<code class=\"language-text\">flowchart")
    );
    assert!(note.html.contains("\\unknownMacro"));
    assert!(note.html.contains(" after"));
}

#[test]
fn native_extensions_render_in_prose_and_leave_query_blocks_literal() {
    let body = render("> [!TIP]\n> 用法\n\n- [x] ~~旧~~ ~2~ ^2^ H<sub>2</sub>O m<sup>2</sup> [^1]\n\n[^1]: 注释\n\n```tasks\n- [ ] ~~原文~~\n```").html;
    for fragment in [
        "markdown-alert-tip",
        "type=\"checkbox\"",
        "<del>旧</del>",
        "<del>2</del> ^2^ H<sub>2</sub>O m<sup>2</sup>",
        "footnote-definition",
        "<code class=\"language-tasks\">- [ ] ~~原文~~",
    ] {
        assert!(body.contains(fragment), "missing {fragment}: {body}");
    }
}
