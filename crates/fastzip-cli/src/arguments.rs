use std::num::NonZeroUsize;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use fastzip_core::{ExistingFiles, Level, Threads};

use crate::report::OutputFormat;
use crate::text::parse_size;

const MAX_THREADS: u64 = 1024;

#[derive(Parser)]
#[command(
    name = "fastzip",
    version,
    about = "Fast parallel zip and unzip",
    arg_required_else_help = true
)]
pub struct Arguments {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(
        visible_alias = "c",
        about = "Compress files and folders into an archive"
    )]
    Compress(CompressArguments),
    #[command(visible_alias = "x", about = "Extract an archive into a folder")]
    Extract(ExtractArguments),
    #[command(visible_alias = "l", about = "List the content of an archive")]
    List(ListArguments),
    #[command(visible_alias = "t", about = "Check an archive for damage")]
    Test(TestArguments),
}

impl Command {
    pub fn output_format(&self) -> OutputFormat {
        let json = match self {
            Self::Compress(arguments) => arguments.common.json,
            Self::Extract(arguments) => arguments.common.json,
            Self::List(arguments) => arguments.json,
            Self::Test(arguments) => arguments.common.json,
        };
        if json {
            OutputFormat::Json
        } else {
            OutputFormat::Text
        }
    }
}

#[derive(Args)]
pub struct CompressArguments {
    #[arg(required = true, help = "Files and folders to compress")]
    pub inputs: Vec<PathBuf>,
    #[arg(
        short,
        long,
        value_name = "ARCHIVE",
        help = "Archive to write [default: the input's name with .zip added]"
    )]
    pub output: Option<PathBuf>,
    #[arg(
        short,
        long,
        value_name = "0-9",
        value_parser = clap::value_parser!(u8).range(0..=9),
        help = "Compression level: 0 only stores, 1 is fastest, 9 is smallest"
    )]
    pub level: Option<u8>,
    #[command(flatten)]
    pub existing: ExistingArguments,
    #[command(flatten)]
    pub filters: FilterArguments,
    #[command(flatten)]
    pub common: CommonArguments,
}

impl CompressArguments {
    pub fn level(&self) -> Result<Level, fastzip_core::Error> {
        self.level.map_or(Ok(Level::default()), Level::new)
    }
}

#[derive(Args)]
pub struct ExtractArguments {
    #[arg(help = "Archive to extract")]
    pub archive: PathBuf,
    #[arg(
        short,
        long,
        value_name = "FOLDER",
        help = "Folder to extract into [default: the archive's name without extension]"
    )]
    pub destination: Option<PathBuf>,
    #[arg(
        long,
        value_name = "SIZE",
        value_parser = parse_size,
        help = "Refuse archives that hold more than this, such as 500m or 20g"
    )]
    pub max_size: Option<u64>,
    #[arg(
        long,
        value_name = "COUNT",
        help = "Refuse archives with more entries than this"
    )]
    pub max_entries: Option<u64>,
    #[arg(
        long,
        help = "Give files the current time instead of the archived one, which is faster for many small files"
    )]
    pub no_timestamps: bool,
    #[command(flatten)]
    pub existing: ExistingArguments,
    #[command(flatten)]
    pub filters: FilterArguments,
    #[command(flatten)]
    pub common: CommonArguments,
}

#[derive(Args)]
pub struct ListArguments {
    #[arg(help = "Archive to list")]
    pub archive: PathBuf,
    #[arg(long, help = "Write one JSON object per line")]
    pub json: bool,
}

#[derive(Args)]
pub struct TestArguments {
    #[arg(help = "Archive to check")]
    pub archive: PathBuf,
    #[command(flatten)]
    pub common: CommonArguments,
}

#[derive(Args)]
pub struct CommonArguments {
    #[arg(
        short,
        long,
        value_name = "COUNT",
        value_parser = clap::value_parser!(u64).range(1..=MAX_THREADS),
        help = "Number of threads [default: all]"
    )]
    pub threads: Option<u64>,
    #[arg(long, help = "Write one JSON object per line")]
    pub json: bool,
}

impl CommonArguments {
    pub fn threads(&self) -> Threads {
        self.threads
            .and_then(|count| NonZeroUsize::new(count as usize))
            .map_or(Threads::Auto, Threads::Exactly)
    }
}

#[derive(Args)]
pub struct ExistingArguments {
    #[arg(
        long,
        conflicts_with = "skip_existing",
        help = "Replace existing files"
    )]
    pub overwrite: bool,
    #[arg(long, help = "Keep existing files and continue")]
    pub skip_existing: bool,
}

impl ExistingArguments {
    pub fn choice(&self) -> ExistingFiles {
        if self.overwrite {
            ExistingFiles::Overwrite
        } else if self.skip_existing {
            ExistingFiles::Skip
        } else {
            ExistingFiles::Fail
        }
    }
}

#[derive(Args)]
pub struct FilterArguments {
    #[arg(
        long,
        value_name = "PATTERN",
        help = "Only take matching files or folders, such as '*.jpg'; may be repeated"
    )]
    pub include: Vec<String>,
    #[arg(
        long,
        value_name = "PATTERN",
        help = "Leave out matching files or folders, such as 'target'; may be repeated"
    )]
    pub exclude: Vec<String>,
}
