//! CLI entry point: `sb read` (JSONL stream) and `sb serve` (local HTTP note reader).
mod serve;

use secondbrain::document;
use std::{
    env,
    error::Error,
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

const USAGE: &str = "\
Usage: sb serve [--css <file>]... <repository> [path]
       sb read [--fields path,url,meta,...] <file-or-directory>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if err.to_string() == USAGE {
                eprintln!("{USAGE}");
            } else {
                eprintln!("sb: {err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--help" || a == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }
    match args.first().and_then(|s| s.to_str()) {
        Some("read") => {
            let (fields, path) = match args.as_slice() {
                [_, path] => (document::FIELDS.to_vec(), path),
                [_, flag, list, path] if flag == "--fields" => {
                    let fields: Vec<_> = list
                        .to_str()
                        .ok_or("expected UTF-8 field names")?
                        .split(',')
                        .collect();
                    if fields.iter().any(|f| !document::FIELDS.contains(f)) {
                        return Err("unknown sb read field".into());
                    }
                    (fields, path)
                }
                _ => return Err(USAGE.into()),
            };
            let result = document::read(
                &env::current_dir()?.canonicalize()?,
                Path::new(path),
                &fields,
                io::BufWriter::new(io::stdout().lock()),
            );
            match result {
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
                other => Ok(other?),
            }
        }
        Some("serve") => {
            let mut positional = Vec::new();
            let mut extra_styles = Vec::new();
            let mut args = args.into_iter().skip(1);
            while let Some(arg) = args.next() {
                if arg == "--css" {
                    let path = PathBuf::from(args.next().ok_or("--css requires a file")?);
                    let resolved = path
                        .canonicalize()
                        .map_err(|e| format!("--css {}: {e}", path.display()))?;
                    if !resolved.is_file() {
                        return Err(format!("--css {}: expected a file", path.display()).into());
                    }
                    extra_styles.push(resolved);
                } else if arg == "--" {
                    positional.extend(args);
                    break;
                } else {
                    positional.push(arg);
                }
            }
            if !(1..=2).contains(&positional.len()) {
                return Err(USAGE.into());
            }
            // A local single-user reader only needs one async reactor thread and a small
            // reusable blocking pool so glibc arenas stay bounded and idle threads exit.
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .max_blocking_threads(2)
                .thread_keep_alive(Duration::from_secs(15))
                .build()?;
            runtime.block_on(serve::run(positional, extra_styles))
        }
        _ => Err(USAGE.into()),
    }
}
