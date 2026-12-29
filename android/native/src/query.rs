//! Run the same shell pipeline as the desktop reader, using only the Android
//! app's own command search path. Do not change the JVM's working directory.
#[path = "../../../src/serve/query/shell.rs"]
mod shell;

use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JObject},
    sys::jbyteArray,
};
use std::{io, panic::AssertUnwindSafe, path::Path, ptr, time::Duration};
use tokio::process::Command;

#[derive(Debug)]
struct Expansion {
    markdown: String,
    replacements: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    outputs: Vec<std::ops::Range<usize>>,
}

impl Expansion {
    /// Map an original source position through all preceding replacements.
    /// A match inside a query goes to the start of its rendered result.
    fn position(&self, original: usize) -> usize {
        for (source, output) in self.replacements.iter().rev() {
            if original >= source.end {
                return output.end + (original - source.end);
            }
            if original >= source.start {
                return output.start;
            }
        }
        original
    }
}

fn expand(
    source: &str,
    root: &Path,
    bin: &Path,
    interrupted: impl FnMut() -> bool,
) -> io::Result<Expansion> {
    let path = std::env::join_paths([bin, Path::new("/system/bin")]).map_err(io::Error::other)?;
    let render = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos()
        .to_string();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut interrupted = interrupted;
    let mut outputs = Vec::new();
    let mut replacements = Vec::new();
    let markdown = runtime.block_on(async {
        let run = shell::expand(
            root,
            source,
            |source, output, end, successful| {
                replacements.push((source, output.start..end));
                if successful && !output.is_empty() {
                    outputs.push(output);
                }
            },
            || {
                let mut cmd = Command::new(bin.join("bash"));
                cmd.env("PATH", &path)
                    .env("SB_RENDER", &render)
                    .env("SB_RECORDS", bin.join("records"))
                    .env("TMPDIR", bin.parent().unwrap_or(bin))
                    .env("HOME", bin.parent().unwrap_or(bin))
                    .env("LC_ALL", "C.UTF-8");
                Ok(cmd)
            },
        );
        tokio::pin!(run);
        loop {
            if interrupted() {
                // Dropping the future also drops the process group guard.
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Query cancelled",
                ));
            }
            if let Ok(text) = tokio::time::timeout(Duration::from_millis(100), &mut run).await {
                return Ok(text);
            }
        }
    })?;
    Ok(Expansion {
        markdown,
        outputs,
        replacements,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_expand(
    mut env: JNIEnv,
    _: JClass,
    markdown: JByteArray,
    root: JByteArray,
    bin: JByteArray,
    thread: JObject,
    render: jni::sys::jboolean,
    line: jni::sys::jint,
) -> jbyteArray {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| -> io::Result<Vec<u8>> {
        let decode = |input| {
            let bytes = env.convert_byte_array(input).map_err(io::Error::other)?;
            String::from_utf8(bytes).map_err(io::Error::other)
        };
        let source = decode(markdown)?;
        let root = decode(root)?;
        let bin = decode(bin)?;
        let expanded = expand(&source, Path::new(&root), Path::new(&bin), || {
            env.call_method(&thread, "isInterrupted", "()Z", &[])
                .and_then(|v| v.z())
                .unwrap_or(true)
        })?;
        Ok(if render != 0 {
            let target = super::line_offset(&source, line).map(|pos| expanded.position(pos));
            super::parse_target(&expanded.markdown, &expanded.outputs, target)
        } else {
            expanded.markdown.into_bytes()
        })
    }));
    match result.unwrap_or_else(|_| Err(io::Error::other("Query failed"))) {
        Ok(text) => env
            .byte_array_from_slice(&text)
            .map_or(ptr::null_mut(), |a| a.into_raw()),
        Err(err) => {
            let _ = env.throw_new("java/io/IOException", err.to_string());
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_shell_pipeline_once() {
        let bash = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .find(|dir| dir.join("bash").is_file())
            .unwrap();
        let source = "> ~~~sb-query\n> printf '%s\\n' '## Output' '~~~sb-query' 'exit 7' '~~~'\n> ~~~\n\n~~~sb-query\nfalse | true\n~~~";
        let output = expand(source, Path::new("."), &bash, || false).unwrap();
        assert_eq!(output.outputs.len(), 1);
        assert!(
            output
                .markdown
                .contains("> ## Output\n> ~~~sb-query\n> exit 7\n> ~~~")
        );
        assert_eq!(output.markdown.matches("sb-query-error").count(), 1);
    }

    #[test]
    fn cancelled_before_running() {
        let path = Path::new(".");
        assert_eq!(
            expand("~~~sb-query\nexit 1\n~~~", path, path, || true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
