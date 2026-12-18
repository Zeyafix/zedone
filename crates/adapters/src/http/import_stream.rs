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
