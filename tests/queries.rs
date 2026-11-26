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
    let source = "---\ntags: [课程]\n---\n\n## 调度\n\n- [ ] 父 <span class=\"tag\">父</span> [讲义][ref]\n  - [x] 子 <span class=\"tag\">子</span>\n\n~~~sb-query\nprintf example\n~~~\n\n[ref]: book.md\n";
    let doc = Document::parse(source);
    let path = Path::new("资料/笔记.md");
    let record = doc.record(path, FIELDS).unwrap();
    assert_eq!(
        doc.record(path, &["meta", "tags"]).unwrap(),
        json!({"meta":{"tags":["课程"]},"tags":["父","子"]})
    );
    assert_eq!(record["source"], source);
    assert!(record.get("version").is_none() && record.get("diagnostics").is_none());
    assert_eq!(record["nodes"][1]["data"], json!({"level":"H2"}));
    let span = record["nodes"][1]["children"][0]["range"]
        .as_array()
        .unwrap();
    assert_eq!(
        &source[span[0].as_u64().unwrap() as usize..span[1].as_u64().unwrap() as usize],
        "调度"
    );
    assert_eq!(record["references"]["ref"]["dest_url"], "book.md");
    assert_eq!(record["tasks"][0]["tags"], json!(["父"]));
    assert!(
        !record["tasks"][0]["html"]
            .as_str()
            .unwrap()
            .contains("<ul>")
    );
    assert_eq!(record["tasks"][1]["tags"], json!(["子"]));
    assert_eq!(record["tasks"][1]["checked"], true);
    assert!(
        record["tasks"][0]["html"]
            .as_str()
            .unwrap()
            .contains("href=\"/%E8%B5%84%E6%96%99/book.md\"")
    );
    assert_eq!(record["nodes"][3]["data"]["Fenced"], "sb-query");
    let bad = Document::parse("---\ntags: [\n---\n\n正文")
        .record(path, FIELDS)
        .unwrap();
    assert!(bad["meta"].is_null() && bad["diagnostics"].is_array() && bad["nodes"].is_array());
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
    fn start(queries: bool) -> Self {
        let root = std::env::temp_dir().join(format!(
            "sb-query-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("other.md"), "---\nmessage: first\n---\n").unwrap();
        let page = r#"before

~~~sb-query
read -r note
[[ $note == *index.md* ]]
sb read --fields meta other.md
printf '\n~~~sb-query\nprintf GENERATED\n~~~\n'
~~~

~~~sb-query
printf '<bad>' >&2
exit 7
~~~

after
"#;
        fs::write(root.join("index.md"), page).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sb"));
        cmd.arg("serve");
        if queries {
            cmd.arg("--queries");
        }
        let mut child = cmd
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
    fn get(&self) -> String {
        let mut stream =
            TcpStream::connect((self.url.host_str().unwrap(), self.url.port().unwrap())).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        stream
            .write_all(b"GET /index.md HTTP/1.0\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut html = String::new();
        stream.read_to_string(&mut html).unwrap();
        html
    }
}

#[test]
fn query_pages_see_current_files_and_render_generated_fences_once() {
    let server = Server::start(true);
    let first = server.get();
    assert!(
        first.contains("first")
            && first.contains("<code class=\"language-sb-query\">printf GENERATED")
    );
    assert!(
        first.contains("exit status: 7")
            && first.contains("&lt;bad&gt;")
            && first.contains("<p>after</p>")
    );
    fs::write(
        server.root.join("other.md"),
        "---\nmessage: refreshed\n---\n",
    )
    .unwrap();
    let next = server.get();
    assert!(next.contains("refreshed") && !next.contains("first"));
    let plain = Server::start(false).get();
    assert!(plain.contains("sb read --fields") && !plain.contains("sb-query-error"));
}
