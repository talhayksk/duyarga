//! DNS query-name parsing from observed UDP port-53 query payloads
//! (architecture §6.6: "dport 53 UDP sorgu yükünden alan adı (en iyi çaba)").
//!
//! Only the QNAME of a DNS *query* is parsed. Compression pointers and
//! truncated/malformed packets are ignored (`None`) instead of being followed,
//! so a hostile or partial payload can never loop or panic the service.

/// Maximum presentation-form domain name length (RFC 1035, without root dot).
const MAX_NAME_LEN: usize = 253;

/// Parses the QNAME of a DNS query message.
///
/// Returns the lowercase domain name without the trailing root dot, or `None`
/// when the payload is not a DNS query, uses label compression, or is
/// truncated/malformed.
pub fn parse_query_name(payload: &[u8]) -> Option<String> {
    if payload.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([payload[2], payload[3]]);
    if flags & 0x8000 != 0 {
        // QR = 1: a response, not a query.
        return None;
    }
    let qdcount = u16::from_be_bytes([payload[4], payload[5]]);
    if qdcount == 0 {
        return None;
    }

    let mut pos = 12usize;
    let mut labels: Vec<&[u8]> = Vec::new();
    let mut name_len = 0usize;
    loop {
        let len_byte = *payload.get(pos)?;
        if len_byte == 0 {
            pos += 1;
            break;
        }
        if len_byte & 0xC0 == 0xC0 {
            // Label compression pointer: never valid in a query; ignore.
            return None;
        }
        let len = len_byte as usize;
        if len > 63 {
            return None;
        }
        pos += 1;
        let end = pos.checked_add(len)?;
        let label = payload.get(pos..end)?;
        if !label
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return None;
        }
        name_len += len + usize::from(!labels.is_empty());
        if name_len > MAX_NAME_LEN {
            return None;
        }
        labels.push(label);
        pos = end;
    }

    // QTYPE + QCLASS must be fully present.
    if pos.checked_add(4)? > payload.len() {
        return None;
    }
    if labels.is_empty() {
        return None;
    }
    let mut name = String::with_capacity(name_len);
    for (i, label) in labels.iter().enumerate() {
        if i > 0 {
            name.push('.');
        }
        name.push_str(std::str::from_utf8(label).ok()?);
    }
    Some(name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query_with_name_labels(labels: &[&str], qtype: u16) -> Vec<u8> {
        let mut msg = vec![0u8; 12];
        msg[0] = 0x12;
        msg[1] = 0x34;
        // Standard query, recursion desired.
        msg[2] = 0x01;
        msg[3] = 0x00;
        // QDCOUNT = 1.
        msg[5] = 1;
        for label in labels {
            msg.push(label.len() as u8);
            msg.extend_from_slice(label.as_bytes());
        }
        msg.push(0);
        msg.extend_from_slice(&qtype.to_be_bytes());
        msg.extend_from_slice(&1u16.to_be_bytes()); // QCLASS IN
        msg
    }

    fn query(name: &str, qtype: u16) -> Vec<u8> {
        let labels: Vec<&str> = name.split('.').collect();
        query_with_name_labels(&labels, qtype)
    }

    #[test]
    fn parses_a_valid_a_query_and_lowercases() {
        let payload = query("Example.COM", 1);
        assert_eq!(parse_query_name(&payload).as_deref(), Some("example.com"));
    }

    #[test]
    fn parses_multilabel_aaaa_query_with_trailing_edns_bytes() {
        let mut payload = query("api.eu-west-1.example.co.uk", 28);
        payload.extend_from_slice(&[0, 0, 41, 0x10, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_query_name(&payload).as_deref(),
            Some("api.eu-west-1.example.co.uk")
        );
    }

    #[test]
    fn parses_underscore_service_labels() {
        let payload = query("_sip._tcp.example.com", 33);
        assert_eq!(
            parse_query_name(&payload).as_deref(),
            Some("_sip._tcp.example.com")
        );
    }

    #[test]
    fn rejects_response_messages() {
        let mut payload = query("example.com", 1);
        payload[2] |= 0x80; // QR = response
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_compression_pointer_in_qname() {
        let mut payload = vec![0u8; 12];
        payload[5] = 1;
        payload.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01]);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_compression_pointer_after_a_label() {
        let mut payload = vec![0u8; 12];
        payload[5] = 1;
        payload.push(3);
        payload.extend_from_slice(b"www");
        payload.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01]);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_truncated_header() {
        let payload = query("example.com", 1);
        for len in 0..12 {
            assert_eq!(parse_query_name(&payload[..len]), None);
        }
    }

    #[test]
    fn rejects_truncated_label() {
        let payload = query("example.com", 1);
        // Cut inside the first label.
        assert_eq!(parse_query_name(&payload[..14]), None);
        // Cut right where the next label length byte should be.
        assert_eq!(parse_query_name(&payload[..12]), None);
    }

    #[test]
    fn rejects_missing_qtype_or_qclass() {
        let payload = query("example.com", 1);
        let total = payload.len();
        for cut in 1..=4 {
            assert_eq!(parse_query_name(&payload[..total - cut]), None);
        }
    }

    #[test]
    fn rejects_zero_questions() {
        let mut payload = query("example.com", 1);
        payload[4] = 0;
        payload[5] = 0;
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_root_only_name() {
        let payload = query_with_name_labels(&[], 1);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_label_longer_than_63_bytes() {
        let long = "a".repeat(64);
        let payload = query_with_name_labels(&[&long], 1);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_invalid_characters_in_label() {
        let payload = query_with_name_labels(&["exa mple"], 1);
        assert_eq!(parse_query_name(&payload), None);
        let payload = query_with_name_labels(&["exa\u{7f}mple"], 1);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn rejects_name_longer_than_253_characters() {
        let labels: Vec<String> = (0..4).map(|_| "a".repeat(63)).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let payload = query_with_name_labels(&refs, 1);
        assert_eq!(parse_query_name(&payload), None);
    }

    #[test]
    fn accepts_name_at_the_253_character_limit() {
        // 63 + 1 + 63 + 1 + 63 + 1 + 61 = 253
        let labels = vec!["a".repeat(63), "b".repeat(63), "c".repeat(63), "d".repeat(61)];
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let payload = query_with_name_labels(&refs, 1);
        let parsed = parse_query_name(&payload).expect("253-char name is valid");
        assert_eq!(parsed.len(), 253);
    }
}
