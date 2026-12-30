//! Native messaging stdio framing (Chrome/Edge/Firefox standard): 4-byte
//! little-endian length prefix + UTF-8 JSON payload. The extension message is
//! limited to 8 KiB; an oversized frame is drained and rejected by the caller
//! with `ack {ok:false}` without breaking the stream. stdout carries protocol
//! frames only.

use duyarga_contract::d_ipc::D_NM_MAX_MESSAGE_BYTES;
use std::io::{Read, Write};

/// Upper bound for draining a declared oversized frame before the stream is
/// treated as broken (protects the host from an unbounded drain).
pub const MAX_OVERSIZE_DRAIN_BYTES: usize = 1024 * 1024;

/// Result of reading one native-messaging frame when oversized frames are
/// drained instead of treated as fatal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameRead {
    /// One in-limit payload.
    Frame(Vec<u8>),
    /// The declared length exceeded the 8 KiB limit; the payload bytes were
    /// drained and discarded. The caller answers `ack {ok:false}` and continues.
    Oversize { length: usize },
    /// Clean end of stream at a frame boundary.
    Eof,
}

/// Encodes one native-messaging frame: 4-byte little-endian length + payload.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > D_NM_MAX_MESSAGE_BYTES {
        return Err(format!(
            "native messaging message exceeds the {D_NM_MAX_MESSAGE_BYTES} byte limit"
        ));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Reads one frame from stdio; `Ok(None)` on a clean EOF at a frame boundary.
/// An oversized declared length is a hard error here (use
/// [`read_frame_allowing_oversize`] in the host loop to reject and continue).
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut header = [0u8; 4];
    let mut filled = 0usize;
    while filled < 4 {
        let n = reader
            .read(&mut header[filled..])
            .map_err(|e| format!("native messaging read failed: {e}"))?;
        if n == 0 {
            if filled == 0 {
                return Ok(None);
            }
            return Err("truncated native messaging header".to_string());
        }
        filled += n;
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > D_NM_MAX_MESSAGE_BYTES {
        return Err(format!(
            "native messaging message exceeds the {D_NM_MAX_MESSAGE_BYTES} byte limit"
        ));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| format!("truncated native messaging payload: {e}"))?;
    Ok(Some(payload))
}

/// Reads one frame, draining (and reporting) an oversized payload so the
/// protocol stream stays aligned for the next frame.
pub fn read_frame_allowing_oversize<R: Read>(reader: &mut R) -> Result<FrameRead, String> {
    let mut header = [0u8; 4];
    let mut filled = 0usize;
    while filled < 4 {
        let n = reader
            .read(&mut header[filled..])
            .map_err(|e| format!("native messaging read failed: {e}"))?;
        if n == 0 {
            if filled == 0 {
                return Ok(FrameRead::Eof);
            }
            return Err("truncated native messaging header".to_string());
        }
        filled += n;
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > D_NM_MAX_MESSAGE_BYTES {
        if len > MAX_OVERSIZE_DRAIN_BYTES {
            return Err(format!(
                "native messaging frame length {len} exceeds the {MAX_OVERSIZE_DRAIN_BYTES} byte drain limit"
            ));
        }
        drain_exact(reader, len)?;
        return Ok(FrameRead::Oversize { length: len });
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| format!("truncated native messaging payload: {e}"))?;
    Ok(FrameRead::Frame(payload))
}

fn drain_exact<R: Read>(reader: &mut R, mut remaining: usize) -> Result<(), String> {
    let mut scratch = [0u8; 4096];
    while remaining > 0 {
        let take = remaining.min(scratch.len());
        let n = reader
            .read(&mut scratch[..take])
            .map_err(|e| format!("native messaging drain failed: {e}"))?;
        if n == 0 {
            return Err("truncated native messaging payload".to_string());
        }
        remaining -= n;
    }
    Ok(())
}

/// Writes one frame to stdout (or any writer).
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), String> {
    let frame = encode_frame(payload)?;
    writer
        .write_all(&frame)
        .and_then(|_| writer.flush())
        .map_err(|e| format!("native messaging write failed: {e}"))
}
