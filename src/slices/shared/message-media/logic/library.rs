//! The project's files: the list of what was sent, and taking one of them into another conversation. A taken file
//! is a draft record that points at the original's bytes; nothing is copied. Only a sent file can be taken, and a
//! sent file is never removed, so the bytes stay as long as anything points at them.
use app_core::access::Access;
use app_platform::storage::{SliceStore, StoreError};
use axum::{
    Extension, Json,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::media::Thread;
use super::{
    Attachment, MediaRef, MediaState, Source, admit, blob_of, broken, fail, id_of, not_found,
    owner, paths, paused, storage_failed, store,
};

/// A request to take a file is a thread and an id, nothing more.
const MAX_ASK_BYTES: usize = 1024;

/// The most files one list carries: the newest.
const LIST_MAX: usize = 200;

/// `GET /files`: the sent originals of the project, newest first.
pub(super) async fn list(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
) -> Response {
    if let Err(r) = owner(access) {
        return r;
    }
    let slice = state.store.clone();
    let found = tokio::task::spawn_blocking(move || sent_originals(&slice)).await;
    let Ok(found) = found else {
        return broken("Не удалось прочитать файлы проекта");
    };
    let files: Vec<_> = found
        .iter()
        .map(|(thread, a)| {
            json!({
                "thread": thread.key(), "id": a.id, "name": a.name, "type": a.mime,
                "size": a.size, "atMs": a.created_at_ms,
            })
        })
        .collect();
    Json(json!({ "files": files })).into_response()
}

fn sent_originals(slice: &SliceStore) -> Vec<(Thread, Attachment)> {
    let mut found: Vec<_> = store::records(slice)
        .into_iter()
        .filter(|(_, a)| a.source.is_none() && a.is_sent())
        .collect();
    found.sort_by(|(_, a), (_, b)| (b.created_at_ms, &b.id).cmp(&(a.created_at_ms, &a.id)));
    found.truncate(LIST_MAX);
    found
}

/// `POST /{thread}/media/take` with `{thread, id}` of a sent file: a new draft of this conversation. The rights are
/// those of an upload.
pub(super) async fn take(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let thread = match admit(&state, access, &raw, &headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let (from, id) = match asked(body).await {
        Ok(asked) => asked,
        Err(r) => return r,
    };
    if (state.paused)() {
        return paused();
    }
    let slice = state.store.clone();
    let now = (state.now)();
    let done = tokio::task::spawn_blocking(move || link(&slice, &thread, &from, &id, now)).await;
    match done {
        Ok(Ok(Some(a))) => (
            StatusCode::CREATED,
            Json(MediaRef {
                id: &a.id,
                name: &a.name,
                mime: &a.mime,
                size: a.size,
            }),
        )
            .into_response(),
        Ok(Ok(None)) => not_found(),
        Ok(Err(e)) => storage_failed(&e),
        Err(_) => broken("Не удалось сохранить вложение"),
    }
}

/// The source the body names, checked by its form.
async fn asked(body: Body) -> Result<(Thread, String), Response> {
    let refused = || {
        fail(
            StatusCode::BAD_REQUEST,
            "invalid_thread",
            "Разговор указан неверно",
        )
    };
    let bytes = axum::body::to_bytes(body, MAX_ASK_BYTES)
        .await
        .map_err(|_| refused())?;
    let source: Source = serde_json::from_slice(&bytes).map_err(|_| refused())?;
    let from = Thread::parse(&source.thread).ok_or_else(refused)?;
    let id = id_of(&source.id)?.to_owned();
    Ok((from, id))
}

/// Writes the draft that points at the original; `None` when there is no such sent file.
fn link(
    slice: &SliceStore,
    thread: &Thread,
    from: &Thread,
    id: &str,
    now: u64,
) -> Result<Option<Attachment>, StoreError> {
    let _one = store::RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(Some(found)) = store::record(slice, from, id) else {
        return Ok(None);
    };
    if !found.is_sent() {
        return Ok(None);
    }
    let there = blob_of(&found, from).is_some_and(|b| matches!(slice.open_blob(&b), Ok(Some(_))));
    if !there {
        return Ok(None);
    }
    let original = found.source.clone().unwrap_or_else(|| Source {
        thread: from.key(),
        id: found.id.clone(),
    });
    let draft = Attachment::draft(
        thread,
        found.name,
        found.mime,
        found.size,
        now,
        Some(original),
    );
    slice.write_json(&paths(thread, &draft.id).1, &draft)?;
    Ok(Some(draft))
}
