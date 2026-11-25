use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use secondbrain::{Backlinks, content_file, is_note, note_url, render, request_path};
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

async fn read_file(
    State(root): State<Arc<PathBuf>>,
    request: Request<Body>,
) -> Result<Response, StatusCode> {
    let relative = request_path(request.uri().path()).map_err(|_| StatusCode::BAD_REQUEST)?;
    let file = content_file(&root, &relative).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    })?;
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
    let usage = "Usage: secondbrain serve <repository> [note.md]";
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
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let site = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
    let _backlinks = Backlinks::scan(&root, &site)?;
    let app = Router::new().fallback_service(get(read_file).with_state(Arc::new(root.clone())));
    if let Some(relative) = args.get(2).map(Path::new) {
        content_file(&root, relative)?;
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
