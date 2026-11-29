mod files;
mod properties;
mod query;
mod search;
use axum::{
    Json, Router,
    body::Body,
    extract::{Path as RoutePath, Query, State},
    http::{HeaderValue, Method, Request, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use secondbrain::{
    Backlinks, content_file, content_path, document, is_note, render, request_path, url_path,
};
use std::{
    env,
    error::Error,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

const STYLE_DIR: &str = ".sb/css";
const EXTRA_STYLE_URL: &str = "/.sb/cli-css";
const HIGHLIGHT_URL: &str = concat!("/.sb/highlight/", env!("SB_HIGHLIGHT_VERSION"));
const USAGE: &str = "\
Usage: sb serve [--css <file>]... <repository> [path]
       sb read [--fields path,url,meta,...] <file-or-directory>";

macro_rules! highlight_dist {
    ($file:literal) => {
        include_str!(concat!(
            env!("OUT_DIR"),
            "/node_modules/@highlightjs/cdn-assets/",
            $file
        ))
    };
}

async fn highlight_asset(
    RoutePath(file): RoutePath<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let file = file.as_str();
    let (mime, content) = match file {
        "LICENSE" => ("text/plain", highlight_dist!("LICENSE")),
        "github.css" => (
            "text/css",
            concat!(
                "@layer sb-defaults {",
                highlight_dist!("styles/github.min.css"),
                "}"
            ),
        ),
        "reader.js" => ("text/javascript", include_str!("highlight.js")),
        "catalog.js" => (
            "text/javascript",
            include_str!(concat!(env!("OUT_DIR"), "/catalog.js")),
        ),
        "core.min.js" => ("text/javascript", highlight_dist!("es/core.min.js")),
        _ => (
            "text/javascript",
            include!(concat!(env!("OUT_DIR"), "/modules.rs")).ok_or(StatusCode::NOT_FOUND)?,
        ),
    };
    let cache = if file == "reader.js" {
        "no-cache"
    } else {
        "max-age=31536000, immutable"
    };
    Ok((
        [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)],
        content,
    ))
}

struct Reader {
    root: PathBuf,
    extra_styles: Vec<PathBuf>,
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
    let mut entries: Vec<_> = directory.read_dir()?.collect::<io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    let mut hrefs = Vec::new();
    for entry in entries {
        let path = relative_dir.join(entry.file_name());
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
            && content_file(root, &path).is_ok()
            && let Ok(href) = url_path(&path)
        {
            hrefs.push(href);
        }
    }
    Ok(hrefs)
}

fn page(
    reader: &Reader,
    files: Option<maud::Markup>,
    body: maud::Markup,
    outline: bool,
) -> io::Result<Response> {
    let styles = stylesheets(&reader.root)?;
    let has_files = files.is_some();
    let has_code = outline && body.0.contains("<pre");
    let document = maud::html! {
        (maud::DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                style { (maud::PreEscaped(include_str!("defaults.css"))) }
                @if has_code {
                    link rel="stylesheet" href=(format!("{HIGHLIGHT_URL}/github.css"));
                    script type="module" src=(format!("{HIGHLIGHT_URL}/reader.js")) {}
                }
                @for href in styles { link rel="stylesheet" href=(href); }
                @for index in 0..reader.extra_styles.len() {
                    link rel="stylesheet" href=(format!("{EXTRA_STYLE_URL}/{index}"));
                }
            }
            body class="sb-reader" {
                @if has_files || outline {
                    header id="sb-toolbar" hidden {
                        @if has_files {
                            button id="sb-files-toggle" type="button" aria-controls="sb-files" aria-expanded="true" { "Files" }
                        }
                        button id="sb-search-open" type="button" aria-haspopup="dialog" title="Search files and content (Ctrl / ⌘ K)" { "Search" }
                        @if outline {
                            button id="sb-outline-toggle" type="button" aria-controls="sb-outline" aria-expanded="false" hidden { "Outline" }
                        }
                    }
                }
                @if let Some(files) = files {
                    aside id="sb-files" {
                        nav aria-label="Files" { (files) }
                    }
                }
                @if outline {
                    aside id="sb-outline" hidden {
                        nav aria-label="Outline" { ul {} }
                    }
                }
                (body)
                @if has_files || outline {
                    script { (maud::PreEscaped(include_str!("reader.js"))) }
                }
            }
        }
    };
    Ok(Html(document.into_string()).into_response())
}

async fn extra_stylesheet(
    State(reader): State<Arc<Reader>>,
    RoutePath(index): RoutePath<usize>,
) -> Result<impl IntoResponse, StatusCode> {
    let path = reader
        .extra_styles
        .get(index)
        .ok_or(StatusCode::NOT_FOUND)?;
    let css = tokio::fs::read(path)
        .await
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        })?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/css"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        css,
    ))
}

fn backlink_section(root: &Path, relative: &Path) -> io::Result<Option<maud::Markup>> {
    let note = url_path(relative)?;
    let index = Backlinks::scan(root)?;
    let mut sources = index.sources(&note).filter(|&s| s != note).peekable();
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

#[derive(serde::Deserialize)]
struct PreviewNote {
    path: String,
}

async fn preview_note(
    State(reader): State<Arc<Reader>>,
    Query(note): Query<PreviewNote>,
) -> Result<impl IntoResponse, StatusCode> {
    let relative = request_path(&note.path).map_err(|_| StatusCode::BAD_REQUEST)?;
    if !is_note(&relative) {
        return Err(StatusCode::NOT_FOUND);
    }
    let file = content_file(&reader.root, &relative).map_err(|_| StatusCode::NOT_FOUND)?;
    let source = tokio::fs::read_to_string(file)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let body = tokio::task::spawn_blocking(move || query::preview(&source))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)))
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
        let Query(options) = Query::<files::Options>::try_from_uri(request.uri())
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        return tokio::task::spawn_blocking(move || files::listing(&reader, &relative, options))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    }
    if !file.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    if is_note(&relative) {
        if request.method() != Method::GET {
            return Ok(([(header::CACHE_CONTROL, "no-store")], Html("")).into_response());
        }
        let source = tokio::fs::read_to_string(file)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let expanded = if source.contains("sb-query") {
            Some(query::expand(root, &source).await)
        } else {
            None
        };
        return tokio::task::spawn_blocking(move || {
            let mut events = secondbrain::events(&source).into_offset_iter().peekable();
            let header = document::take_frontmatter(&source, &mut events);
            let html = match expanded {
                Some(text) => render(&text),
                None => secondbrain::render_events(events.map(|(event, _)| event)),
            };
            let body = maud::html! {
                main {
                    @if let Some((yaml, _)) = header { (properties::panel(&yaml)) }
                    (maud::PreEscaped(html))
                }
                @if let Ok(Some(backlinks)) = backlink_section(&reader.root, &relative) {
                    (backlinks)
                }
            };
            let files = files::tree(&reader, Path::new(""), &relative, None).ok();
            let mut response = page(&reader, files, body, true)?;
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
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
            serve(positional, extra_styles)
        }
        _ => Err(USAGE.into()),
    }
}

#[tokio::main]
async fn serve(args: Vec<OsString>, extra_styles: Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
    let root = Path::new(&args[0]).canonicalize()?;
    if !root.is_dir() {
        return Err("expected a repository directory".into());
    }
    let port = env::var("SECONDBRAIN_PORT")
        .ok()
        .map(|p| p.parse::<u16>())
        .transpose()?
        .unwrap_or(0);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let reader = Arc::new(Reader {
        root: root.clone(),
        extra_styles,
    });
    let app = Router::new()
        .route("/.sb/preview", get(preview_note))
        .route(
            "/.sb/preview.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("preview.js"),
                )
            }),
        )
        .route("/.sb/search", get(search::results))
        .route(
            "/.sb/search.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("search.js"),
                )
            }),
        )
        .route(
            "/.sb/search.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("search.css"),
                )
            }),
        )
        .route(&format!("{HIGHLIGHT_URL}/{{file}}"), get(highlight_asset))
        .route(
            &format!("{EXTRA_STYLE_URL}/{{index}}"),
            get(extra_stylesheet),
        )
        .fallback(get(read_file))
        .with_state(reader);
    if let Some(relative) = args.get(1).map(Path::new) {
        content_path(&root, relative)?;
        let url = format!("http://{addr}{}", url_path(relative)?);
        println!("{url}");
        if let Err(e) = open::that_detached(&url) {
            eprintln!("Could not open the browser: {e}");
        }
    } else {
        println!("http://{addr}/");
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
        fs::write(root.join("target.md"), "# Target\n\n[Section](#section)").unwrap();
        fs::write(root.join("other.md"), "# Other").unwrap();
        fs::write(root.join("example.md"), "```md\n[example](/target.md)\n```").unwrap();
        let app = Router::new()
            .fallback(get(read_file))
            .with_state(Arc::new(Reader {
                root: root.canonicalize().unwrap(),
                extra_styles: Vec::new(),
            }));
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
        std::fs::create_dir_all(root.join("Article/resources/deep")).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join("Article/a & #1.md"), "# Hello").unwrap();
        let nested = root.join("Article/resources/deep/nested.md");
        std::fs::write(&nested, "# Nested").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("Article/loop")).unwrap();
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
        let app = Router::new()
            .fallback(get(read_file))
            .with_state(Arc::new(Reader {
                root: root.canonicalize().unwrap(),
                extra_styles: vec![PathBuf::from("first.css"), PathBuf::from("last.css")],
            }));
        for route in [
            "/",
            "/Article",
            "/Article/",
            "/Article/a%20%26%20%231.md",
            "/Article/resources/deep/nested.md",
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(route).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let listing = std::str::from_utf8(&bytes).unwrap();
            let head = listing.split_once("</head>").unwrap().0;
            let offsets = [
                "<style>",
                "href=\"/.sb/css/10%20first%23.css\"",
                "href=\"/.sb/css/20-last.css\"",
                "href=\"/.sb/cli-css/0\"",
                "href=\"/.sb/cli-css/1\"",
            ]
            .map(|needle| head.find(needle).unwrap());
            assert!(offsets.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(!head.contains("skip.css") && !head.contains("notes.txt"));
            if route.ends_with("/nested.md") {
                let toolbar = listing.find("<header id=\"sb-toolbar\"").unwrap();
                let files = listing.find("<aside id=\"sb-files\"").unwrap();
                let outline = listing.find("<aside id=\"sb-outline\" hidden>").unwrap();
                let body = listing.find("<main><h1>Nested</h1>").unwrap();
                assert!(toolbar < files && files < outline && outline < body);
                let tree = &listing[files..outline];
                let folder = tree.find("<summary>resources/</summary>").unwrap();
                let file = tree.find(">a &amp; #1.md</a>").unwrap();
                assert!(folder < file);
                #[cfg(unix)]
                assert!(tree.find(">loop/</a>").unwrap() < folder);
                assert!(listing.contains("aria-controls=\"sb-files\" aria-expanded=\"true\""));
                assert!(listing.contains("aria-controls=\"sb-outline\" aria-expanded=\"false\""));
                assert_eq!(listing.matches("<details open>").count(), 3);
                assert!(listing.contains("aria-current=\"page\">nested.md</a>"));
            } else if route.ends_with(".md") {
                assert!(listing.contains("<h1>Hello</h1>"));
            } else if route == "/" {
                assert!(listing.contains("href=\"/Article/\""));
                assert!(!listing.contains(".git"));
                assert!(!listing.contains("id=\"sb-outline\""));
            } else {
                assert!(listing.contains("a &amp; #1.md"));
                assert!(listing.contains("href=\"/Article/a%20&amp;%20%231.md\""));
                assert!(listing.contains("href=\"/Article/resources/\""));
            }
        }
        let moved = root.join("Article/moved.md");
        std::fs::rename(nested, &moved).unwrap();
        std::fs::copy(&moved, root.join("Article/resources/copied.md")).unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/Article/a%20%26%20%231.md")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let updated = std::str::from_utf8(&bytes).unwrap();
        assert!(updated.contains("href=\"/Article/moved.md\""));
        assert!(!updated.contains("copied.md"));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/Article/resources/?view=tree")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let children = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(
            std::str::from_utf8(&children)
                .unwrap()
                .contains("href=\"/Article/resources/copied.md\"")
        );
        assert!(!updated.contains("nested.md"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
