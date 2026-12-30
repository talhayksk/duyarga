//! Native messaging framing tests (architecture 13.4): 4-byte little-endian
//! length + UTF-8 JSON, 8 KiB limit, partial reads, oversize rejection that
//! keeps the stream aligned.

use duyarga_contract::d_ipc::D_NM_MAX_MESSAGE_BYTES;
use duyarga_nm_host::framing::{
    encode_frame, read_frame, read_frame_allowing_oversize, write_frame, FrameRead,
    MAX_OVERSIZE_DRAIN_BYTES,
};
use std::io::{Cursor, Read};

/// Reader that returns at most one byte per `read` call (fragmented stream).
struct OneByteReader {
    data: Vec<u8>,
    position: usize,
}

impl Read for OneByteReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.position >= self.data.len() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.data[self.position];
        self.position += 1;
        Ok(1)
    }
}

#[test]
fn frames_use_a_4_byte_little_endian_length_prefix() {
    let frame = encode_frame(b"{\"v\":1}").unwrap();
    assert_eq!(&frame[..4], &[7, 0, 0, 0]);
    assert_eq!(&frame[4..], b"{\"v\":1}");
    let mut reader = Cursor::new(frame);
    assert_eq!(read_frame(&mut reader).unwrap().unwrap(), b"{\"v\":1}");
    assert!(read_frame(&mut reader).unwrap().is_none(), "clean EOF at a boundary");
}

#[test]
fn messages_over_8_kib_are_rejected_on_encode_and_decode() {
    let oversize = vec![b'x'; D_NM_MAX_MESSAGE_BYTES + 1];
    let err = encode_frame(&oversize).unwrap_err();
    assert!(err.contains("8192"));
    let mut header_plus = (D_NM_MAX_MESSAGE_BYTES as u32 + 1).to_le_bytes().to_vec();
    header_plus.extend_from_slice(&oversize);
    let mut reader = Cursor::new(header_plus);
    let err = read_frame(&mut reader).unwrap_err();
    assert!(err.contains("8192"));
    // Exactly 8 KiB is accepted.
    let max = vec![b'y'; D_NM_MAX_MESSAGE_BYTES];
    let frame = encode_frame(&max).unwrap();
    let mut reader = Cursor::new(frame);
    assert_eq!(
        read_frame(&mut reader).unwrap().unwrap().len(),
        D_NM_MAX_MESSAGE_BYTES
    );
}

#[test]
fn truncated_header_or_payload_is_an_error() {
    let mut reader = Cursor::new(vec![1u8, 0, 0]);
    assert!(read_frame(&mut reader).unwrap_err().contains("truncated"));
    let mut short_frame = encode_frame(b"hello").unwrap();
    short_frame.truncate(7);
    let mut reader = Cursor::new(short_frame);
    assert!(read_frame(&mut reader).unwrap_err().contains("truncated"));
}

#[test]
fn write_frame_writes_the_encoded_bytes() {
    let mut out: Vec<u8> = Vec::new();
    write_frame(&mut out, b"ok").unwrap();
    assert_eq!(out, vec![2, 0, 0, 0, b'o', b'k']);
}

#[test]
fn fragmented_reads_are_reassembled_one_byte_at_a_time() {
    let mut stream = Vec::new();
    stream.extend_from_slice(&encode_frame(b"{\"type\":\"hello\"}").unwrap());
    stream.extend_from_slice(&encode_frame(b"{\"type\":\"page_submit\"}").unwrap());
    let mut reader = OneByteReader {
        data: stream.clone(),
        position: 0,
    };
    assert_eq!(
        read_frame_allowing_oversize(&mut reader).unwrap(),
        FrameRead::Frame(b"{\"type\":\"hello\"}".to_vec())
    );
    assert_eq!(
        read_frame_allowing_oversize(&mut reader).unwrap(),
        FrameRead::Frame(b"{\"type\":\"page_submit\"}".to_vec())
    );
    assert_eq!(read_frame_allowing_oversize(&mut reader).unwrap(), FrameRead::Eof);
}

#[test]
fn oversize_frame_is_drained_and_the_next_frame_stays_readable() {
    let oversize_len = D_NM_MAX_MESSAGE_BYTES + 500;
    let mut stream = Vec::new();
    stream.extend_from_slice(&(oversize_len as u32).to_le_bytes());
    stream.extend(std::iter::repeat(b'x').take(oversize_len));
    stream.extend_from_slice(&encode_frame(b"{\"type\":\"hello\"}").unwrap());
    let mut reader = Cursor::new(stream);
    assert_eq!(
        read_frame_allowing_oversize(&mut reader).unwrap(),
        FrameRead::Oversize { length: oversize_len }
    );
    assert_eq!(
        read_frame_allowing_oversize(&mut reader).unwrap(),
        FrameRead::Frame(b"{\"type\":\"hello\"}".to_vec())
    );
    assert_eq!(read_frame_allowing_oversize(&mut reader).unwrap(), FrameRead::Eof);
}

#[test]
fn oversize_declaration_beyond_the_drain_limit_is_a_framing_error() {
    let too_large = MAX_OVERSIZE_DRAIN_BYTES + 1;
    let mut stream = (too_large as u32).to_le_bytes().to_vec();
    stream.extend(std::iter::repeat(b'x').take(1024));
    let mut reader = Cursor::new(stream);
    let err = read_frame_allowing_oversize(&mut reader).unwrap_err();
    assert!(err.contains("drain limit"));
}

#[test]
fn oversize_payload_truncated_mid_drain_is_an_error() {
    let declared = D_NM_MAX_MESSAGE_BYTES + 100;
    let mut stream = (declared as u32).to_le_bytes().to_vec();
    stream.extend(std::iter::repeat(b'x').take(10));
    let mut reader = Cursor::new(stream);
    let err = read_frame_allowing_oversize(&mut reader).unwrap_err();
    assert!(err.contains("truncated"));
}
