use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use crate::{Input, Threads};

pub(crate) type Files = BTreeMap<String, Vec<u8>>;

pub(crate) const MIB: usize = 1 << 20;

pub(crate) fn threads(count: usize) -> Threads {
    Threads::Exactly(NonZeroUsize::new(count).unwrap())
}

pub(crate) fn named_files<'n>(files: impl IntoIterator<Item = (&'n str, Vec<u8>)>) -> Files {
    files
        .into_iter()
        .map(|(name, content)| (name.to_owned(), content))
        .collect()
}

pub(crate) fn inputs_from(files: &Files) -> Vec<Input<'_>> {
    files
        .iter()
        .map(|(name, content)| Input::memory(name.as_str(), content.as_slice()))
        .collect()
}

pub(crate) fn random_bytes(len: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    })
    .take(len)
    .collect()
}

pub(crate) fn repetitive_text(len: usize) -> Vec<u8> {
    let mut text = Vec::with_capacity(len + 64);
    let mut line = 0_u32;
    while text.len() < len {
        line = line.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        text.extend_from_slice(format!("line {} says hello\n", line >> 20).as_bytes());
    }
    text.truncate(len);
    text
}

pub(crate) fn words_in_random_order(len: usize) -> Vec<u8> {
    let vocabulary = random_bytes(4_096);
    let choices = random_bytes(len);
    let mut text = Vec::with_capacity(len + 16);
    for pair in choices.as_chunks::<2>().0 {
        let choice = usize::from(u16::from_le_bytes(*pair));
        let word_len = 2 + choice % 9;
        text.extend(
            vocabulary[choice % 4_000..][..word_len]
                .iter()
                .map(|byte| b'a' + byte % 26),
        );
        text.push(b' ');
        if text.len() >= len {
            break;
        }
    }
    text.truncate(len);
    text
}
