use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
pub const MAX_FRAME_LEN: usize = 4 * 1024 * 1024; // 4 MB safety limit

pub fn compute_accept_key(sec_websocket_key: &str) -> String {
    let mut combined = String::with_capacity(sec_websocket_key.len() + WS_GUID.len());
    combined.push_str(sec_websocket_key.trim());
    combined.push_str(WS_GUID);
    let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, combined.as_bytes());
    B64.encode(hash.as_ref())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Option<u16>, String),
}

struct RawWsFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

async fn read_raw_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<RawWsFrame>> {
    let mut hdr = [0u8; 2];
    match reader.read_exact(&mut hdr).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }

    let fin = (hdr[0] & 0x80) != 0;
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let len_code = (hdr[1] & 0x7F) as u64;

    let payload_len = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut ext = [0u8; 2];
            reader.read_exact(&mut ext).await?;
            u16::from_be_bytes(ext) as usize
        }
        127 => {
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext).await?;
            let l = u64::from_be_bytes(ext);
            if l > MAX_FRAME_LEN as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ws frame too large",
                ));
            }
            l as usize
        }
        _ => unreachable!(),
    };

    if payload_len > MAX_FRAME_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ws frame exceeds limit",
        ));
    }

    let mask_key = if masked {
        let mut m = [0u8; 4];
        reader.read_exact(&mut m).await?;
        Some(m)
    } else {
        None
    };

    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).await?;
    }

    if let Some(mask) = mask_key {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
    }

    Ok(Some(RawWsFrame {
        fin,
        opcode,
        payload,
    }))
}

/// Reads a complete RFC 6455 WebSocket message, reassembling fragmented continuation frames
/// (opcode 0x0) while allowing interleaved control frames (Ping/Pong/Close).
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<WsFrame>> {
    let mut frag_opcode: Option<u8> = None;
    let mut frag_buf: Vec<u8> = Vec::new();

    loop {
        let Some(raw) = read_raw_frame(reader).await? else {
            return Ok(None);
        };

        // Control frames may be interleaved between fragmented data frames.
        match raw.opcode {
            0x8 => {
                return if raw.payload.len() >= 2 {
                    let code = u16::from_be_bytes([raw.payload[0], raw.payload[1]]);
                    let reason = String::from_utf8_lossy(&raw.payload[2..]).to_string();
                    Ok(Some(WsFrame::Close(Some(code), reason)))
                } else {
                    Ok(Some(WsFrame::Close(None, String::new())))
                };
            }
            0x9 => return Ok(Some(WsFrame::Ping(raw.payload))),
            0xA => return Ok(Some(WsFrame::Pong(raw.payload))),
            0x0 => {
                let Some(op) = frag_opcode else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected continuation frame",
                    ));
                };
                if frag_buf.len().saturating_add(raw.payload.len()) > MAX_FRAME_LEN {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "fragmented ws message exceeds limit",
                    ));
                }
                frag_buf.extend_from_slice(&raw.payload);
                if raw.fin {
                    let payload = std::mem::take(&mut frag_buf);
                    return match op {
                        0x1 => {
                            let text = String::from_utf8(payload).map_err(|_| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "invalid utf8 in ws text",
                                )
                            })?;
                            Ok(Some(WsFrame::Text(text)))
                        }
                        _ => Ok(Some(WsFrame::Binary(payload))),
                    };
                }
            }
            0x1 | 0x2 => {
                if raw.fin {
                    return match raw.opcode {
                        0x1 => {
                            let text = String::from_utf8(raw.payload).map_err(|_| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "invalid utf8 in ws text",
                                )
                            })?;
                            Ok(Some(WsFrame::Text(text)))
                        }
                        _ => Ok(Some(WsFrame::Binary(raw.payload))),
                    };
                }
                frag_opcode = Some(raw.opcode);
                frag_buf = raw.payload;
            }
            _ => {
                return Ok(Some(WsFrame::Binary(Vec::new())));
            }
        }
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    opcode: u8,
    payload: &[u8],
) -> io::Result<()> {
    let len = payload.len();
    let hdr_len = if len <= 125 {
        2
    } else if len <= u16::MAX as usize {
        4
    } else {
        10
    };

    // Fast stack path for small control/pong/input packets: single syscall, no heap alloc.
    if hdr_len + len <= 1024 {
        let mut buf = [0u8; 1024];
        write_header_into(&mut buf, opcode, len);
        if len > 0 {
            buf[hdr_len..hdr_len + len].copy_from_slice(payload);
        }
        writer.write_all(&buf[..hdr_len + len]).await?;
        return writer.flush().await;
    }

    // Vectored write sends header + payload directly without copying large frames into a new Vec.
    let mut hdr = [0u8; 10];
    write_header_into(&mut hdr, opcode, len);
    let mut hdr_off = 0usize;
    let mut pay_off = 0usize;
    while hdr_off < hdr_len || pay_off < len {
        let wrote = if hdr_off < hdr_len {
            let bufs = [
                io::IoSlice::new(&hdr[hdr_off..hdr_len]),
                io::IoSlice::new(&payload[pay_off..]),
            ];
            writer.write_vectored(&bufs).await?
        } else {
            writer.write(&payload[pay_off..]).await?
        };
        if wrote == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "failed to write whole websocket frame",
            ));
        }
        let rem_hdr = hdr_len - hdr_off;
        if wrote < rem_hdr {
            hdr_off += wrote;
        } else {
            hdr_off = hdr_len;
            pay_off += wrote - rem_hdr;
        }
    }
    writer.flush().await
}

fn write_header_into(out: &mut [u8], opcode: u8, len: usize) {
    out[0] = 0x80 | (opcode & 0x0F);
    if len <= 125 {
        out[1] = len as u8;
    } else if len <= u16::MAX as usize {
        out[1] = 126;
        out[2..4].copy_from_slice(&(len as u16).to_be_bytes());
    } else {
        out[1] = 127;
        out[2..10].copy_from_slice(&(len as u64).to_be_bytes());
    }
}

pub async fn write_text<W: AsyncWrite + Unpin>(writer: &mut W, text: &str) -> io::Result<()> {
    write_frame(writer, 0x1, text.as_bytes()).await
}

pub async fn write_binary<W: AsyncWrite + Unpin>(writer: &mut W, data: &[u8]) -> io::Result<()> {
    write_frame(writer, 0x2, data).await
}

pub async fn write_ping<W: AsyncWrite + Unpin>(writer: &mut W, data: &[u8]) -> io::Result<()> {
    write_frame(writer, 0x9, data).await
}

pub async fn write_pong<W: AsyncWrite + Unpin>(writer: &mut W, data: &[u8]) -> io::Result<()> {
    write_frame(writer, 0xA, data).await
}

pub async fn write_close<W: AsyncWrite + Unpin>(
    writer: &mut W,
    code: u16,
    reason: &str,
) -> io::Result<()> {
    let mut payload = Vec::with_capacity(2 + reason.len());
    payload.extend_from_slice(&code.to_be_bytes());
    payload.extend_from_slice(reason.as_bytes());
    write_frame(writer, 0x8, &payload).await
}

/// Minimal adapter turning `hyper::upgrade::Upgraded` into `tokio::io::{AsyncRead, AsyncWrite}`
/// without pulling in extra dependencies.
pub struct HyperIo(pub hyper::upgrade::Upgraded);

impl AsyncRead for HyperIo {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        let mut read_buf = [0u8; 16384];
        let max_len = buf.remaining().min(read_buf.len());
        let mut hbuf = hyper::rt::ReadBuf::new(&mut read_buf[..max_len]);
        match hyper::rt::Read::poll_read(std::pin::Pin::new(&mut self.0), cx, hbuf.unfilled()) {
            std::task::Poll::Ready(Ok(())) => {
                let filled = hbuf.filled();
                buf.put_slice(filled);
                std::task::Poll::Ready(Ok(()))
            }
            std::task::Poll::Ready(Err(e)) => std::task::Poll::Ready(Err(e)),
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
}

impl AsyncWrite for HyperIo {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        hyper::rt::Write::poll_write(std::pin::Pin::new(&mut self.0), cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        hyper::rt::Write::poll_flush(std::pin::Pin::new(&mut self.0), cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        hyper::rt::Write::poll_shutdown(std::pin::Pin::new(&mut self.0), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_vector_matches_spec() {
        // Canonical test vector from RFC 6455 Section 1.3
        let accept = compute_accept_key("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[tokio::test]
    async fn fragmented_text_frame_reassembles() {
        // Frame 1: FIN=0, opcode=0x1 (text), unmasked "hel"
        // Frame 2: FIN=1, opcode=0x0 (continuation), unmasked "lo"
        let bytes: Vec<u8> = vec![0x01, 0x03, b'h', b'e', b'l', 0x80, 0x02, b'l', b'o'];
        let mut cursor = std::io::Cursor::new(bytes);
        let msg = read_frame(&mut cursor).await.unwrap().unwrap();
        assert_eq!(msg, WsFrame::Text("hello".to_string()));
    }

    #[tokio::test]
    async fn coalesced_write_round_trips_small_and_large_frames() {
        let (mut client, mut server) = tokio::io::duplex(256 * 1024);
        let large = vec![0xABu8; 70_000];
        let large_clone = large.clone();
        let writer = tokio::spawn(async move {
            write_ping(&mut server, b"hb").await.unwrap();
            write_text(&mut server, "{\"ok\":true}").await.unwrap();
            write_binary(&mut server, &large_clone).await.unwrap();
        });
        assert_eq!(
            read_frame(&mut client).await.unwrap().unwrap(),
            WsFrame::Ping(b"hb".to_vec())
        );
        assert_eq!(
            read_frame(&mut client).await.unwrap().unwrap(),
            WsFrame::Text("{\"ok\":true}".to_string())
        );
        assert_eq!(
            read_frame(&mut client).await.unwrap().unwrap(),
            WsFrame::Binary(large)
        );
        writer.await.unwrap();
    }
}
