//! Embedded frontend assets, Highlight.js grammar serving, and stylesheet discovery.
use super::Reader;
use axum::{
    Router,
    extract::{Path as RoutePath, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use secondbrain::{content_file, content_path, url_path};
use std::{io, path::Path, sync::Arc};

pub const STYLE_DIR: &str = ".sb/css";
pub const EXTRA_STYLE_URL: &str = "/.sb/cli-css";
pub const HIGHLIGHT_URL: &str = concat!("/.sb/highlight/", env!("SB_HIGHLIGHT_VERSION"));

pub const DEFAULTS_CSS: &str = include_str!("../assets/defaults.css");
pub const READER_JS: &str = include_str!("../assets/reader.js");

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
        "reader.js" => ("text/javascript", include_str!("../assets/highlight.js")),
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

pub fn stylesheets(root: &Path) -> io::Result<Vec<String>> {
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

pub fn routes() -> Router<Arc<Reader>> {
    Router::new()
        .route(
            "/.sb/preview.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../assets/preview.js"),
                )
            }),
        )
        .route(
            "/.sb/lightbox.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../assets/lightbox.js"),
                )
            }),
        )
        .route(
            "/.sb/search.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../assets/search.js"),
                )
            }),
        )
        .route(
            "/.sb/search.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("../assets/search.css"),
                )
            }),
        )
        .route(&format!("{HIGHLIGHT_URL}/{{file}}"), get(highlight_asset))
        .route(
            &format!("{EXTRA_STYLE_URL}/{{index}}"),
            get(extra_stylesheet),
        )
}
