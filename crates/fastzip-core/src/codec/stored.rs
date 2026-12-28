use super::BlockPosition;

const LARGEST_STORED_PART: usize = u16::MAX as usize;
const STORED_HEADER_LEN: usize = 5;
const FINAL_PART: u8 = 1;
const INNER_PART: u8 = 0;

pub(super) fn stored_len(input_len: usize) -> usize {
    input_len + input_len.div_ceil(LARGEST_STORED_PART).max(1) * STORED_HEADER_LEN
}

pub(crate) fn put_stored_block(input: &[u8], position: BlockPosition, out: &mut Vec<u8>) {
    let final_part = match position {
        BlockPosition::Inner => INNER_PART,
        BlockPosition::Last => FINAL_PART,
    };
    out.reserve(stored_len(input.len()));
    if input.is_empty() {
        put_part(&[], final_part, out);
        return;
    }
    let mut parts = input.chunks(LARGEST_STORED_PART).peekable();
    while let Some(part) = parts.next() {
        let kind = if parts.peek().is_none() {
            final_part
        } else {
            INNER_PART
        };
        put_part(part, kind, out);
    }
}

fn put_part(part: &[u8], kind: u8, out: &mut Vec<u8>) {
    let len = part.len() as u16;
    out.push(kind);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(part);
}
