use std::path::{Path, PathBuf};
use std::sync::Arc;

use fastzip_core::{
    CancelToken, CompressSummary, Compressor, Error, ExistingFiles, ExtractSummary,
    ExtractionFolder, Extractor, Input, Level, Timestamps,
};

use crate::failure::Failure;
use crate::job::Monitor;
use crate::listing::{Item, OpenedArchive};

#[derive(Clone, Debug)]
pub struct Extraction {
    pub archive: Arc<OpenedArchive>,
    pub selection: Option<Vec<Item>>,
    pub folder: ExtractionFolder,
    pub existing: ExistingFiles,
}

impl Extraction {
    pub fn first_existing(&self, cancel: &CancelToken) -> Result<Option<PathBuf>, Failure> {
        Ok(self
            .extractor()
            .cancel_with(cancel)
            .first_existing(&self.archive.archive, self.folder.root())?)
    }

    fn extractor<'h>(&self) -> Extractor<'h> {
        let extractor = Extractor::new().existing_files(self.existing);
        match &self.selection {
            Some(items) => extractor.only(items.iter().map(|&item| self.archive.full_name(item))),
            None => extractor,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Compression {
    pub inputs: Vec<PathBuf>,
    pub archive: PathBuf,
    pub level: Level,
    pub excluded: Vec<String>,
    pub existing: ExistingFiles,
}

#[derive(Clone, Debug)]
pub enum Operation {
    Extract(Extraction, Timestamps),
    Test(Arc<OpenedArchive>),
    Compress(Compression),
}

#[derive(Clone, Debug)]
pub enum Ending {
    Extracted {
        summary: ExtractSummary,
        folder: PathBuf,
    },
    Tested(ExtractSummary),
    Compressed {
        summary: CompressSummary,
        archive: PathBuf,
    },
    ExtractionCancelled,
    Cancelled,
    Failed(Failure),
}

impl From<Failure> for Ending {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl Operation {
    pub fn subject(&self) -> &Path {
        match self {
            Self::Extract(extraction, _) => &extraction.archive.path,
            Self::Test(archive) => &archive.path,
            Self::Compress(compression) => &compression.archive,
        }
    }

    pub fn perform(self, monitor: &Monitor, cancel: &CancelToken) -> Ending {
        let when_cancelled = match self {
            Self::Extract(..) => Ending::ExtractionCancelled,
            Self::Test(_) | Self::Compress(_) => Ending::Cancelled,
        };
        match self.run(monitor, cancel) {
            Ok(ending) => ending,
            Err(Error::Cancelled) => when_cancelled,
            Err(error) => Ending::Failed(error.into()),
        }
    }

    fn run(self, monitor: &Monitor, cancel: &CancelToken) -> Result<Ending, Error> {
        match self {
            Self::Extract(extraction, timestamps) => {
                let summary = extraction
                    .extractor()
                    .timestamps(timestamps)
                    .cancel_with(cancel)
                    .on_progress(|event| monitor.record(event))
                    .extract(&extraction.archive.archive, extraction.folder.root())?;
                Ok(Ending::Extracted {
                    summary,
                    folder: extraction.folder.shown().to_path_buf(),
                })
            }
            Self::Test(archive) => Ok(Ending::Tested(
                Extractor::new()
                    .cancel_with(cancel)
                    .on_progress(|event| monitor.record(event))
                    .verify(&archive.archive)?,
            )),
            Self::Compress(compression) => {
                let compressor = Compressor::new()
                    .level(compression.level)
                    .existing_files(compression.existing)
                    .cancel_with(cancel)
                    .on_progress(|event| monitor.record(event));
                let compressor = compression
                    .excluded
                    .into_iter()
                    .fold(compressor, Compressor::exclude);
                let inputs = compression.inputs.into_iter().map(Input::from);
                Ok(Ending::Compressed {
                    summary: compressor.compress(inputs, &compression.archive)?,
                    archive: compression.archive,
                })
            }
        }
    }
}
