use secondbrain::document::{Document, FIELDS};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

#[test]
fn read_keeps_source_structure_and_scopes_task_html() {
    let source = "---\ntags: [systems]\n---\n\n## Scheduling\n\n- [ ] parent <span class=\"tag\">parent</span> [slides][ref]\n  - [x] child <span class=\"tag\">child</span>\n\n~~~sb-query\nprintf example\n~~~\n\n[ref]: book.md\n";
    let doc = Document::parse(source);
    let path = Path::new("café/note.md");
    let record = doc.record(path, FIELDS).unwrap();
    assert_eq!(
        doc.record(path, &["meta", "tags"]).unwrap(),
        json!({"meta":{"tags":["systems"]},"tags":["parent","child"]})
    );
    assert_eq!(record["source"], source);
    assert!(record.get("diagnostics").is_none());
    assert_eq!(record["nodes"][1]["data"], json!({"level":"H2"}));
    let span = record["nodes"][1]["children"][0]["range"]
        .as_array()
        .unwrap();
    assert_eq!(
        &source[span[0].as_u64().unwrap() as usize..span[1].as_u64().unwrap() as usize],
        "Scheduling"
    );
    assert_eq!(record["references"]["ref"]["dest_url"], "book.md");
    assert_eq!(record["tasks"][0]["tags"], json!(["parent"]));
    assert!(
        !record["tasks"][0]["html"]
            .as_str()
            .unwrap()
            .contains("<ul>")
    );
    assert_eq!(record["tasks"][1]["tags"], json!(["child"]));
    assert_eq!(record["tasks"][1]["checked"], true);
    assert!(
        record["tasks"][0]["html"]
            .as_str()
            .unwrap()
            .contains("href=\"/caf%C3%A9/book.md\"")
    );
    assert_eq!(record["nodes"][3]["data"]["Fenced"], "sb-query");
    let bad = Document::parse("---\ntags: [\n---\n\nBody")
        .record(path, FIELDS)
        .unwrap();
    assert!(bad["meta"].is_null() && bad["diagnostics"].is_array() && bad["nodes"].is_array());
}

#[test]
fn todos_keep_completion_dates_and_resolve_links_in_the_source_note() {
    let note = r#"Inline <span data-todo>follow up</span>.

- <span data-todo id="work" data-status="done" data-completed="2026-07-04T15:20:00+08:00" data-priority="0" data-tags="TODO/link" data-task-id="t1" data-depends-on="a b">Read [notes](book.md#part)</span>
  - [ ] Exercise

- <span data-todo data-status="done">Unrecorded completion</span>

`<span data-todo>example</span>`

```html
<span data-todo>source</span>
```
"#;
    let record = Document::parse(note)
        .record(Path::new("notes/log.md"), &["todos", "tasks", "tags"])
        .unwrap();
    let todos = record["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 3);
    assert_eq!(todos[0]["status"], "todo");
    assert!(todos[0]["priority"].is_null());
    assert!(todos[0].get("legacy_id").is_none());
    assert_eq!(todos[1]["text"], "Read notes");
    assert_eq!(
        todos[1]["html"],
        "Read <a href=\"/notes/book.md#part\">notes</a>"
    );
    assert_eq!(todos[1]["completed"], "2026-07-04T15:20:00+08:00");
    assert_eq!(todos[1]["task_id"], "t1");
    assert_eq!(todos[1]["depends_on"], json!(["a", "b"]));
    assert_eq!(todos[1]["priority"], 0);
    assert_eq!(todos[1]["url"], "/notes/log.md#work");
    assert!(todos[2]["completed"].is_null());
    assert_eq!(record["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(record["tags"], json!(["TODO", "TODO/link"]));
}

struct Server {
    child: Child,
    root: PathBuf,
    url: Url,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Server {
    fn start() -> Self {
        let root = std::env::temp_dir().join(format!(
            "sb-query-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let page = r#"---
message: first
---
[before][generated]

> [!NOTE]
> ~~~sb-query
> printf 'one\n\ntwo\n\n\n'
> ~~~
>
> still quoted

- ~~~sb-query
  printf 'first item\n\nsecond paragraph\n'
  ~~~

~~~~sb-query
if read -r input; then exit 1; fi
touch served
sb read --fields meta index.md
printf '\n[generated]: generated.md\n\n[output][shared]\n\n~~~sb-query\nprintf GENERATED\n~~~\n'
~~~~

~~~sb-query
printf '<bad>' >&2
exit 7
~~~

after

- [ ] <a id="manual-task"></a> task

[shared]: shared.md

> ~~~sb-query
> printf unclosed
outside the quote
"#;
        fs::write(root.join("index.md"), page).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sb"));
        let mut child = cmd
            .arg("serve")
            .arg(&root)
            .env("SECONDBRAIN_PORT", "0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut addr = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut addr)
            .unwrap();
        Self {
            child,
            root,
            url: Url::parse(addr.trim()).unwrap(),
        }
    }
    fn request(&self, method: &str) -> String {
        self.request_path(method, "/index.md")
    }
    fn request_path(&self, method: &str, path: &str) -> String {
        let mut stream =
            TcpStream::connect((self.url.host_str().unwrap(), self.url.port().unwrap())).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        stream
            .write_all(format!("{method} {path} HTTP/1.0\r\nHost: localhost\r\n\r\n").as_bytes())
            .unwrap();
        let mut html = String::new();
        stream.read_to_string(&mut html).unwrap();
        html
    }
}

#[test]
fn hover_renders_static_body_without_running_queries() {
    let server = Server::start();
    let response = server.request_path("GET", "/.sb/preview?path=%2Findex.md");
    assert!(response.starts_with("HTTP/1.0 200") || response.starts_with("HTTP/1.1 200"));
    let html: String = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert!(html.contains("manual-task") && html.contains("data-sb-preview-query"));
    assert!(
        !html.contains("touch served")
            && !html.contains("sb-files")
            && !html.contains("sb-backlinks")
    );
    assert!(!server.root.join("served").exists());
}

#[test]
fn note_properties_render_the_file_header_in_order() {
    let server = Server::start();
    let path = server.root.join("index.md");
    fs::write(&path, "---\nz: \"007\"\ntags: [one, two]\na: {b: '<img>', a: false}\n---\nBody\n\n---\nlater: not a header\n---\n").unwrap();
    let page = server.request("GET");
    let main = page
        .split_once("<main>")
        .unwrap()
        .1
        .split_once("</main>")
        .unwrap()
        .0;
    let keys: Vec<_> = main
        .split("data-field=\"")
        .skip(1)
        .map(|part| part.split('"').next().unwrap())
        .collect();
    assert_eq!(keys, ["z", "tags", "a", "b", "a"]);
    assert!(main.contains(">007<") && main.contains(r#"<span class="tag">two</span>"#));
    assert!(
        main.contains("&lt;img&gt;") && main.contains(">false<") && main.contains("<p>Body</p>")
    );

    fs::write(&path, "---\nbad: [\n---\nBody").unwrap();
    assert!(server.request("GET").contains("<pre>bad: [\n</pre>"));
    fs::write(
        &path,
        "```sb-query\nprintf '%s\\n' '---' 'from_query: true' '---' 'Body'\n```",
    )
    .unwrap();
    assert!(!server.request("GET").contains(r#"data-field="from_query""#));
}

#[test]
fn query_pages_see_current_files_and_render_generated_fences_once() {
    let server = Server::start();
    assert!(server.request("HEAD").starts_with("HTTP/1.0 200"));
    assert!(!server.root.join("served").exists());
    let first = server.request("GET");
    assert!(server.root.join("served").is_file());
    assert!(
        first.contains("first")
            && first.contains("<code class=\"language-sb-query\">printf GENERATED")
    );
    assert!(
        first.contains("exit status: 7")
            && first.contains("&lt;bad&gt;")
            && first.contains("<p>after</p>")
    );
    assert!(first.contains("<a href=\"generated.md\">before</a>"));
    assert!(first.contains("<a href=\"shared.md\">output</a>"));
    assert!(first.contains("<p>one</p>\n<p>two</p>\n<p>still quoted</p>\n</blockquote>"));
    assert!(first.contains("<p>unclosed</p>\n</blockquote>\n<p>outside the quote</p>"));
    assert!(first.contains("<li>\n<p>first item</p>\n<p>second paragraph</p>\n</li>"));
    assert!(first.contains("id=\"manual-task\""));
    let path = server.root.join("index.md");
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("message: first", "message: refreshed"),
    )
    .unwrap();
    let next = server.request("GET");
    assert!(next.contains("refreshed") && !next.contains("\"message\":\"first\""));
}

#[test]
fn unified_search_orders_files_before_yaml_values_and_body() {
    let server = Server::start();
    let search = |q: &str| -> serde_json::Value {
        let response = server.request_path("GET", &format!("/.sb/search?scope=content&q={q}"));
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let note = "---\nteam: [{label: XYZ, flags: [742, false, null]}] # private\n---\nxyz body";
    fs::write(server.root.join("xyz.md"), note).unwrap();
    fs::create_dir(server.root.join("x")).unwrap();
    fs::write(server.root.join("x/y-z.pdf"), []).unwrap();
    fs::write(server.root.join("meta.md"), note).unwrap();
    fs::write(server.root.join("bad.md"), "---\nxyz: [\n---\nxyz").unwrap();
    fs::write(server.root.join("other.yml"), "label: xyz").unwrap();
    for n in 0..50 {
        fs::write(server.root.join(format!("note{n}.md")), "XYZ").unwrap();
    }
    let result = search("xyz");
    assert_eq!(result["total"], 54);
    assert_eq!(result["hits"].as_array().unwrap().len(), 50);
    let hits = &result["hits"];
    assert_eq!(hits[0]["path"], "xyz.md");
    assert_eq!(hits[1]["path"], "x/y-z.pdf");
    assert_eq!(hits[2]["kind"], "yaml");
    assert_eq!(hits[2]["field"], json!(["team", 0, "label"]));
    assert_eq!(hits[2]["excerpt"]["matched"], "XYZ");
    assert_eq!(hits[3]["path"], "bad.md");
    assert_eq!(hits[3]["excerpt"]["line"], 4);
    for (index, scalar) in ["742", "false", "null"].iter().enumerate() {
        assert_eq!(
            search(scalar)["hits"][0]["field"],
            json!(["team", 0, "flags", index])
        );
    }
    for q in ["private", "flags", "label"] {
        assert_eq!(search(q)["total"], 0);
    }
    fs::write(
        server.root.join("meta.md"),
        "---\nowner: updated\n---\nbody",
    )
    .unwrap();
    assert_eq!(search("updated")["hits"][0]["field"], json!(["owner"]));
}

#[test]
fn search_respects_project_and_git_ignore_rules() {
    let server = Server::start();
    let search = |q: &str| -> Vec<String> {
        let response = server.request_path("GET", &format!("/.sb/search?q={q}"));
        let json: serde_json::Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        json["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["path"].as_str().unwrap().to_owned())
            .collect()
    };
    for dir in [
        ".sb/css",
        ".agents",
        "skills/tutor",
        "posts/resources",
        "drafts",
    ] {
        fs::create_dir_all(server.root.join(dir)).unwrap();
    }
    for (file, body) in [
        (".sb/css/needle.css", "needle"),
        (".agents/needle.md", "needle"),
        ("skills/tutor/SKILL.md", "needle"),
        ("posts/keep.md", "needle"),
        ("posts/resources/needle.png", "png"),
        ("drafts/public.md", "needle"),
        ("drafts/private.md", "needle"),
        ("ignored.md", "needle"),
    ] {
        fs::write(server.root.join(file), body).unwrap();
    }
    fs::write(server.root.join(".gitignore"), "/ignored.md\n/drafts/\n").unwrap();
    fs::write(
        server.root.join(".sb/ignore"),
        ".*\n/skills/\n**/resources/\n!/drafts/\n/drafts/private.md\n",
    )
    .unwrap();
    assert_eq!(search("needle"), vec!["posts/keep.md", "drafts/public.md"]);
    assert!(search("gitignore").is_empty());
    // Direct URLs to ignored attachments remain accessible.
    let asset = server.request_path("GET", "/posts/resources/needle.png");
    let (head, body) = asset.split_once("\r\n\r\n").unwrap();
    assert!(head.contains("200 OK") && body == "png");
    // Updating .sb/ignore takes effect on the next search request.
    fs::write(server.root.join(".sb/ignore"), ".*\n").unwrap();
    assert_eq!(
        search("needle"),
        vec![
            "posts/resources/needle.png",
            "posts/keep.md",
            "skills/tutor/SKILL.md",
        ]
    );
}
