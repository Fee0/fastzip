use std::ops::Range;
use std::sync::Arc;

use super::plan::SelectedFile;
use super::target::{LargeOutput, UnfinishedFile};
use super::worker::Shared;
use super::write_order::{LeftMemory, Place, Turn, WritingTurn};
use crate::Error;
use crate::checksum::Crc32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IsPiece {
    Yes,
    No,
}

pub(super) struct FinishedBlock {
    pub(super) bytes: Vec<u8>,
    pub(super) content: Range<usize>,
    pub(super) checksum: Crc32,
    pub(super) is_piece: IsPiece,
}

pub(super) enum BlockContent<'b> {
    Borrowed(&'b [u8], Crc32),
    Owned(FinishedBlock),
}

impl BlockContent<'_> {
    fn left_memory(&self) -> LeftMemory {
        match self {
            Self::Owned(block) if block.is_piece == IsPiece::Yes => LeftMemory::LimitedElsewhere,
            _ => LeftMemory::LimitedHere,
        }
    }

    fn into_finished(self, shared: &Shared<'_, '_>) -> FinishedBlock {
        match self {
            Self::Borrowed(content, checksum) => FinishedBlock {
                bytes: shared.buffer_with(content),
                content: 0..content.len(),
                checksum,
                is_piece: IsPiece::No,
            },
            Self::Owned(block) => block,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct LargeFileWriting<'s, 'r, 'c> {
    pub(super) shared: &'s Shared<'r, 'c>,
    pub(super) large_file: usize,
}

impl<'s, 'r> LargeFileWriting<'s, 'r, '_> {
    fn file(self) -> &'r SelectedFile<'r> {
        self.shared.large_file(self.large_file)
    }

    fn output(self) -> &'r LargeOutput {
        &self.shared.plan.large_files[self.large_file].output
    }

    fn open(self) -> Result<Option<Arc<UnfinishedFile>>, Error> {
        self.output().open(self.file(), self.shared.target)
    }

    pub(super) fn place_for(self, part: Range<u64>) -> Place<'r, FinishedBlock> {
        self.output().block_order.place_for(part)
    }

    pub(super) fn place_if_in_order(self, part: Range<u64>) -> Option<Place<'r, FinishedBlock>> {
        let is_in_order = self.shared.plan.file_written_in_order == Some(self.large_file);
        is_in_order.then(|| self.place_for(part))
    }

    pub(super) fn write_part(
        self,
        offset: u64,
        content: &[u8],
        checksum: Crc32,
    ) -> Result<(), Error> {
        let opened = self.open()?;
        if let Some(file) = &opened {
            file.write_at(content, offset)?;
        }
        let file = self.file();
        let len = content.len() as u64;
        let part = offset..offset + len;
        if let Some(outcome) = self.output().part_done(file, opened, part, checksum)? {
            self.shared.summary().count(outcome, file.entry);
        }
        self.shared.progress.advance(len, file.entry.name());
        Ok(())
    }

    pub(super) fn write_block(
        self,
        place: Option<Place<'_, FinishedBlock>>,
        offset: u64,
        content: &[u8],
        checksum: Crc32,
    ) -> Result<(), Error> {
        match place {
            Some(place) => self.write_in_order(place, BlockContent::Borrowed(content, checksum)),
            None => self.write_part(offset, content, checksum),
        }
    }

    pub(super) fn write_in_order(
        self,
        place: Place<'_, FinishedBlock>,
        content: BlockContent<'_>,
    ) -> Result<(), Error> {
        let part = place.part();
        let is_written_to_disk = self.open()?.is_some();
        if !is_written_to_disk {
            place.nothing_to_write();
            return self.write_content(part.start, content);
        }
        let turn = match place.turn(content.left_memory()) {
            Turn::NeverBecauseAnEarlierPartFailed => None,
            Turn::Now(turn) => {
                self.write_content(part.start, content)?;
                turn.written_up_to(part.end);
                Some(turn)
            }
            Turn::Later(room) => room.leave(content.into_finished(self.shared)),
        };
        let mut next = turn.and_then(WritingTurn::next_left_part);
        while let Some((turn, part, block)) = next {
            self.write_content(part.start, BlockContent::Owned(block))?;
            turn.written_up_to(part.end);
            next = turn.next_left_part();
        }
        Ok(())
    }

    fn write_content(self, offset: u64, content: BlockContent<'_>) -> Result<(), Error> {
        match content {
            BlockContent::Borrowed(content, checksum) => self.write_part(offset, content, checksum),
            BlockContent::Owned(block) => {
                let content = &block.bytes[block.content.clone()];
                self.write_part(offset, content, block.checksum)?;
                self.shared.finish_block(block);
                Ok(())
            }
        }
    }
}
