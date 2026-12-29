//! Shared Bash execution and one-pass Markdown expansion. Each platform supplies its command and PATH.
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

pub fn query(event: &Event<'_>) -> bool {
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

async fn run(mut cmd: Command, root: &Path, script: &str) -> io::Result<String> {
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

pub async fn expand(
    root: &Path,
    source: &str,
    mut record_output: impl FnMut(std::ops::Range<usize>, std::ops::Range<usize>, usize, bool),
    command: impl Fn() -> io::Result<Command>,
) -> String {
    let mut events = sb_markdown::events(source).into_offset_iter();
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
        let result = async { run(command()?, root, &script).await }.await;
        let successful = result.is_ok();
        let fragment = match result {
            Ok(markdown) => markdown,
            Err(error) => maud::html! { pre class="sb-query-error" { code { (error) } } }
                .into_string()
                .replace('\n', "&#10;"),
        };
        expanded.push_str(&source[copied..range.start]);
        let start = expanded.len();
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
        let output = start..expanded.len();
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
        record_output(range, output, expanded.len(), successful);
    }
    expanded.push_str(&source[copied..]);
    expanded
}
