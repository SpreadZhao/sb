//! HTTP server, bounded blocking execution, and idle OS memory reclamation.
pub mod assets;
pub mod files;
pub mod page;
pub mod properties;
pub mod query;
pub mod search;

use axum::{Router, routing::get};
use secondbrain::{content_path, url_path};
use std::{
    env,
    error::Error,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
struct Reclaimer {
    active: AtomicUsize,
    generation: AtomicUsize,
}

struct ActiveGuard(Arc<Reclaimer>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let remaining = self.0.active.fetch_sub(1, Ordering::AcqRel) - 1;
        let epoch = self.0.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if remaining == 0 {
            schedule_reclaim(Arc::clone(&self.0), epoch);
        }
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn schedule_reclaim(reclaimer: Arc<Reclaimer>, epoch: usize) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if reclaimer.active.load(Ordering::Acquire) == 0
                && reclaimer.generation.load(Ordering::Acquire) == epoch
            {
                let _ = tokio::task::spawn_blocking(|| unsafe {
                    unsafe extern "C" {
                        fn malloc_trim(pad: usize) -> std::ffi::c_int;
                    }
                    malloc_trim(0);
                })
                .await;
            }
        });
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn schedule_reclaim(_reclaimer: Arc<Reclaimer>, _epoch: usize) {}

pub struct Reader {
    pub root: PathBuf,
    pub extra_styles: Vec<PathBuf>,
    reclaim: Arc<Reclaimer>,
    search: Arc<tokio::sync::Mutex<search::Cache>>,
}

impl Reader {
    pub fn new(root: PathBuf, extra_styles: Vec<PathBuf>) -> Self {
        Self {
            root,
            extra_styles,
            reclaim: Arc::new(Reclaimer::default()),
            search: Arc::default(),
        }
    }

    pub async fn run_blocking<F, R>(&self, f: F) -> Result<R, tokio::task::JoinError>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.reclaim.active.fetch_add(1, Ordering::AcqRel);
        let guard = ActiveGuard(Arc::clone(&self.reclaim));
        let result = tokio::task::spawn_blocking(f).await;
        drop(guard);
        result
    }
}

pub fn router(reader: Arc<Reader>) -> Router {
    assets::routes()
        .route("/.sb/preview", get(page::preview_note))
        .route("/.sb/search", get(search::results))
        .fallback(get(page::read_file))
        .with_state(reader)
}

pub async fn run(args: Vec<OsString>, extra_styles: Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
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
    let reader = Arc::new(Reader::new(root.clone(), extra_styles));
    let app = router(reader);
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
