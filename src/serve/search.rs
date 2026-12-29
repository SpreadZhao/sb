//! Each reader owns a bounded, short-lived index of its local notebook.
use super::Reader;
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use sb_search::{Index, Results, Search};
use serde::Deserialize;
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    sync::oneshot,
    time::{Instant, sleep_until},
};

const IDLE: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
pub struct Request {
    q: String,
}

#[derive(Default)]
pub(super) struct Cache {
    index: Index,
    deadline: Option<Instant>,
}

// Only one timer runs per populated cache. Other reader activity, such as
// opening a note, doesn't keep the search index alive.
async fn expire(reader: Weak<Reader>, mut deadline: Instant) {
    loop {
        sleep_until(deadline).await;
        let Some(reader) = reader.upgrade() else {
            return;
        };
        let mut cache = reader.search.lock().await;
        if let Some(next) = cache.deadline
            && next > Instant::now()
        {
            deadline = next;
            continue;
        }
        let old = std::mem::take(&mut *cache);
        drop(cache);
        let _ = reader.run_blocking(move || drop(old)).await;
        return;
    }
}

pub async fn results(
    State(reader): State<Arc<Reader>>,
    Query(req): Query<Request>,
) -> Result<Json<Results>, StatusCode> {
    let Some(search) = Search::new(&req.q).map_err(|_| StatusCode::BAD_REQUEST)? else {
        return Ok(Json(Results::default()));
    };

    // Wait for this notebook asynchronously. If the HTTP request goes away,
    // dropping the receiver also stops work already running on a blocking thread.
    let mut cache = Arc::clone(&reader.search).lock_owned().await;
    let deadline = Instant::now() + IDLE;
    if cache.deadline.replace(deadline).is_none() {
        tokio::spawn(expire(Arc::downgrade(&reader), deadline));
    }
    let root = reader.root.clone();
    let (cancel, _request) = oneshot::channel::<()>();
    reader
        .run_blocking(move || {
            cache.index.refresh(&root, || cancel.is_closed())?;
            cache.index.find(search, || cancel.is_closed()).map(Json)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
