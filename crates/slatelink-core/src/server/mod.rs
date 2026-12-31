mod assets;
mod guards;
mod rest;
mod upload;
mod ws_session;

use crate::config::{BindMode, DisplayPlacement};
use crate::session::AppState;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::serve::ListenerExt;
use axum::Router;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tracing::{info, warn};

pub fn build_router(state: AppState) -> Router {
    assets::asset_routes()
        // Public pairing & discovery
        .route("/api/health", get(rest::api_health))
        .route("/api/info", get(rest::api_info))
        .route("/api/qr.svg", get(rest::api_qr_svg))
        .route("/api/pair/request", post(rest::api_pair_request))
        .route("/api/pair/status", get(rest::api_pair_status))
        // Authenticated streaming file drop (disables Axum's 2 MB default limit; enforces config.max_upload_bytes while streaming to disk)
        .route("/api/files", get(rest::api_list_files))
        .route(
            "/api/files/upload",
            post(upload::api_upload_file).layer(DefaultBodyLimit::disable()),
        )
        // Loopback-only host control endpoints (guarded via LoopbackGuard extractor)
        .route("/api/host/snapshot", get(rest::api_host_snapshot))
        .route("/api/host/pair/approve", post(rest::api_host_approve))
        .route("/api/host/pair/reject", post(rest::api_host_reject))
        .route("/api/host/pair/rotate", post(rest::api_host_rotate_pair))
        .route("/api/host/device/revoke", post(rest::api_host_revoke))
        .route("/api/host/active-app", post(rest::api_host_active_app))
        .route("/api/host/windows", post(rest::api_host_windows))
        .route("/api/host/running-apps", post(rest::api_host_running_apps))
        .route("/api/host/app-menus", post(rest::api_host_app_menus))
        .route("/api/host/license", post(rest::api_host_license))
        // RFC 6455 Binary WebSocket
        .route("/ws", get(ws_session::ws_handler))
        .with_state(state)
}

pub async fn run_server(state: AppState) -> std::io::Result<()> {
    // Background synthetic preview ticker (250 ms) + responsive 25 ms stylus watchdog OS reaper
    let tick_state = state.clone();
    let mut tick_shutdown = state.shutdown_tx.subscribe();
    let ticker = tokio::spawn(async move {
        let mut watchdog_interval = tokio::time::interval(Duration::from_millis(25));
        let mut preview_ticks: u8 = 0;
        loop {
            tokio::select! {
                _ = tick_shutdown.changed() => break,
                _ = watchdog_interval.tick() => {
                    let release_target = if tick_state.has_active_subscribers() {
                        let mut ist = tick_state.input_state.lock();
                        if ist.watchdog.check_timeout(Instant::now()) {
                            ist.cursor.pressed = false;
                            ist.cursor.pressure = 0.0;
                            let cursor_snap = ist.cursor.clone();
                            let bounds = ist.cache.display_bounds(None, Instant::now());
                            let trusted = ist.cache.accessibility_trusted(Instant::now());
                            if trusted {
                                Some((cursor_snap, bounds))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((cursor_snap, bounds)) = release_target {
                        let allow = tick_state.inner.lock().config.allow_input_injection;
                        if allow {
                            tokio::task::spawn_blocking(move || {
                                let _ = crate::input::release_stuck_stylus_os(&cursor_snap, &bounds);
                            });
                        }
                    }
                    preview_ticks = preview_ticks.wrapping_add(1);
                    if preview_ticks.is_multiple_of(10) {
                        tick_state.maybe_emit_synthetic_frame(false);
                    }
                }
            }
        }
    });

    let shutdown_rx = state.shutdown_tx.subscribe();
    let mut rebind_rx = state.rebind_tx.subscribe();
    rebind_rx.borrow_and_update();

    loop {
        let (port, bind_mode, selected_ip) = {
            let inner = state.inner.lock();
            (inner.config.port, inner.config.bind_mode, inner.bind_ip)
        };
        let bind_addr = match bind_mode {
            BindMode::UsbOnlyLoopback => SocketAddr::from(([127, 0, 0, 1], port)),
            BindMode::LanWifi => SocketAddr::new(selected_ip, port),
        };

        let listener = match TcpListener::bind(bind_addr).await {
            Ok(l) => l,
            Err(e) if bind_mode == BindMode::LanWifi && !selected_ip.is_loopback() => {
                warn!(addr = %bind_addr, error = %e, "selected LAN IP bind failed; falling back to 127.0.0.1");
                TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?
            }
            Err(e) => {
                ticker.abort();
                return Err(e);
            }
        };
        let local_addr = listener.local_addr().unwrap_or(bind_addr);
        info!(
            addr = %local_addr,
            advertised = %state.base_url(),
            "SlateLink server listening"
        );

        let app = build_router(state.clone());
        let listener = listener.tap_io(|tcp_stream| {
            let _ = tcp_stream.set_nodelay(true);
        });

        let mut stop_serve_shutdown = shutdown_rx.clone();
        let mut stop_serve_rebind = rebind_rx.clone();
        let mut rebind_requested = false;
        let rebind_flag = Arc::new(AtomicBool::new(false));
        let rebind_flag_inner = Arc::clone(&rebind_flag);

        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = stop_serve_shutdown.changed() => {}
                res = stop_serve_rebind.changed() => {
                    if res.is_ok() {
                        rebind_flag_inner.store(true, Ordering::Relaxed);
                    }
                }
            }
        })
        .await?;

        if rebind_flag.load(Ordering::Relaxed) && !*shutdown_rx.borrow() {
            rebind_requested = true;
            rebind_rx.borrow_and_update();
            info!("rebinding SlateLink listener after bind mode change");
        }
        if !rebind_requested {
            break;
        }
    }

    ticker.abort();
    Ok(())
}

pub fn set_display_placement(state: &AppState, placement: DisplayPlacement) {
    state.update_config_and_broadcast(|cfg| {
        cfg.display_placement = placement;
    });
}

#[cfg(test)]
mod tests {
    use super::guards::{is_same_host_origin, require_loopback};
    use super::*;
    use crate::ws::{read_frame, WsFrame};
    use axum::http::{header, HeaderMap};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    fn make_masked_text_frame(text: &str) -> Vec<u8> {
        let payload = text.as_bytes();
        let mask = [0x12u8, 0x34, 0x56, 0x78];
        let mut out = Vec::with_capacity(14 + payload.len());
        out.push(0x81);
        if payload.len() <= 125 {
            out.push(0x80 | payload.len() as u8);
        } else {
            out.push(0x80 | 126);
            out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        out.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            out.push(b ^ mask[i & 3]);
        }
        out
    }

    #[tokio::test]
    async fn ws_survives_concurrent_binary_frames_and_client_inputs() {
        let tmp =
            std::env::temp_dir().join(format!("slatelink-ws-stress-{}", uuid::Uuid::new_v4()));
        let cfg = crate::config::ServerConfig {
            data_dir: tmp.clone(),
            download_dir: tmp.join("dl"),
            allow_input_injection: false,
            ..Default::default()
        };
        let state = AppState::new(cfg, true);

        let pair = state.request_pairing("Stress Client", "test", "nonce1", "127.0.0.1");
        let token = pair.issued_token.expect("auto-approved loopback token");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state.clone());
        let srv_state = state.clone();
        let server_task = tokio::spawn(async move {
            let mut rx = srv_state.shutdown_tx.subscribe();
            let listener = listener.tap_io(|tcp_stream| {
                let _ = tcp_stream.set_nodelay(true);
            });
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.changed().await;
            })
            .await
            .unwrap();
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.set_nodelay(true).unwrap();
        let req = format!(
            "GET /ws?token={} HTTP/1.1\r\n\
             Host: {}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n",
            token, addr
        );
        stream.write_all(req.as_bytes()).await.unwrap();

        let mut hdr = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte).await.unwrap();
            hdr.push(byte[0]);
            if hdr.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let hdr_str = String::from_utf8_lossy(&hdr);
        assert!(
            hdr_str.contains("101 Switching Protocols"),
            "hdr={}",
            hdr_str
        );

        let (mut rd, mut wr) = tokio::io::split(stream);

        let producer_state = state.clone();
        let producer = tokio::spawn(async move {
            let payload = vec![0x42u8; 16 * 1024];
            for i in 0u8..80 {
                let mut frame = payload.clone();
                frame[0] = i;
                producer_state.push_external_frame(640, 360, &frame, false);
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });

        let sender = tokio::spawn(async move {
            for i in 0..120u32 {
                let msg = if i % 10 == 0 {
                    format!(r#"{{"type":"ping","client_ts_ms":{}}}"#, i)
                } else {
                    r#"{"type":"input","event":{"kind":"pointer_move_relative","dx":1,"dy":1}}"#
                        .to_string()
                };
                let frame = make_masked_text_frame(&msg);
                let mid = frame.len() / 2;
                wr.write_all(&frame[..mid]).await.unwrap();
                tokio::task::yield_now().await;
                wr.write_all(&frame[mid..]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
            wr
        });

        let mut pongs = 0usize;
        let mut binaries = 0usize;
        let mut closed_early = false;
        let read_loop = async {
            loop {
                match read_frame(&mut rd).await {
                    Ok(Some(WsFrame::Text(txt))) => {
                        if txt.contains("\"type\":\"pong\"") {
                            pongs += 1;
                            if pongs == 12 {
                                break;
                            }
                        }
                    }
                    Ok(Some(WsFrame::Binary(_))) => {
                        binaries += 1;
                    }
                    Ok(Some(WsFrame::Close(_, _))) | Ok(None) | Err(_) => {
                        closed_early = true;
                        break;
                    }
                    Ok(Some(_)) => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), read_loop)
            .await
            .expect("timed out waiting for all 12 pongs");

        producer.await.unwrap();
        let _wr = sender.await.unwrap();
        let _ = state.shutdown_tx.send(true);
        let _ = server_task.await;
        let _ = std::fs::remove_dir_all(&tmp);

        assert!(
            !closed_early,
            "WebSocket disconnected early under concurrency"
        );
        assert_eq!(pongs, 12, "expected all 12 pongs");
        assert!(binaries > 0, "expected binary frames streamed");
    }

    #[test]
    fn loopback_host_and_origin_guards_reject_dns_rebinding() {
        let loopback = SocketAddr::from(([127, 0, 0, 1], 55555));
        let mut ok_headers = HeaderMap::new();
        ok_headers.insert(header::HOST, "127.0.0.1:8420".parse().unwrap());
        assert!(require_loopback(loopback, &ok_headers, 8420).is_none());

        let mut evil_host = HeaderMap::new();
        evil_host.insert(header::HOST, "evil.example:8420".parse().unwrap());
        assert!(require_loopback(loopback, &evil_host, 8420).is_some());

        let mut evil_origin = HeaderMap::new();
        evil_origin.insert(header::HOST, "127.0.0.1:8420".parse().unwrap());
        evil_origin.insert(header::ORIGIN, "https://attacker.test".parse().unwrap());
        assert!(require_loopback(loopback, &evil_origin, 8420).is_some());
    }

    #[test]
    fn ws_origin_guard_allows_same_host_and_blocks_cross_origin() {
        let mut none = HeaderMap::new();
        none.insert(header::HOST, "192.168.1.10:8420".parse().unwrap());
        assert!(is_same_host_origin(&none));

        let mut same = HeaderMap::new();
        same.insert(header::HOST, "192.168.1.10:8420".parse().unwrap());
        same.insert(header::ORIGIN, "http://192.168.1.10:8420".parse().unwrap());
        assert!(is_same_host_origin(&same));

        let mut cross = HeaderMap::new();
        cross.insert(header::HOST, "192.168.1.10:8420".parse().unwrap());
        cross.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!is_same_host_origin(&cross));
    }

    #[tokio::test]
    async fn streaming_upload_accepts_over_2mb_and_enforces_limit() {
        let tmp = std::env::temp_dir().join(format!("slatelink-upload-{}", uuid::Uuid::new_v4()));
        let dl_dir = tmp.join("dl");
        let cfg = crate::config::ServerConfig {
            data_dir: tmp.clone(),
            download_dir: dl_dir.clone(),
            max_upload_bytes: 4 * 1024 * 1024,
            ..Default::default()
        };
        let state = AppState::new(cfg, true);
        let pair = state.request_pairing("Uploader", "test", "nonce-u1", "127.0.0.1");
        let token = pair.issued_token.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state.clone());
        let srv_state = state.clone();
        let server_task = tokio::spawn(async move {
            let mut rx = srv_state.shutdown_tx.subscribe();
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.changed().await;
            })
            .await
            .unwrap();
        });

        async fn post_upload(addr: SocketAddr, token: &str, name: &str, payload: &[u8]) -> String {
            let stream = TcpStream::connect(addr).await.unwrap();
            let (mut rd, mut wr) = tokio::io::split(stream);
            let req_head = format!(
                "POST /api/files/upload?filename={name} HTTP/1.1\r\n\
                 Host: {addr}\r\n\
                 Authorization: Bearer {token}\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                payload.len()
            );
            let owned = payload.to_vec();
            let writer = tokio::spawn(async move {
                if wr.write_all(req_head.as_bytes()).await.is_ok() {
                    for chunk in owned.chunks(64 * 1024) {
                        if wr.write_all(chunk).await.is_err() {
                            break;
                        }
                    }
                }
            });
            let mut resp = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => resp.extend_from_slice(&buf[..n]),
                }
            }
            let _ = writer.await;
            String::from_utf8_lossy(&resp).to_string()
        }

        async fn post_upload_chunked(
            addr: SocketAddr,
            token: &str,
            name: &str,
            payload: &[u8],
        ) -> String {
            let stream = TcpStream::connect(addr).await.unwrap();
            let (mut rd, mut wr) = tokio::io::split(stream);
            let req_head = format!(
                "POST /api/files/upload?filename={name} HTTP/1.1\r\n\
                 Host: {addr}\r\n\
                 Authorization: Bearer {token}\r\n\
                 Transfer-Encoding: chunked\r\n\
                 Connection: close\r\n\r\n"
            );
            let owned = payload.to_vec();
            let writer = tokio::spawn(async move {
                if wr.write_all(req_head.as_bytes()).await.is_ok() {
                    for chunk in owned.chunks(128 * 1024) {
                        if wr
                            .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                            .await
                            .is_err()
                            || wr.write_all(chunk).await.is_err()
                            || wr.write_all(b"\r\n").await.is_err()
                        {
                            break;
                        }
                    }
                    let _ = wr.write_all(b"0\r\n\r\n").await;
                }
            });
            let mut resp = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => resp.extend_from_slice(&buf[..n]),
                }
            }
            let _ = writer.await;
            String::from_utf8_lossy(&resp).to_string()
        }

        let ok_payload = vec![0x5Au8; 3 * 1024 * 1024];
        let resp_ok = post_upload(addr, &token, "big.bin", &ok_payload).await;
        assert!(
            resp_ok.starts_with("HTTP/1.1 200"),
            "resp={}",
            &resp_ok[..resp_ok.len().min(200)]
        );
        assert_eq!(
            std::fs::metadata(dl_dir.join("big.bin")).unwrap().len(),
            ok_payload.len() as u64
        );

        let bad_payload = vec![0xAAu8; 5 * 1024 * 1024];
        let resp_413 = post_upload(addr, &token, "too-big.bin", &bad_payload).await;
        assert!(
            resp_413.starts_with("HTTP/1.1 413"),
            "resp={}",
            &resp_413[..resp_413.len().min(200)]
        );

        let resp_chunked_413 =
            post_upload_chunked(addr, &token, "too-big-chunked.bin", &bad_payload).await;
        assert!(
            resp_chunked_413.starts_with("HTTP/1.1 413"),
            "resp={}",
            &resp_chunked_413[..resp_chunked_413.len().min(200)]
        );

        // Simulate abrupt client disconnect mid-upload -> TempFileGuard cleans up .part
        {
            let mut stream = TcpStream::connect(addr).await.unwrap();
            let req_head = format!(
                "POST /api/files/upload?filename=aborted.bin HTTP/1.1\r\n\
                 Host: {addr}\r\n\
                 Authorization: Bearer {token}\r\n\
                 Content-Length: 1000000\r\n\
                 Connection: close\r\n\r\n"
            );
            stream.write_all(req_head.as_bytes()).await.unwrap();
            stream.write_all(&[0x11u8; 4096]).await.unwrap();
            drop(stream);
            tokio::time::sleep(Duration::from_millis(80)).await;
        }

        let leftovers: Vec<_> = std::fs::read_dir(&dl_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .collect();
        assert!(leftovers.is_empty(), "leftover .part files found");

        let _ = state.shutdown_tx.send(true);
        let _ = server_task.await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bearer_header_parsing_is_case_insensitive() {
        let q = std::collections::HashMap::new();
        for hdr in ["Bearer abc123", "bearer abc123", "BEARER  abc123 "] {
            let mut map = HeaderMap::new();
            map.insert(header::AUTHORIZATION, hdr.parse().unwrap());
            assert_eq!(
                guards::extract_bearer_or_query(&map, &q).as_deref(),
                Some("abc123")
            );
        }
        let mut bad = HeaderMap::new();
        bad.insert(header::AUTHORIZATION, "Basic abc123".parse().unwrap());
        assert_eq!(guards::extract_bearer_or_query(&bad, &q), None);
    }

    #[tokio::test]
    async fn concurrent_duplicate_uploads_never_overwrite() {
        let tmp = std::env::temp_dir().join(format!("slatelink-race-{}", uuid::Uuid::new_v4()));
        let dl_dir = tmp.join("dl");
        let cfg = crate::config::ServerConfig {
            data_dir: tmp.clone(),
            download_dir: dl_dir.clone(),
            ..Default::default()
        };
        let state = AppState::new(cfg, true);
        let pair = state.request_pairing("Race Tester", "test", "nonce-r1", "127.0.0.1");
        let token = pair.issued_token.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state.clone());
        let srv_state = state.clone();
        let server_task = tokio::spawn(async move {
            let mut rx = srv_state.shutdown_tx.subscribe();
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.changed().await;
            })
            .await
            .unwrap();
        });

        let mut handles = Vec::new();
        for i in 0..8usize {
            let tok = token.clone();
            handles.push(tokio::spawn(async move {
                let payload = format!("upload-body-{i}");
                let mut stream = TcpStream::connect(addr).await.unwrap();
                let req = format!(
                    "POST /api/files/upload?filename=race.txt HTTP/1.1\r\n\
                     Host: {addr}\r\n\
                     Authorization: bearer {tok}\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream.write_all(req.as_bytes()).await.unwrap();
                let mut resp = Vec::new();
                stream.read_to_end(&mut resp).await.unwrap();
                let text = String::from_utf8_lossy(&resp).to_string();
                assert!(text.starts_with("HTTP/1.1 200"), "resp={text}");
                let (_, body) = text.split_once("\r\n\r\n").unwrap();
                let v: serde_json::Value = serde_json::from_str(body).unwrap();
                (v["filename"].as_str().unwrap().to_string(), payload)
            }));
        }

        let mut names = std::collections::HashSet::new();
        for h in handles {
            let (name, expected_body) = h.await.unwrap();
            assert!(names.insert(name.clone()), "duplicate filename {name}");
            let saved = std::fs::read_to_string(dl_dir.join(&name)).unwrap();
            assert_eq!(saved, expected_body);
        }
        assert_eq!(names.len(), 8);

        let _ = state.shutdown_tx.send(true);
        let _ = server_task.await;
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
