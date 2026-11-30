//! `/v1/loot`: receives the loot an installation observed and serves the shared sums.

use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderName, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{Api, access, internal};
use crate::collector::unix_now;
use crate::loot::check::{self, Reject, Upload};

/// POST (replaces the contribution of `install`): 200 `{npcs, items, dropped}`, 400 bad JSON or id,
/// 413 too big (the router's body limit), 422 too many lines.
pub(super) async fn post(State(api): State<Arc<Api>>, body: Bytes) -> Response {
    let Ok(upload) = serde_json::from_slice::<Upload>(&body) else {
        return (StatusCode::BAD_REQUEST, "JSON invalide\n").into_response();
    };
    if !check::is_install(&upload.install) {
        return bad_install();
    }
    let known = match api.loot.known_items(&api.gamedata).await {
        Ok(known) => known,
        Err(e) => return internal(&e),
    };
    let install = upload.install.clone();
    let checked = match check::check(upload, &known) {
        Ok(checked) => checked,
        Err(Reject::TooMany) => {
            return (StatusCode::UNPROCESSABLE_ENTITY, "trop de lignes\n").into_response();
        }
    };
    if let Err(e) = api.loot.db.replace(&install, unix_now(), &checked).await {
        return internal(&e);
    }
    api.loot.mark_dirty();
    Json(json!({
        "npcs": checked.npcs.len(),
        "items": checked.items.len(),
        "dropped": checked.dropped,
    }))
    .into_response()
}

/// DELETE: 204 even when nothing was there, 400 when `install` is not an id.
pub(super) async fn delete(State(api): State<Arc<Api>>, Path(install): Path<String>) -> Response {
    if !check::is_install(&install) {
        return bad_install();
    }
    if let Err(e) = api.loot.db.delete(&install).await {
        return internal(&e);
    }
    api.loot.mark_dirty();
    StatusCode::NO_CONTENT.into_response()
}

/// The shared sums (CSV), from memory; `X-Scout-Updated` is when they were computed.
pub(super) async fn observed(State(api): State<Arc<Api>>) -> Response {
    let observed = api.loot.observed();
    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                HeaderName::from_static("x-scout-updated"),
                observed.updated.to_string(),
            ),
        ],
        observed.csv,
    )
        .into_response()
}

/// A second, slower rate for uploads and deletions, on top of `guard`.
pub(super) async fn limit(State(api): State<Arc<Api>>, request: Request, next: Next) -> Response {
    let ip = access::client_ip(request.headers());
    if !api.trusted.contains(&ip) && !api.loot_limit.allow(&ip, Instant::now()) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "trop d'envois, réessaie plus tard\n",
        )
            .into_response();
    }
    next.run(request).await
}

fn bad_install() -> Response {
    (
        StatusCode::BAD_REQUEST,
        "identifiant d'installation invalide\n",
    )
        .into_response()
}

#[cfg(test)]
mod tests;
