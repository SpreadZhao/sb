//! Map query HTML to the same events as native Markdown tables, lists and links.
//! Emit one isolated document for interactive HTML returned by a trusted query.
use ego_tree::iter::Edge;
use scraper::{Html, Node};

pub fn block(source: &str, query: bool, emit: &mut impl FnMut(&str, &str)) {
    let fragment = Html::parse_fragment(source);
    let elements = || fragment.tree.nodes().filter_map(|n| n.value().as_element());
    if query
        && elements().any(|el| {
            matches!(
                el.name(),
                "script"
                    | "style"
                    | "button"
                    | "input"
                    | "select"
                    | "textarea"
                    | "form"
                    | "details"
                    | "canvas"
                    | "svg"
            ) || el.attrs().any(|(k, _)| k.starts_with("on") && k.len() > 2)
        })
    {
        emit("web", source);
        return;
    }
    if !elements().any(|el| {
        matches!(
            el.name(),
            "table" | "ul" | "ol" | "script" | "style" | "nav"
        ) || el.attr("class") == Some("sb-query-error")
    }) {
        emit("html", source);
        return;
    }
    let mut skip = 0;
    let mut header = false;
    for edge in fragment.root_element().traverse() {
        let (node, open) = match edge {
            Edge::Open(node) => (node, true),
            Edge::Close(node) => (node, false),
        };
        if skip > 0 {
            skip += if open { 1 } else { -1 };
            continue;
        }
        if let Node::Text(text) = node.value() {
            if open && (!text.trim().is_empty() || !text.contains('\n')) {
                emit("text", text);
            }
            continue;
        }
        let Some(el) = node.value().as_element() else {
            continue;
        };
        let tag = el.name();
        if open {
            if matches!(
                tag,
                "script" | "style" | "template" | "nav" | "select" | "button" | "input"
            ) {
                skip = 1;
                continue;
            }
            if let Some(id) = el.attr("id") {
                emit("anchor", id);
            }
        }
        match (tag, open) {
            ("table", true) => emit("table", ""),
            ("table", false) => emit("/table", ""),
            ("thead", _) => header = open,
            ("tr", true) if header => emit("header", ""),
            ("tr", true) => emit("row", ""),
            ("td" | "th", false) => emit("/cell", ""),
            ("tr", false) => emit("/row", ""),
            ("br", true) => emit("text", "\n"),
            ("a", true) => emit("link", el.attr("href").unwrap_or("")),
            ("a", false) => emit("/link", ""),
            ("img", true) => {
                emit("image", el.attr("src").unwrap_or(""));
                emit("text", el.attr("alt").unwrap_or(""));
                emit("/image", "");
            }
            ("ul" | "ol", true) => emit("list", if tag == "ol" { "1" } else { "" }),
            ("ul" | "ol", false) => emit("/list", ""),
            ("li", true) => emit("item", ""),
            ("li" | "p" | "div" | "article" | "pre", false) => emit("break", ""),
            ("small" | "time", true) => emit(
                "text",
                if el.attr("class") == Some("todo-meta") {
                    "\n"
                } else {
                    " "
                },
            ),
            ("strong" | "b", _) => emit(if open { "strong" } else { "/strong" }, ""),
            ("em" | "i", _) => emit(if open { "em" } else { "/em" }, ""),
            ("span", _) if el.attr("class") == Some("tag") => {
                emit(if open { "tag" } else { "/tag" }, "")
            }
            _ => {}
        }
    }
}
