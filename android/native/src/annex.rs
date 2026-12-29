//! Android checkouts store Git symlinks as ordinary text. Only extract the key,
//! never resolve a pointer as a path or open anything inside .git.
use std::{collections::BTreeSet, fs, io, path::Path};
use walkdir::WalkDir;

fn valid_key(key: &str) -> bool {
    let Some((size, hash)) = key
        .strip_prefix("SHA256E-s")
        .and_then(|k| k.split_once("--"))
    else {
        return false;
    };
    let (digest, suffix) = hash.split_once('.').unwrap_or((hash, ""));
    key.len() <= 240
        && size.bytes().all(|c| c.is_ascii_digit())
        && size.parse::<i64>().is_ok()
        && digest.len() == 64
        && digest
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        && suffix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn pointer(bytes: &[u8]) -> Option<&str> {
    let value = std::str::from_utf8(bytes)
        .ok()?
        .trim_end_matches(['\r', '\n']);
    let rest = value
        .trim_start_matches("../")
        .strip_prefix(".git/annex/objects/")?;
    let mut parts = rest.split('/');
    for _ in 0..2 {
        let shard = parts.next()?;
        if shard.is_empty() || !shard.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
    }
    let key = parts.next()?;
    (parts.next()? == key && parts.next().is_none() && valid_key(key)).then_some(key)
}

pub fn identify(bytes: &[u8]) -> Vec<u8> {
    let name = std::str::from_utf8(bytes).unwrap_or_default();
    if valid_key(name) {
        bytes.to_vec()
    } else {
        pointer(bytes).unwrap_or_default().as_bytes().to_vec()
    }
}

pub fn scan(root: &Path) -> io::Result<Vec<u8>> {
    let mut names = BTreeSet::new();
    for entry in WalkDir::new(root)
        .follow_root_links(false)
        .into_iter()
        .filter_entry(|e| !e.file_name().eq_ignore_ascii_case(".git"))
    {
        let entry = entry?;
        if !entry.file_type().is_file() || entry.metadata()?.len() > 1024 {
            continue;
        }
        let data = fs::read(entry.path())?;
        if let Some(key) = pointer(&data) {
            names.insert(key.to_owned());
        }
    }
    Ok(names
        .into_iter()
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accept_exact_keys_and_matching_pointers() {
        let key = format!("SHA256E-s512--{}.png", "ab".repeat(32));
        let path = format!("../../.git/annex/objects/H4/4J/{key}/{key}\n");
        assert_eq!(pointer(path.as_bytes()), Some(key.as_str()));
        assert!(valid_key(&key));
        assert!(!valid_key(&key.replace("s512", "s-1")));
        assert!(!valid_key(&key.replace(".png", "/other")));
        assert!(!valid_key(&key.replace(".png", ".png?query")));
        assert!(pointer(path.replacen("s512", "s513", 1).as_bytes()).is_none());
        assert!(pointer(path.replace("H4/", "../").as_bytes()).is_none());
        assert!(pointer(key.as_bytes()).is_none());
    }

    #[test]
    fn scan_deduplicates_and_skips_git() {
        let root = std::env::temp_dir().join(format!("sb-annex-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        let key = format!("SHA256E-s0--{}", "f".repeat(64));
        let pointer = format!(".git/annex/objects/1a/0V/{key}/{key}");
        fs::write(root.join("one"), &pointer).unwrap();
        fs::write(root.join("two"), &pointer).unwrap();
        fs::write(root.join(".git/ignored"), pointer.replace("s0", "s1")).unwrap();
        assert_eq!(scan(&root).unwrap(), key.as_bytes());
        fs::remove_dir_all(root).unwrap();
    }
}
