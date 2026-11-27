mod query;
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderValue, Request, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use secondbrain::{Backlinks, content_path, document, is_note, note_url, render, request_path};
use std::{
    env,
    error::Error,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use url::Url;

const STYLE_DIR: &str = ".sb/css";
struct Reader {
    root: PathBuf,
    site: Url,
}

fn stylesheets(root: &Path) -> io::Result<Vec<String>> {
    let relative_dir = Path::new(STYLE_DIR);
    let directory = match content_path(root, relative_dir) {
        Ok(dir) if dir.is_dir() => dir,
        Ok(_) => return Ok(Vec::new()),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err),
    };
    let mut paths = Vec::new();
    for entry in directory.read_dir()? {
        let path = relative_dir.join(entry?.file_name());
        if path.to_str().is_some()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
            && content_path(root, &path).is_ok_and(|file| file.is_file())
        {
            paths.push(path);
        }
    }
    paths.sort();
    let base = Url::parse("http://localhost/").expect("valid base URL");
    paths
        .iter()
        .map(|path| Ok(note_url(&base, path)?.path().to_owned()))
        .collect()
}

fn page(root: &Path, body: maud::Markup) -> io::Result<Response> {
    let styles = stylesheets(root)?;
    let document = maud::html! {
        (maud::DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                @for href in styles { link rel="stylesheet" href=(href); }
            }
            body { (body) }
        }
    };
    Ok(Html(document.into_string()).into_response())
}

fn directory_listing(root: &Path, relative: &Path, directory: &Path) -> io::Result<Response> {
    // Keep the public URL when the requested directory is a symlink.
    let base = Url::parse("http://localhost/").expect("valid base URL");
    let mut entries = Vec::new();
    for entry in directory.read_dir()? {
        let name = entry?.file_name();
        let child = relative.join(&name);
        let Ok(resolved) = content_path(root, &child) else {
            continue;
        };
        let Some(label) = name.to_str() else { continue };
        let mut href = note_url(&base, &child)?.path().to_owned();
        let mut label = label.to_owned();
        if resolved.is_dir() {
            href.push('/');
            label.push('/');
        } else if !resolved.is_file() {
            continue;
        }
        entries.push((label, href));
    }
    entries.sort();
    let parent = relative.parent().map(|p| note_url(&base, p)).transpose()?;
    let listing = maud::html! {
        ul {
            @if let Some(parent) = parent { li { a href=(parent.path()) { "../" } } }
            @for (label, href) in entries { li { a href=(href) { (label) } } }
        }
    };
    page(root, listing)
}

fn backlink_section(reader: &Reader, relative: &Path) -> io::Result<Option<maud::Markup>> {
    let note = note_url(&reader.site, relative)?;
    let index = Backlinks::scan(&reader.root, &reader.site)?;
    let mut sources = index
        .sources(note.path())
        .filter(|source| *source != note.path())
        .peekable();
    if sources.peek().is_none() {
        return Ok(None);
    }
    Ok(Some(maud::html! {
        aside id="sb-backlinks" aria-labelledby="sb-backlinks-title" {
            hr;
            h2 id="sb-backlinks-title" { "Backlinks" }
            ul {
                @for source in sources {
                    @let path = request_path(source)?;
                    li { a href=(source) { (path.display()) } }
                }
            }
        }
    }))
}

async fn read_file(
    State(reader): State<Arc<Reader>>,
    request: Request<Body>,
) -> Result<Response, StatusCode> {
    let root = &reader.root;
    let relative = request_path(request.uri().path()).map_err(|_| StatusCode::BAD_REQUEST)?;
    let file = content_path(root, &relative).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    if file.is_dir() {
        return tokio::task::spawn_blocking(move || {
            directory_listing(&reader.root, &relative, &file)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    }
    if !file.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    if is_note(&relative) {
        let is_get = request.method() == axum::http::Method::GET;
        let mut source = tokio::fs::read_to_string(file)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if is_get && source.contains("sb-query") {
            source = query::expand(root, &source).await;
        }
        return tokio::task::spawn_blocking(move || {
            let note = render(&source);
            let body = maud::html! {
                main { (maud::PreEscaped(note.html)) }
                @if is_get {
                    @if let Ok(Some(backlinks)) = backlink_section(&reader, &relative) {
                        (backlinks)
                    }
                }
            };
            let mut response = page(&reader.root, body)?;
            if is_get {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            }
            Ok::<_, io::Error>(response)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    }
    // Use the public filename for the media type even for annex object paths.
    let mime = mime_guess::from_path(&relative).first_or_octet_stream();
    let mut response = ServeFile::new_with_mime(file, &mime)
        .oneshot(request)
        .await
        .unwrap();
    if relative.parent() == Some(Path::new(STYLE_DIR)) && mime == "text/css" {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    Ok(response.into_response())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "Usage: sb serve <repository> [path]\n       sb read [--fields path,url,meta,...] <file-or-directory>";
    if args.first().is_some_and(|a| a == "--help" || a == "-h") {
        println!("{usage}");
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "read") {
        let fields;
        let path = match args.as_slice() {
            [_, path] => {
                fields = document::FIELDS.to_vec();
                path
            }
            [_, flag, list, path] if flag == "--fields" => {
                fields = list
                    .to_str()
                    .ok_or("expected UTF-8 field names")?
                    .split(',')
                    .collect();
                if fields.iter().any(|f| !document::FIELDS.contains(f)) {
                    return Err("unknown sb read field".into());
                }
                path
            }
            _ => return Err(usage.into()),
        };
        let result = document::read(
            &env::current_dir()?.canonicalize()?,
            Path::new(path),
            &fields,
            io::BufWriter::new(io::stdout().lock()),
        );
        return match result {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            other => Ok(other?),
        };
    }
    if !(2..=3).contains(&args.len()) || args[0] != "serve" {
        return Err(usage.into());
    }
    serve(args)
}

#[tokio::main]
async fn serve(args: Vec<std::ffi::OsString>) -> Result<(), Box<dyn Error>> {
    let root = Path::new(&args[1]).canonicalize()?;
    if !root.is_dir() {
        return Err("expected a repository directory".into());
    }
    let port = env::var("SECONDBRAIN_PORT")
        .ok()
        .map(|p| p.parse::<u16>())
        .transpose()?
        .unwrap_or(0);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let site = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
    let app = Router::new().fallback_service(get(read_file).with_state(Arc::new(Reader {
        root: root.clone(),
        site: site.clone(),
    })));
    if let Some(relative) = args.get(2).map(Path::new) {
        content_path(&root, relative)?;
        let url = note_url(&site, relative)?;
        println!("{url}");
        if let Err(e) = open::that_detached(url.as_str()) {
            eprintln!("Could not open the browser: {e}");
        }
    } else {
        println!("{site}");
    }
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn note_page_shows_backlinks_in_a_separate_region_only_when_present() {
        use std::{
            fs,
            time::{SystemTime, UNIX_EPOCH},
        };
        let root = env::temp_dir().join(format!(
            "secondbrain-backlinks-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::write(root.join("target.md"), "# Target\n\n[目录](#section)").unwrap();
        fs::write(root.join("other.md"), "# Other").unwrap();
        fs::write(root.join("example.md"), "```md\n[example](/target.md)\n```").unwrap();
        let app = Router::new().fallback_service(get(read_file).with_state(Arc::new(Reader {
            root: root.canonicalize().unwrap(),
            site: Url::parse("http://localhost/").unwrap(),
        })));
        let fetch = |route: &'static str| {
            let app = app.clone();
            async move {
                let response = app
                    .oneshot(Request::builder().uri(route).body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                String::from_utf8(bytes.to_vec()).unwrap()
            }
        };

        let from = root.join("notes/a & b.md");
        fs::write(&from, "[one](../target.md#section) [two](/target.md)").unwrap();
        let note = fetch("/target.md").await;
        let (body, backlinks) = note
            .split_once("</main><aside id=\"sb-backlinks\"")
            .unwrap();
        assert!(body.contains("<main><h1>Target</h1>"));
        assert!(backlinks.contains("<hr><h2 id=\"sb-backlinks-title\">Backlinks</h2>"));
        assert_eq!(
            backlinks
                .matches("href=\"/notes/a%20&amp;%20b.md\"")
                .count(),
            1
        );
        assert!(backlinks.contains(">notes/a &amp; b.md</a>"));
        assert!(!backlinks.contains("example.md") && !backlinks.contains("href=\"/target.md\""));

        fs::write(&from, "[moved](../other.md)").unwrap();
        let note = fetch("/target.md").await;
        assert!(!note.contains("id=\"sb-backlinks\"") && !note.contains("<hr>"));
        assert!(fetch("/other.md").await.contains(">notes/a &amp; b.md</a>"));

        fs::remove_file(from).unwrap();
        assert!(!fetch("/other.md").await.contains("id=\"sb-backlinks\""));
        fs::write(root.join("invalid.md"), [0xff]).unwrap();
        let note = fetch("/target.md").await;
        assert!(note.contains("<h1>Target</h1>"));
        assert!(!note.contains("id=\"sb-backlinks\""));
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn directory_requests_link_to_children_by_their_public_urls() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let root = env::temp_dir().join(format!(
            "secondbrain-listing-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Article/resources")).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join("Article/a & #1.md"), "# Hello").unwrap();
        assert!(stylesheets(&root).unwrap().is_empty());
        let styles = root.join(STYLE_DIR);
        std::fs::create_dir_all(styles.join("nested")).unwrap();
        for file in [
            "20-last.css",
            "10 first#.css",
            "notes.txt",
            "nested/skip.css",
        ] {
            std::fs::write(styles.join(file), "").unwrap();
        }
        let app = Router::new().fallback_service(get(read_file).with_state(Arc::new(Reader {
            root: root.canonicalize().unwrap(),
            site: Url::parse("http://localhost/").unwrap(),
        })));
        for route in ["/", "/Article", "/Article/", "/Article/a%20%26%20%231.md"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(route).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            let listing = std::str::from_utf8(&bytes).unwrap();
            let first = listing.find("href=\"/.sb/css/10%20first%23.css\"").unwrap();
            let last = listing.find("href=\"/.sb/css/20-last.css\"").unwrap();
            assert!(first < last);
            assert!(!listing.contains("skip.css") && !listing.contains("notes.txt"));
            if route.ends_with(".md") {
                assert!(listing.contains("<h1>Hello</h1>"));
            } else if route == "/" {
                assert!(listing.contains("href=\"/Article/\""));
                assert!(!listing.contains(".git"));
            } else {
                assert!(listing.contains("a &amp; #1.md"));
                assert!(listing.contains("href=\"/Article/a%20&amp;%20%231.md\""));
                assert!(listing.contains("href=\"/Article/resources/\""));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
