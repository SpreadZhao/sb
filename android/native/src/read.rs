//! Small Android command-line frontend. Build the desktop record reader directly
//! so that fields, traversal, link resolution and JSONL stay compatible.
#[path = "../../../src/document.rs"]
mod document;
mod index;

use sb_markdown::events;
use sb_vault::{content_file, content_path, is_note, note_url, read_file_reused};
use std::{env, io, path::Path, process::ExitCode};

fn read() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (fields, path) = match args.as_slice() {
        [cmd, path] if cmd == "read" => (document::FIELDS.to_vec(), path),
        [cmd, flag, list, path] if cmd == "read" && flag == "--fields" => {
            let fields = list.split(',').collect::<Vec<_>>();
            if fields.iter().any(|f| !document::FIELDS.contains(f)) {
                return Err(io::Error::other("unknown sb read field"));
            }
            (fields, path)
        }
        _ => {
            return Err(io::Error::other(
                "usage: sb read [--fields path,url,meta,...] <file-or-directory>",
            ));
        }
    };
    let root = env::current_dir()?.canonicalize()?;
    let out = io::BufWriter::new(io::stdout().lock());
    if root.starts_with("/storage/emulated")
        && let Some(dir) = env::var_os("SB_RECORDS")
    {
        return index::read(&root, Path::new(path), &fields, Path::new(&dir), out);
    }
    document::read(&root, Path::new(path), &fields, out)
}

fn main() -> ExitCode {
    match read() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sb: {e}");
            ExitCode::FAILURE
        }
    }
}
