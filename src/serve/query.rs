mod shell;
use pulldown_cmark::{Event, TagEnd};
use std::{env, path::Path};
use tokio::process::Command;

/// Render the note body for a hover without launching any query processes.
pub fn preview(source: &str) -> String {
    let mut events = secondbrain::events(source);
    let body = std::iter::from_fn(|| {
        let event = events.next()?;
        if !shell::query(&event) {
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

pub async fn expand(root: &Path, source: &str) -> String {
    shell::expand(
        root,
        source,
        |_, _, _, _| {},
        || {
            let exe = env::current_exe()?;
            let mut dirs = vec![exe.parent().expect("executable directory").to_path_buf()];
            dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
            let mut cmd = Command::new("bash");
            cmd.env(
                "PATH",
                env::join_paths(dirs).map_err(std::io::Error::other)?,
            );
            Ok(cmd)
        },
    )
    .await
}
