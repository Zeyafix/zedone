use axum::body::{Body, Bytes};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use zedone_core::{
    error::ErrorCode,
    replay::CommandId,
    snapshots::{ImportSpace, MAX_ARCHIVE_BYTES},
    wire::decode_request,
};

const MAX_ENVELOPE_BYTES: usize = crate::MAX_REQUEST_BYTES;
const INITIAL_ARCHIVE_CAP: usize = 1024 * 1024;

const HEX_NIBBLES: [u8; 256] = {
    let mut table = [u8::MAX; 256];
    let digits = b"0123456789abcdef";
    let mut i = 0;
    while i < digits.len() {
        table[digits[i] as usize] = i as u8;
        i += 1;
    }
    table
};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

pub(super) enum StreamedImportBody {
    Extracted {
        id: CommandId,
        raw: Vec<u8>,
        hex_digest: [u8; 32],
    },
    RawBody(Bytes),
    InvalidPayload,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanState {
    Normal,
    InString,
    InStringEscape,
    InKey,
    InKeyEscape,
    AfterKey,
    AfterColon,
    InArchive,
    InInvalidArchiveEscape,
    Fallback,
}

struct StreamParser {
    limit: usize,
    total_bytes: usize,
    state: ScanState,
    depth: usize,
    in_parameters: bool,
    expect_key: bool,
    key_buf: Vec<u8>,
    key_overflow: bool,
    last_key_parameters: bool,
    last_key_archive: bool,
    extracted: bool,
    archive_hex_invalid: bool,
    archive_hex_len: usize,
    pending_hi: Option<u8>,
    hex_hasher: Sha256,
    raw: Vec<u8>,
    envelope: Vec<u8>,
}

impl StreamParser {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            total_bytes: 0,
            state: ScanState::Normal,
            depth: 0,
            in_parameters: false,
            expect_key: false,
            key_buf: Vec::with_capacity(32),
            key_overflow: false,
            last_key_parameters: false,
            last_key_archive: false,
            extracted: false,
            archive_hex_invalid: false,
            archive_hex_len: 0,
            pending_hi: None,
            hex_hasher: Sha256::new(),
            raw: Vec::new(),
            envelope: Vec::with_capacity(256),
        }
    }

    fn switch_to_fallback_from_archive(&mut self, tail: &[u8]) {
        self.envelope.reserve(self.raw.len() * 2 + tail.len() + 2);
        for &byte in &self.raw {
            self.envelope.push(HEX_DIGITS[(byte >> 4) as usize]);
            self.envelope.push(HEX_DIGITS[(byte & 0x0f) as usize]);
        }
        if let Some(hi) = self.pending_hi.take() {
            self.envelope.push(HEX_DIGITS[hi as usize]);
        }
        self.raw.clear();
        self.raw.shrink_to_fit();
        self.extracted = false;
        self.archive_hex_invalid = false;
        self.state = ScanState::Fallback;
        self.envelope.extend_from_slice(tail);
    }

    fn consume_archive_chunk(&mut self, rest: &[u8]) -> Option<(usize, u8)> {
        if self.archive_hex_invalid {
            for (offset, &b) in rest.iter().enumerate() {
                if b == b'"' || b == b'\\' {
                    return Some((offset, b));
                }
            }
            return None;
        }

        let mut idx = 0usize;
        if let Some(hi) = self.pending_hi {
            if let Some(&b) = rest.first() {
                if b == b'"' || b == b'\\' {
                    return Some((0, b));
                }
                let lo = HEX_NIBBLES[b as usize];
                if lo > 15 {
                    self.pending_hi = None;
                    self.archive_hex_invalid = true;
                    self.raw.clear();
                    self.raw.shrink_to_fit();
                    return self
                        .consume_archive_chunk(&rest[1..])
                        .map(|(o, c)| (o + 1, c));
                }
                let next_len = self.archive_hex_len.saturating_add(1);
                if next_len > MAX_ARCHIVE_BYTES * 2 {
                    self.pending_hi = None;
                    self.archive_hex_invalid = true;
                    self.raw.clear();
                    self.raw.shrink_to_fit();
                    return self
                        .consume_archive_chunk(&rest[1..])
                        .map(|(o, c)| (o + 1, c));
                }
                self.archive_hex_len = next_len;
                self.pending_hi = None;
                self.raw.push((hi << 4) | lo);
                idx = 1;
            } else {
                return None;
            }
        }

        let start_pairs = idx;
        let tail = &rest[start_pairs..];
        let max_pairs = (MAX_ARCHIVE_BYTES * 2).saturating_sub(self.archive_hex_len) / 2;
        let pairs_slice = tail.as_chunks::<2>().0;
        let to_decode = pairs_slice.len().min(max_pairs);
        self.raw.reserve(to_decode);
        let mut decoded_pairs = 0usize;
        let mut stop: Option<(usize, u8)> = None;
        let mut hit_invalid_at: Option<usize> = None;

        for (pair_idx, pair) in pairs_slice[..to_decode].iter().enumerate() {
            let hi = HEX_NIBBLES[pair[0] as usize];
            let lo = HEX_NIBBLES[pair[1] as usize];
            if hi | lo > 15 {
                if hi > 15 {
                    let byte_pos = start_pairs + pair_idx * 2;
                    if pair[0] == b'"' || pair[0] == b'\\' {
                        stop = Some((byte_pos, pair[0]));
                    } else {
                        hit_invalid_at = Some(byte_pos);
                    }
                } else {
                    let byte_pos = start_pairs + pair_idx * 2 + 1;
                    self.pending_hi = Some(hi);
                    if pair[1] == b'"' || pair[1] == b'\\' {
                        self.hex_hasher.update(&rest[..byte_pos]);
                        self.archive_hex_len =
                            self.archive_hex_len.saturating_add(pair_idx * 2 + 1);
                        return Some((byte_pos, pair[1]));
                    } else {
                        hit_invalid_at = Some(byte_pos);
                    }
                }
                break;
            }
            self.raw.push((hi << 4) | lo);
            decoded_pairs = pair_idx + 1;
        }

        let consumed_end = start_pairs + decoded_pairs * 2;
        if let Some((pos, ch)) = stop {
            if pos > 0 {
                self.hex_hasher.update(&rest[..pos]);
            }
            self.archive_hex_len = self.archive_hex_len.saturating_add(decoded_pairs * 2);
            return Some((pos, ch));
        }
        if let Some(inv_pos) = hit_invalid_at {
            self.pending_hi = None;
            self.archive_hex_invalid = true;
            self.raw.clear();
            self.raw.shrink_to_fit();
            return self
                .consume_archive_chunk(&rest[inv_pos + 1..])
                .map(|(o, c)| (inv_pos + 1 + o, c));
        }

        self.archive_hex_len = self.archive_hex_len.saturating_add(decoded_pairs * 2);
        if consumed_end < rest.len() {
            let rem = &rest[consumed_end..];
            if to_decode < pairs_slice.len() {
                if rem[0] == b'"' || rem[0] == b'\\' {
                    self.hex_hasher.update(&rest[..consumed_end]);
                    return Some((consumed_end, rem[0]));
                }
                self.archive_hex_invalid = true;
                self.raw.clear();
                self.raw.shrink_to_fit();
                return self
                    .consume_archive_chunk(&rem[1..])
                    .map(|(o, c)| (consumed_end + 1 + o, c));
            }
            let last = rem[0];
            if last == b'"' || last == b'\\' {
                if consumed_end > 0 {
                    self.hex_hasher.update(&rest[..consumed_end]);
                }
                return Some((consumed_end, last));
            }
            let hi = HEX_NIBBLES[last as usize];
            if hi > 15 || self.archive_hex_len >= MAX_ARCHIVE_BYTES * 2 {
                self.archive_hex_invalid = true;
                self.raw.clear();
                self.raw.shrink_to_fit();
                return None;
            }
            self.pending_hi = Some(hi);
            self.archive_hex_len = self.archive_hex_len.saturating_add(1);
            self.hex_hasher.update(rest);
            return None;
        }
        if !rest.is_empty() {
            self.hex_hasher.update(rest);
        }
        None
    }

    fn feed(&mut self, chunk: &[u8]) -> Result<(), ErrorCode> {
        self.total_bytes = self
            .total_bytes
            .checked_add(chunk.len())
            .ok_or(ErrorCode::InvalidRequest)?;
        if self.total_bytes > self.limit {
            return Err(ErrorCode::InvalidRequest);
        }
        if self.state == ScanState::Fallback {
            self.envelope.extend_from_slice(chunk);
            return Ok(());
        }

        let mut i = 0;
        while i < chunk.len() {
            if self.state == ScanState::InInvalidArchiveEscape {
                self.state = ScanState::InArchive;
                i += 1;
                continue;
            }
            if self.state == ScanState::InArchive {
                let rest = &chunk[i..];
                match self.consume_archive_chunk(rest) {
                    Some((offset, b'"')) => {
                        if self.pending_hi.is_some() {
                            self.archive_hex_invalid = true;
                            self.raw.clear();
                            self.raw.shrink_to_fit();
                            self.pending_hi = None;
                        }
                        self.envelope.push(b'"');
                        self.state = ScanState::Normal;
                        self.expect_key = false;
                        self.last_key_archive = false;
                        i += offset + 1;
                        continue;
                    }
                    Some((offset, b'\\')) => {
                        if self.archive_hex_invalid {
                            self.state = ScanState::InInvalidArchiveEscape;
                            i += offset + 1;
                            continue;
                        }
                        self.switch_to_fallback_from_archive(&rest[offset..]);
                        return Ok(());
                    }
                    None => return Ok(()),
                    Some(_) => unreachable!(),
                }
            }

            if self.envelope.len() >= MAX_ENVELOPE_BYTES {
                if self.extracted {
                    self.archive_hex_invalid = true;
                    self.raw.clear();
                    self.raw.shrink_to_fit();
                    return Ok(());
                }
                self.state = ScanState::Fallback;
                self.envelope.extend_from_slice(&chunk[i..]);
                return Ok(());
            }

            let b = chunk[i];
            self.envelope.push(b);
            i += 1;

            match self.state {
                ScanState::Normal => match b {
                    b'{' => {
                        self.depth += 1;
                        self.expect_key = true;
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                    }
                    b'}' => {
                        if self.depth == 2 && self.in_parameters {
                            self.in_parameters = false;
                        }
                        self.depth = self.depth.saturating_sub(1);
                        self.expect_key = false;
                    }
                    b'[' => {
                        self.depth += 1;
                        self.expect_key = false;
                    }
                    b']' => {
                        self.depth = self.depth.saturating_sub(1);
                        self.expect_key = false;
                    }
                    b',' => {
                        self.expect_key =
                            self.depth == 1 || (self.depth == 2 && self.in_parameters);
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                    }
                    b'"' => {
                        if self.expect_key
                            && (self.depth == 1 || (self.depth == 2 && self.in_parameters))
                        {
                            self.key_buf.clear();
                            self.key_overflow = false;
                            self.state = ScanState::InKey;
                        } else {
                            self.state = ScanState::InString;
                        }
                    }
                    b' ' | b'\t' | b'\r' | b'\n' => {}
                    _ => {
                        self.expect_key = false;
                    }
                },
                ScanState::InString => match b {
                    b'"' => self.state = ScanState::Normal,
                    b'\\' => self.state = ScanState::InStringEscape,
                    _ => {}
                },
                ScanState::InStringEscape => {
                    self.state = ScanState::InString;
                }
                ScanState::InKey => match b {
                    b'"' => {
                        self.last_key_parameters =
                            self.depth == 1 && !self.key_overflow && self.key_buf == b"parameters";
                        self.last_key_archive = self.depth == 2
                            && self.in_parameters
                            && !self.extracted
                            && !self.key_overflow
                            && self.key_buf == b"archive";
                        self.expect_key = false;
                        self.state = ScanState::AfterKey;
                    }
                    b'\\' => {
                        self.key_overflow = true;
                        self.state = ScanState::InKeyEscape;
                    }
                    _ => {
                        if self.key_buf.len() < 16 {
                            self.key_buf.push(b);
                        } else {
                            self.key_overflow = true;
                        }
                    }
                },
                ScanState::InKeyEscape => {
                    self.state = ScanState::InKey;
                }
                ScanState::AfterKey => match b {
                    b':' => self.state = ScanState::AfterColon,
                    b' ' | b'\t' | b'\r' | b'\n' => {}
                    _ => {
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                        self.state = ScanState::Normal;
                    }
                },
                ScanState::AfterColon => match b {
                    b' ' | b'\t' | b'\r' | b'\n' => {}
                    b'{' => {
                        if self.last_key_parameters && self.depth == 1 {
                            self.in_parameters = true;
                        }
                        self.depth += 1;
                        self.expect_key = true;
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                        self.state = ScanState::Normal;
                    }
                    b'"' => {
                        if self.last_key_archive {
                            self.extracted = true;
                            self.raw.reserve(INITIAL_ARCHIVE_CAP);
                            self.state = ScanState::InArchive;
                        } else {
                            self.last_key_parameters = false;
                            self.last_key_archive = false;
                            self.state = ScanState::InString;
                        }
                    }
                    b'[' => {
                        self.depth += 1;
                        self.expect_key = false;
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                        self.state = ScanState::Normal;
                    }
                    b'}' => {
                        if self.depth == 2 && self.in_parameters {
                            self.in_parameters = false;
                        }
                        self.depth = self.depth.saturating_sub(1);
                        self.expect_key = false;
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                        self.state = ScanState::Normal;
                    }
                    _ => {
                        self.last_key_parameters = false;
                        self.last_key_archive = false;
                        self.state = ScanState::Normal;
                    }
                },
                ScanState::InArchive | ScanState::InInvalidArchiveEscape | ScanState::Fallback => {
                    unreachable!()
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<StreamedImportBody, ErrorCode> {
        if !self.extracted || self.state == ScanState::Fallback {
            return Ok(StreamedImportBody::RawBody(Bytes::from(self.envelope)));
        }
        if matches!(
            self.state,
            ScanState::InArchive | ScanState::InInvalidArchiveEscape
        ) || self.archive_hex_invalid
            || self.raw.is_empty()
        {
            return Ok(StreamedImportBody::InvalidPayload);
        }
        let Ok(request) = decode_request::<ImportSpace>(&self.envelope) else {
            return Ok(StreamedImportBody::InvalidPayload);
        };
        if request.parameters.archive.is_none() || request.parameters.upload.is_some() {
            return Ok(StreamedImportBody::InvalidPayload);
        }
        let hex_digest: [u8; 32] = self.hex_hasher.finalize().into();
        Ok(StreamedImportBody::Extracted {
            id: request.id,
            raw: self.raw,
            hex_digest,
        })
    }
}

pub(super) async fn read_import_body(
    mut body: Body,
    limit: usize,
) -> Result<StreamedImportBody, ErrorCode> {
    let mut parser = StreamParser::new(limit);
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| ErrorCode::InvalidRequest)?;
        if let Ok(data) = frame.into_data()
            && !data.is_empty()
        {
            parser.feed(&data)?;
        }
    }
    parser.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zedone_core::command::Command;

    fn envelope_with_archive(id: u8, archive_literal: &str) -> Vec<u8> {
        let id_list = vec![id.to_string(); 16].join(",");
        format!(
            r#"{{"id":[{id_list}],"operation":"{}","parameters":{{"archive":"{archive_literal}"}}}}"#,
            ImportSpace::NAME
        )
        .into_bytes()
    }

    #[test]
    fn streams_multi_chunk_hex_across_odd_nibble_boundary_with_exact_digest() {
        let hex = "0123456789abcdefdeadbeef";
        let payload = envelope_with_archive(7, hex);
        let mut parser = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        for chunk in payload.chunks(3) {
            parser.feed(chunk).unwrap();
        }
        let StreamedImportBody::Extracted {
            id,
            raw,
            hex_digest,
        } = parser.finish().unwrap()
        else {
            panic!("expected streamed extraction");
        };
        assert_eq!(id, [7; 16]);
        assert_eq!(
            raw,
            vec![
                0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xde, 0xad, 0xbe, 0xef
            ]
        );
        assert_eq!(hex_digest, Sha256::digest(hex.as_bytes()).as_slice());
    }

    #[test]
    fn mid_archive_unicode_escape_reencodes_raw_and_pending_hi_for_fallback() {
        let payload = envelope_with_archive(9, r"deadbe\u0065\u0066");
        let split_at = payload
            .windows(2)
            .position(|window| window == br"\u")
            .unwrap();
        let mut parser = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        parser.feed(&payload[..split_at - 1]).unwrap();
        assert_eq!(parser.raw, vec![0xde, 0xad]);
        assert_eq!(parser.pending_hi, Some(0x0b));
        parser.feed(&payload[split_at - 1..split_at]).unwrap();
        assert_eq!(parser.raw, vec![0xde, 0xad, 0xbe]);
        assert_eq!(parser.pending_hi, None);
        parser.feed(&payload[split_at..]).unwrap();
        let StreamedImportBody::RawBody(body) = parser.finish().unwrap() else {
            panic!("expected fallback raw body");
        };
        assert_eq!(body.as_ref(), payload.as_slice());
        let decoded = decode_request::<ImportSpace>(&body).unwrap();
        assert_eq!(decoded.id, [9; 16]);
        assert_eq!(decoded.parameters.archive.as_deref(), Some("deadbeef"));

        let odd_payload = envelope_with_archive(11, r"deadb\u0065ef");
        let odd_split = odd_payload
            .windows(2)
            .position(|window| window == br"\u")
            .unwrap();
        let mut odd_parser = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        odd_parser.feed(&odd_payload[..odd_split]).unwrap();
        assert_eq!(odd_parser.raw, vec![0xde, 0xad]);
        assert_eq!(odd_parser.pending_hi, Some(0x0b));
        odd_parser.feed(&odd_payload[odd_split..]).unwrap();
        let StreamedImportBody::RawBody(odd_body) = odd_parser.finish().unwrap() else {
            panic!("expected odd-nibble fallback raw body");
        };
        assert_eq!(odd_body.as_ref(), odd_payload.as_slice());
        let decoded = decode_request::<ImportSpace>(&odd_body).unwrap();
        assert_eq!(decoded.id, [11; 16]);
        assert_eq!(decoded.parameters.archive.as_deref(), Some("deadbeef"));
    }

    #[test]
    fn enforces_max_envelope_bytes_before_and_after_archive_extraction() {
        let padding = " ".repeat(MAX_ENVELOPE_BYTES + 16);
        let before = format!(
            r#"{{"id":[{}],"operation":"{}","parameters":{{{padding}"archive":"deadbeef"}}}}"#,
            vec!["1"; 16].join(","),
            ImportSpace::NAME
        );
        let mut parser = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        parser.feed(before.as_bytes()).unwrap();
        let StreamedImportBody::RawBody(raw) = parser.finish().unwrap() else {
            panic!("oversized prefix envelope should fall back to raw body");
        };
        assert_eq!(raw.as_ref(), before.as_bytes());

        let after = format!(
            r#"{{"id":[{}],"operation":"{}","parameters":{{"archive":"deadbeef"{padding}}}}}"#,
            vec!["2"; 16].join(","),
            ImportSpace::NAME
        );
        let mut after_parser = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        after_parser.feed(after.as_bytes()).unwrap();
        assert!(matches!(
            after_parser.finish().unwrap(),
            StreamedImportBody::InvalidPayload
        ));
    }

    #[test]
    fn enforces_max_archive_bytes_boundary_and_total_body_limit() {
        let mut exact = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        exact.feed(br#"{"id":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"operation":"space.import","parameters":{"archive":""#).unwrap();
        exact.archive_hex_len = MAX_ARCHIVE_BYTES * 2 - 2;
        exact.feed(br#"ab"}}"#).unwrap();
        let StreamedImportBody::Extracted { raw, .. } = exact.finish().unwrap() else {
            panic!("exact MAX_ARCHIVE_BYTES * 2 boundary should extract");
        };
        assert_eq!(raw, vec![0xab]);

        let mut overflow_pair = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        overflow_pair.feed(br#"{"id":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"operation":"space.import","parameters":{"archive":""#).unwrap();
        overflow_pair.archive_hex_len = MAX_ARCHIVE_BYTES * 2 - 2;
        overflow_pair.feed(br#"abcd"}}"#).unwrap();
        assert!(matches!(
            overflow_pair.finish().unwrap(),
            StreamedImportBody::InvalidPayload
        ));

        let mut overflow_pending = StreamParser::new(crate::request_limit(ImportSpace::NAME));
        overflow_pending.feed(br#"{"id":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"operation":"space.import","parameters":{"archive":"a"#).unwrap();
        assert_eq!(overflow_pending.pending_hi, Some(0x0a));
        overflow_pending.archive_hex_len = MAX_ARCHIVE_BYTES * 2;
        overflow_pending.feed(br#"b"}}"#).unwrap();
        assert!(matches!(
            overflow_pending.finish().unwrap(),
            StreamedImportBody::InvalidPayload
        ));

        let mut bounded = StreamParser::new(16);
        assert_eq!(
            bounded.feed(&[b' '; 17]).unwrap_err(),
            ErrorCode::InvalidRequest
        );
    }
}
