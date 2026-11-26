use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use secondbrain::{
    document::{Document, FIELDS},
    events as markdown_events, render_events, task_anchors,
};
use std::{env, io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

fn query(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if info.as_ref() == "sb-query")
}

async fn output(pipe: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut data = Vec::new();
    pipe.take(LIMIT + 1).read_to_end(&mut data).await?;
    if data.len() as u64 > LIMIT {
        return Err(io::Error::other("sb-query output exceeded 16 MiB"));
    }
    Ok(data)
}

#[cfg(unix)]
struct ProcessGroup(Option<u32>);
#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(pid as i32),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
}

async fn run(root: &Path, path: &Path, script: &str, record: &[u8]) -> io::Result<String> {
    let exe = env::current_exe()?;
    let mut dirs = vec![exe.parent().expect("executable directory").to_path_buf()];
    dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let mut cmd = Command::new("bash");
    cmd.args([
        "--noprofile",
        "--norc",
        "-e",
        "-o",
        "pipefail",
        "-c",
        script,
    ])
    .current_dir(root)
    .env("SB_NOTE", path)
    .env_remove("BASH_ENV")
    .env("PATH", env::join_paths(dirs).map_err(io::Error::other)?)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    #[cfg(unix)]
    let mut group = ProcessGroup(child.id());
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let send = async move {
        match stdin.write_all(record).await {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result,
        }
    };
    let (status, (), out, err) = timeout(Duration::from_secs(120), async {
        tokio::try_join!(child.wait(), send, output(stdout), output(stderr))
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "sb-query exceeded 120 seconds"))??;
    #[cfg(unix)]
    {
        group.0 = None;
    }
    if !status.success() {
        return Err(io::Error::other(format!(
            "bash {status}\n{}",
            String::from_utf8_lossy(&err).trim_end()
        )));
    }
    String::from_utf8(out).map_err(io::Error::other)
}

pub async fn page(root: &Path, path: &Path, source: &str) -> io::Result<String> {
    let document = Document::parse(source);
    if !document.events.iter().any(|(event, _)| query(event)) {
        return Ok(render_events(task_anchors(source, document.events.into_iter())).html);
    }
    let mut record = serde_json::to_vec(&document.record(path, FIELDS)?)?;
    record.push(b'\n');
    let mut events = task_anchors(source, document.events.into_iter());
    let mut page = Vec::new();
    while let Some(event) = events.next() {
        if !query(&event) {
            page.push(event);
            continue;
        }
        let mut script = String::new();
        for part in events.by_ref() {
            match part {
                Event::Text(text) => script.push_str(&text),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        let fragment = match run(root, path, &script, &record).await {
            Ok(markdown) => render_events(markdown_events(&markdown)).html,
            Err(error) => {
                maud::html! { pre class="sb-query-error" { code { (error) } } }.into_string()
            }
        };
        let block = maud::html! { div class="sb-query" { (maud::PreEscaped(fragment)) } };
        page.push(Event::Html(block.into_string().into()));
    }
    Ok(render_events(page.into_iter()).html)
}
