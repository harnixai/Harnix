//! Bulk: attachments in, exports out, never on an event channel.
//!
//! A one-shot grant is exchanged for a URL, the payload lands on disk, and
//! what travels afterwards is a path. This holds in every topology, because
//! what it prevents — one image filling the frame ceiling — is not a property
//! of any of them (concept §3.3.3, fourth invariant).

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use tracing::warn;

use crate::AppState;

/// Who issued the grant and where it lands: the contract's, so that a module claims uploads
/// without naming this crate.
pub use harnix_contract::BulkStore;

/// The most any grant can be issued for, and so the most this route will read. Above every
/// ceiling a grant is issued under, so the refusal comes from the check that knows which grant
/// this is and what it was promised.
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(serde::Deserialize)]
pub struct Grant {
    token: Option<String>,
}

/// The grant is checked before a byte of the body is read, and the body goes to disk as it
/// arrives, under the grant's own ceiling: a request without a valid grant costs no memory, and
/// one with it costs a chunk. At most [`crate::MAX_UPLOADS_IN_FLIGHT`] bodies are read at once.
pub async fn upload(State(state): State<AppState>, Query(grant): Query<Grant>, body: Body) -> Response {
    use futures::StreamExt as _;
    use tokio::io::AsyncWriteExt as _;

    let Ok(_slot) = state.upload_slots.clone().try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many uploads in progress; retry shortly").into_response();
    };
    let Some(token) = grant.token else {
        return (StatusCode::BAD_REQUEST, "missing token").into_response();
    };
    let Some((path, ceiling)) = state.bulk.claim(&token).await else {
        return (StatusCode::FORBIDDEN, "unknown or spent upload token").into_response();
    };
    let ceiling = ceiling.min(MAX_BODY_BYTES);
    let mut file = match tokio::fs::File::create(&path).await {
        Ok(file) => file,
        Err(e) => {
            warn!(error = %e, "upload write failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, "write failed").into_response();
        }
    };
    let mut stream = body.into_data_stream();
    let mut total = 0usize;
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return (StatusCode::BAD_REQUEST, "the body ended before it was read").into_response();
        };
        total += chunk.len();
        if total > ceiling {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("{total} bytes or more; this grant was issued for at most {ceiling}"),
            )
                .into_response();
        }
        if let Err(e) = file.write_all(&chunk).await {
            warn!(error = %e, "upload write failed");
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return (StatusCode::INTERNAL_SERVER_ERROR, "write failed").into_response();
        }
    }
    if let Err(e) = file.flush().await {
        warn!(error = %e, "upload write failed");
        return (StatusCode::INTERNAL_SERVER_ERROR, "write failed").into_response();
    }
    axum::Json(serde_json::json!({"path": path.display().to_string()})).into_response()
}
