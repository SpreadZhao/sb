use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::{env, io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

fn query(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if info.as_ref() == "sb-query")
}

/// Render the note body for a hover without launching any query processes.
pub fn preview(source: &str) -> String {
    let mut events = secondbrain::events(source);
    let body = std::iter::from_fn(|| {
        let event = events.next()?;
        if !query(&event) {
            return Some(event);
        }
        events
            .by_ref()
            .find(|part| matches!(part, Event::End(TagEnd::CodeBlock)));
        Some(Event::Html(
            "<p data-sb-preview-query>Open note to run query.</p>".into(),
        ))
    });
    secondbrain::render_events(body)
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

async fn run(root: &Path, script: &str) -> io::Result<String> {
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
    .env_remove("BASH_ENV")
    .env("PATH", env::join_paths(dirs).map_err(io::Error::other)?)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    #[cfg(unix)]
    let mut group = ProcessGroup(child.id());
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (status, out, err) = timeout(Duration::from_secs(120), async {
        tokio::try_join!(child.wait(), output(stdout), output(stderr))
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

pub async fn expand(root: &Path, source: &str) -> String {
    let mut events = secondbrain::events(source).into_offset_iter();
    let mut expanded = String::new();
    let mut copied = 0;
    while let Some((event, range)) = events.next() {
        if !query(&event) {
            continue;
        }
        let mut script = String::new();
        for (part, _) in events.by_ref() {
            match part {
                Event::Text(text) => script.push_str(&text),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        let fragment = match run(root, &script).await {
            Ok(markdown) => markdown,
            Err(error) => maud::html! { pre class="sb-query-error" { code { (error) } } }
                .into_string()
                .replace('\n', "&#10;"),
        };
        expanded.push_str(&source[copied..range.start]);
        let line_start = source[..range.start]
            .rfind(['\r', '\n'])
            .map_or(0, |i| i + 1);
        // Subsequent lines stay in the same container. A list marker on the
        // opening line becomes indentation, while quote markers repeat.
        let prefix: String = source[line_start..range.start]
            .chars()
            .map(|c| match c {
                ' ' | '\t' | '>' => c,
                _ => ' ',
            })
            .collect();
        let tail = &source[range.end..];
        let tail_starts_with_break = tail.starts_with(['\r', '\n']);
        let consumed_line_break = source[..range.end].ends_with('\n');
        let fragment = if tail_starts_with_break && !consumed_line_break {
            fragment
                .strip_suffix("\r\n")
                .or_else(|| fragment.strip_suffix('\n'))
                .unwrap_or(&fragment)
        } else {
            &fragment
        };
        let mut lines = fragment.split_inclusive('\n');
        if let Some(first) = lines.next() {
            expanded.push_str(first);
        }
        for line in lines {
            expanded.push_str(&prefix);
            expanded.push_str(line);
        }
        if consumed_line_break && !tail.is_empty() {
            // An unclosed fence can end at its container's boundary. Keep the
            // next line from becoming a continuation of the generated text.
            if !fragment.ends_with('\n') {
                expanded.push('\n');
            }
            if !tail_starts_with_break {
                expanded.push('\n');
            }
        } else if fragment.ends_with('\n') && tail_starts_with_break {
            expanded.push_str(&prefix);
        }
        copied = range.end;
    }
    expanded.push_str(&source[copied..]);
    expanded
}
