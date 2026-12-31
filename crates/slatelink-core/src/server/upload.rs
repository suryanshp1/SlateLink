use super::guards::extract_bearer_or_query;
use crate::protocol::ServerMessage;
use crate::security::sanitize_filename;
use crate::session::{AppState, UploadedFileRecord};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// RAII guard that removes an uncommitted `.part` upload file on any early error
/// return or task cancellation (e.g., client dropping TCP mid-upload).
struct TempFileGuard {
    path: PathBuf,
    committed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            committed: false,
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub async fn api_upload_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    mut body: axum::body::Body,
) -> Response {
    let Some(tok) = extract_bearer_or_query(&headers, &q) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "missing token" })),
        )
            .into_response();
    };
    let ip = addr.ip().to_string();
    let Some(dev) = state.verify_device_token(&tok, &ip) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid token" })),
        )
            .into_response();
    };
    let (dl_dir, max_bytes) = {
        let inner = state.inner.lock();
        (
            inner.config.download_dir.clone(),
            inner.config.max_upload_bytes,
        )
    };
    if let Some(len) = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
    {
        if len > max_bytes {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({ "error": "file too large" })),
            )
                .into_response();
        }
    }

    let raw_name = q
        .get("filename")
        .map(|s| s.as_str())
        .unwrap_or("upload.bin");
    let safe_name = sanitize_filename(raw_name);
    if let Err(e) = tokio::fs::create_dir_all(&dl_dir).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let tmp_guard =
        TempFileGuard::new(dl_dir.join(format!(".slatelink-{}.part", uuid::Uuid::new_v4())));
    let mut file = match tokio::fs::File::create(tmp_guard.path()).await {
        Ok(f) => f,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let mut total_bytes: usize = 0;
    loop {
        let next = std::future::poll_fn(|cx| {
            hyper::body::Body::poll_frame(std::pin::Pin::new(&mut body), cx)
        })
        .await;
        match next {
            Some(Ok(frame)) => {
                if let Ok(chunk) = frame.into_data() {
                    total_bytes = total_bytes.saturating_add(chunk.len());
                    if total_bytes > max_bytes {
                        drop(file);
                        return (
                            StatusCode::PAYLOAD_TOO_LARGE,
                            Json(serde_json::json!({ "error": "file too large" })),
                        )
                            .into_response();
                    }
                    if let Err(e) = file.write_all(&chunk).await {
                        drop(file);
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({ "error": e.to_string() })),
                        )
                            .into_response();
                    }
                }
            }
            Some(Err(e)) => {
                drop(file);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("upload interrupted: {e}") })),
                )
                    .into_response();
            }
            None => break,
        }
    }

    if let Err(e) = file.flush().await {
        drop(file);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    drop(file);

    let tmp_path = tmp_guard.path().to_path_buf();
    let dl_dir_clone = dl_dir.clone();
    let safe_name_clone = safe_name.clone();
    let target = match tokio::task::spawn_blocking(move || {
        commit_unique(&tmp_path, &dl_dir_clone, &safe_name_clone)
    })
    .await
    {
        Ok(Ok(path)) => path,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    tmp_guard.commit();

    let rec = UploadedFileRecord {
        id: uuid::Uuid::new_v4().to_string(),
        filename: target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&safe_name)
            .to_string(),
        size_bytes: total_bytes as u64,
        saved_path: target.to_string_lossy().to_string(),
        uploaded_by: dev.device_name,
        uploaded_at: Utc::now(),
    };
    {
        let mut inner = state.inner.lock();
        inner.recent_files.insert(0, rec.clone());
        inner.recent_files.truncate(50);
    }
    state.broadcast_control(&ServerMessage::Notice {
        level: "info".to_string(),
        message: format!("Saved {} to ~/Downloads/SlateLink", rec.filename),
    });
    Json(rec).into_response()
}

/// Atomically claims a unique destination path via `hard_link` (which fails with
/// `AlreadyExists` under concurrent uploads instead of overwriting like `rename`),
/// then unlinks the temporary `.part` file.
fn commit_unique(tmp_path: &Path, dir: &Path, filename: &str) -> std::io::Result<PathBuf> {
    let base = Path::new(filename);
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let ext = base
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    for i in 0..1000 {
        let candidate = if i == 0 {
            dir.join(filename)
        } else {
            dir.join(format!("{}-{}{}", stem, i, ext))
        };
        match std::fs::hard_link(tmp_path, &candidate) {
            Ok(()) => {
                let _ = std::fs::remove_file(tmp_path);
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }

    let fallback = dir.join(format!("{}-{}{}", stem, uuid::Uuid::new_v4(), ext));
    std::fs::hard_link(tmp_path, &fallback)?;
    let _ = std::fs::remove_file(tmp_path);
    Ok(fallback)
}
