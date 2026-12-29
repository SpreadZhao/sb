//! The local filesystem uses sb-search. Document providers supply their own
//! file lists and lazy reads to the same matcher.
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JObject, JValue},
    sys::{jboolean, jbyteArray},
};
use sb_search::{Index, Results, Search};
use sb_vault::{is_note, url_path};
use std::{
    io,
    panic::AssertUnwindSafe,
    path::Path,
    ptr,
    sync::{LazyLock, Mutex},
};

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(Mutex::default);

fn cancelled(env: &mut JNIEnv, thread: &JObject) -> bool {
    env.call_method(thread, "isInterrupted", "()Z", &[])
        .and_then(|v| v.z())
        .unwrap_or(true)
}

// SAF document IDs are opaque. Read only visible Markdown through the
// provider, releasing the local JNI array reference after each document.
fn provider_search(
    env: &mut JNIEnv,
    provider: &JObject,
    thread: &JObject,
    paths: &[u8],
    mut search: Search,
) -> io::Result<Results> {
    let paths: Vec<String> = serde_json::from_slice(paths)?;
    for (i, path) in paths.iter().enumerate() {
        if cancelled(env, thread) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Search cancelled",
            ));
        }
        let relative = Path::new(path);
        let mut text = None;
        search.visit(
            path,
            || {
                if !is_note(relative) {
                    return None;
                }
                let result = env
                    .call_method(provider, "readNote", "(I)[B", &[JValue::Int(i as i32)])
                    .ok()?
                    .l()
                    .ok()?;
                let data = env.auto_local(JByteArray::from(result));
                if data.is_null() {
                    return None;
                }
                text = String::from_utf8(env.convert_byte_array(&data).ok()?).ok();
                text.as_deref()
            },
            || url_path(relative).ok(),
        );
    }
    Ok(search.finish())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_clearSearch(_: JNIEnv, _: JClass) {
    *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Index::default();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_me_spreadzhao_sb_Native_search(
    mut env: JNIEnv,
    _: JClass,
    location: JByteArray,
    query: JByteArray,
    refresh: jboolean,
    provider: JObject,
    thread: JObject,
) -> jbyteArray {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| -> io::Result<Vec<u8>> {
        let location = env.convert_byte_array(location).map_err(io::Error::other)?;
        let query = env.convert_byte_array(query).map_err(io::Error::other)?;
        let term = std::str::from_utf8(&query).map_err(io::Error::other)?;
        let search = Search::new(term).map_err(io::Error::other)?;
        let result = if provider.is_null() {
            let root = Path::new(std::str::from_utf8(&location).map_err(io::Error::other)?);
            let mut index = INDEX.lock().unwrap_or_else(|e| e.into_inner());
            if refresh != 0 || index.root() != root {
                index.refresh(root, || cancelled(&mut env, &thread))?;
            }
            match search {
                Some(search) => index.find(search, || cancelled(&mut env, &thread))?,
                None => Results::default(),
            }
        } else if let Some(search) = search {
            provider_search(&mut env, &provider, &thread, &location, search)?
        } else {
            Results::default()
        };
        Ok(serde_json::to_vec(&result)?)
    }));
    match result.unwrap_or_else(|_| Err(io::Error::other("Search failed"))) {
        Ok(bytes) => env
            .byte_array_from_slice(&bytes)
            .map_or(ptr::null_mut(), |a| a.into_raw()),
        Err(err) => {
            let _ = env.throw_new("java/io/IOException", err.to_string());
            ptr::null_mut()
        }
    }
}
