use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use secondbrain::{Backlinks, content_path, is_note, note_url, render, request_path};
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
    let page = maud::html! {
        (maud::DOCTYPE)
        meta charset="utf-8";
        ul {
            @if let Some(parent) = parent { li { a href=(parent.path()) { "../" } } }
            @for (label, href) in entries { li { a href=(href) { (label) } } }
        }
    };
    Ok(Html(page.into_string()).into_response())
}

async fn read_file(
    State(root): State<Arc<PathBuf>>,
    request: Request<Body>,
) -> Result<Response, StatusCode> {
    let relative = request_path(request.uri().path()).map_err(|_| StatusCode::BAD_REQUEST)?;
    let file = content_path(&root, &relative).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
    if file.is_dir() {
        return tokio::task::spawn_blocking(move || directory_listing(&root, &relative, &file))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    }
    if !file.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    if is_note(&relative) {
        let source = tokio::fs::read_to_string(file)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let body = render(&source).html;
        return Ok(Html(format!(
            "<!doctype html><html><head><meta charset=utf-8></head><body>{body}</body></html>"
        ))
        .into_response());
    }
    // Use the public filename for the media type even for annex object paths.
    let mime = mime_guess::from_path(&relative).first_or_octet_stream();
    let response = ServeFile::new_with_mime(file, &mime)
        .oneshot(request)
        .await
        .unwrap();
    Ok(response.into_response())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "Usage: secondbrain serve <repository> [path]";
    if args.first().is_some_and(|a| a == "--help" || a == "-h") {
        println!("{usage}");
        return Ok(());
    }
    if !(2..=3).contains(&args.len()) || args[0] != "serve" {
        return Err(usage.into());
    }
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
    let _backlinks = Backlinks::scan(&root, &site)?;
    let app = Router::new().fallback_service(get(read_file).with_state(Arc::new(root.clone())));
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
        let app = Router::new()
            .fallback_service(get(read_file).with_state(Arc::new(root.canonicalize().unwrap())));
        for route in ["/", "/Article", "/Article/"] {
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
            if route == "/" {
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
