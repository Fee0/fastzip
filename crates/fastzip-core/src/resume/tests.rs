use std::io::Write;

use super::*;
use crate::buffers::BufferPool;
use crate::codec::DefaultStreamDecoder;
use crate::codec::{StreamDecoder, StreamRest};
use crate::test_support::{random_bytes, words_in_random_order};

struct InMemory(Vec<u8>);

impl CompressedStream for InMemory {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read<'b>(&'b self, at: u64, len: usize, _: &'b mut Vec<u8>) -> Result<&'b [u8], Error> {
        Ok(&self.0[at as usize..at as usize + len])
    }
}

const LIMITS: PieceLimits = PieceLimits {
    expected_output: 1 << 16,
    longest_output: 64 << 20,
};

fn deflated(content: &[u8]) -> InMemory {
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive
        .start_file("f", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(content).unwrap();
    let bytes = archive.finish().unwrap().into_inner();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut archive.by_index_raw(0).unwrap(), &mut raw).unwrap();
    InMemory(raw)
}

fn decode_in_pieces(stream: &InMemory, compressed_piece_len: u64) -> (Vec<u8>, usize) {
    let starts = PieceStarts::new(stream.len(), compressed_piece_len);
    let buffers = BufferPool::default();
    let mut filler = Filler::new();
    let mut content = Vec::new();
    let mut history = Vec::new();
    let mut piece_count = 0;
    let mut next = 0;
    loop {
        let piece =
            decode_piece::<DefaultStreamDecoder>(stream, &starts, next, LIMITS, &buffers).unwrap();
        piece_count += 1;
        let end = piece.end;
        let following_history = piece.history_after(&history);
        let finished = piece.fill_in(&history, &mut filler);
        content.extend_from_slice(&finished.output[finished.content]);
        history = following_history;
        match end {
            PieceEnd::AtPiece(later, _) => next = later,
            PieceEnd::AtStreamEnd => return (content, piece_count),
        }
    }
}

#[test]
fn pieces_with_unknown_history_add_up_to_the_original() {
    let content = words_in_random_order(3 << 20);
    let stream = deflated(&content);
    for compressed_piece_len in [100_000, 131_072, 400_001] {
        let (decoded, piece_count) = decode_in_pieces(&stream, compressed_piece_len);
        assert!(decoded == content, "{compressed_piece_len}");
        assert!(piece_count > 2, "{piece_count} pieces");
    }
}

#[test]
fn a_piece_far_from_the_next_block_header_is_given_up_early() {
    let mut content = random_bytes(500_000);
    content.extend(words_in_random_order(1 << 20));
    let stream = deflated(&content);
    let starts = PieceStarts::new(stream.len(), 70_000);
    let buffers = BufferPool::default();
    let first = decode_piece::<DefaultStreamDecoder>(&stream, &starts, 0, LIMITS, &buffers);
    assert!(first.is_none());
}

#[test]
fn only_streams_with_block_headers_throughout_are_recognised() {
    let text = deflated(&words_in_random_order(8 << 20));
    assert!(has_block_headers_throughout(&text));
    assert!(!has_block_headers_throughout(&InMemory(random_bytes(
        4 << 20
    ))));
}

#[test]
fn places_inside_a_block_are_not_taken_for_its_border() {
    let content = words_in_random_order(1 << 20);
    let stream = deflated(&content);
    let starts = PieceStarts::new(stream.len(), 100_000);
    let border = starts.of(1, &stream).unwrap();
    let mut output = vec![0; content.len() + BlockBorder::LONGEST_TEST_OUTPUT];
    let mut accepted = Vec::new();
    let mut decoder = DefaultStreamDecoder::new();
    let (mut fed, mut filled) = (0, 0);
    for offset in 0..2_000 {
        let place = BitPosition(border.0 - 1_000 + offset);
        let input = &stream.0[fed..place.byte() as usize];
        filled += decoder
            .decode(input, StreamRest::MoreFollows, &mut output)
            .unwrap()
            .produced;
        fed += input.len();
        let test = BlockBorder::at(&stream, place).unwrap();
        if test.is_where(&decoder, &mut output, filled) {
            accepted.push(place);
        }
    }
    assert_eq!(accepted, [border]);
}

#[test]
fn a_piece_with_more_output_than_allowed_is_given_up_and_leaves_no_large_buffer() {
    let mut content = words_in_random_order(300_000);
    content.extend(vec![b'x'; 40 << 20]);
    let stream = deflated(&content);
    let limits = PieceLimits {
        expected_output: 1 << 16,
        longest_output: 1 << 20,
    };
    let starts = PieceStarts::new(stream.len(), stream.len());
    let buffers = BufferPool::default();
    let piece = decode_piece::<DefaultStreamDecoder>(&stream, &starts, 0, limits, &buffers);
    assert!(piece.is_none());
    let longest_allowed = HISTORY_LEN + (1 << 20) + BlockBorder::LONGEST_TEST_OUTPUT;
    assert!(buffers.take_with_old_content().len() <= longest_allowed);
}
