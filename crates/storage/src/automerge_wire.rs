use automerge::ChangeHash;
use sha2::{Digest, Sha256};

pub(crate) const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];
pub(crate) const CHANGE_CHUNK_TYPE: u8 = 1;

pub(crate) fn has_change_header(bytes: &[u8]) -> bool {
    bytes.len() > 8 && bytes[0..4] == AUTOMERGE_MAGIC && bytes[8] == CHANGE_CHUNK_TYPE
}

pub(crate) fn has_matching_change_checksum(bytes: &[u8], expected_hash: &[u8]) -> bool {
    has_change_header(bytes) && expected_hash.len() >= 4 && bytes[4..8] == expected_hash[..4]
}

pub(crate) fn raw_change_sha256_matches(bytes: &[u8], expected_hash: &[u8]) -> bool {
    bytes.len() > 8 && Sha256::digest(&bytes[8..]).as_slice() == expected_hash
}

fn read_uleb128(input: &mut &[u8]) -> Option<usize> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    loop {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        if shift >= 64 {
            return None;
        }
        let low = u64::from(byte & 0x7f);
        if shift == 63 && low > 1 {
            return None;
        }
        value |= low << shift;
        if byte & 0x80 == 0 {
            return usize::try_from(value).ok();
        }
        shift += 7;
    }
}

pub(crate) fn parse_change_deps_prefix(prefix: &[u8]) -> Option<Vec<ChangeHash>> {
    if prefix.len() < 10 || !has_change_header(prefix) {
        return None;
    }
    let mut rest = &prefix[9..];
    let _chunk_len = read_uleb128(&mut rest)?;
    let num_deps = read_uleb128(&mut rest)?;
    let needed = num_deps.checked_mul(32)?;
    if rest.len() < needed {
        return None;
    }
    let mut deps = Vec::with_capacity(num_deps);
    for chunk in rest[..needed].as_chunks::<32>().0 {
        deps.push(ChangeHash(*chunk));
    }
    Some(deps)
}
