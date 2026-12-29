use std::num::NonZeroUsize;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use fastzip::{ExistingFiles, Level, Threads};

use crate::report::{OutputFormat, Verbosity};
use crate::text::parse_size;

const MAX_THREADS: u64 = 1024;

const WIDEST_HELP_COLUMNS: usize = 100;

const EXISTING_FILES: &str = "Existing files";
const SELECTION: &str = "Selection";
const LIMITS: &str = "Limits";
const OUTPUT: &str = "Output";

macro_rules! heading {
    ($text:literal) => {
        concat!("\u{1b}[1;4m", $text, ":\u{1b}[0m\n")
    };
}

macro_rules! pattern_rules {
    () => {
        concat!(
            "\n\n",
            heading!("Patterns"),
            "  * and ? stay within one folder, ** crosses folders.\n",
            "  A pattern without / matches names at any depth. A matching folder includes its content.",
        )
    };
}

const GENERAL_HELP: &str = concat!(
    heading!("Examples"),
    "  fastzip compress my-folder            Write my-folder.zip\n",
    "  fastzip extract backup.zip -d here    Extract into the folder 'here'\n",
    "  fastzip help compress                 Show the options of a command\n\n",
    heading!("Exit codes"),
    "  0  success\n",
    "  1  failure\n",
    "  2  wrong usage\n",
    "  4  damaged archive\n",
    "  5  cancelled",
);

const COMPRESS_HELP: &str = concat!(
    heading!("Examples"),
    "  fastzip compress my-folder\n",
    "  fastzip compress src docs -o backup.zip -l 9\n",
    "  fastzip compress project --exclude target --exclude \"*.log\"",
    pattern_rules!(),
);

const EXTRACT_HELP: &str = concat!(
    heading!("Examples"),
    "  fastzip extract backup.zip\n",
    "  fastzip extract backup.zip docs/readme.txt images -d restored\n",
    "  fastzip extract backup.zip --include \"*.jpg\"",
    pattern_rules!(),
);

const LIST_HELP: &str = concat!(
    heading!("Examples"),
    "  fastzip list backup.zip\n",
    "  fastzip list backup.zip docs --include \"*.txt\"",
    pattern_rules!(),
);

const TEST_HELP: &str = concat!(
    heading!("Examples"),
    "  fastzip test backup.zip",
    pattern_rules!(),
);

#[derive(Parser)]
#[command(
    name = "fastzip",
    bin_name = "fastzip",
    version,
    about = "Fast parallel zip and unzip",
    after_help = GENERAL_HELP,
    max_term_width = WIDEST_HELP_COLUMNS,
    arg_required_else_help = true
)]
pub struct Arguments {
    #[command(subcommand)]
    pub command: Command,
    #[arg(
        short,
        long,
        global = true,
        help_heading = OUTPUT,
        help = "Hide the progress and the summary"
    )]
    quiet: bool,
    #[arg(
        long,
        global = true,
        help_heading = OUTPUT,
        help = "Write one JSON object per line, for scripts"
    )]
    json: bool,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(
        visible_alias = "c",
        about = "Compress files and folders into an archive",
        after_help = COMPRESS_HELP
    )]
    Compress(CompressArguments),
    #[command(
        visible_alias = "x",
        about = "Extract an archive into a folder",
        after_help = EXTRACT_HELP
    )]
    Extract(ExtractArguments),
    #[command(
        visible_alias = "l",
        about = "List the content of an archive",
        after_help = LIST_HELP
    )]
    List(ListArguments),
    #[command(
        visible_alias = "t",
        about = "Check an archive for damage",
        after_help = TEST_HELP
    )]
    Test(TestArguments),
}

impl Arguments {
    pub fn output_format(&self) -> OutputFormat {
        if self.json {
            OutputFormat::Json
        } else {
            OutputFormat::Text
        }
    }

    pub fn verbosity(&self) -> Verbosity {
        if self.quiet {
            Verbosity::Quiet
        } else {
            Verbosity::Normal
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
        help = format!(
            "Compression level: 0 only stores, 1 is fastest, 9 is smallest [default: {}]",
            Level::default().number()
        )
    )]
    pub level: Option<u8>,
    #[command(flatten)]
    pub common: CommonArguments,
    #[command(flatten)]
    pub existing: ExistingArchiveArguments,
    #[command(flatten)]
    pub filters: FilterArguments,
}

impl CompressArguments {
    pub fn level(&self) -> Result<Level, fastzip::Error> {
        self.level.map_or(Ok(Level::default()), Level::new)
    }
}

#[derive(Args)]
pub struct ExtractArguments {
    #[arg(help = "Archive to extract")]
    pub archive: PathBuf,
    #[arg(
        value_name = "FILES",
        help = "Only extract these files and folders, named as in 'fastzip list'"
    )]
    pub names: Vec<String>,
    #[arg(
        short,
        long,
        value_name = "FOLDER",
        help = "Folder to extract into, created if needed [default: the archive's name without extension]"
    )]
    pub destination: Option<PathBuf>,
    #[arg(
        long,
        value_name = "SIZE",
        value_parser = parse_size,
        help_heading = LIMITS,
        help = "Refuse to extract more than this in total, such as 500m or 20g (1k is 1024 bytes)"
    )]
    pub max_size: Option<u64>,
    #[arg(
        long,
        value_name = "COUNT",
        help_heading = LIMITS,
        help = "Refuse to extract more files and folders than this"
    )]
    pub max_entries: Option<u64>,
    #[arg(
        long,
        help = "Restore the archived modification times instead of using the current time, which is slower for many small files"
    )]
    pub timestamps: bool,
    #[command(flatten)]
    pub common: CommonArguments,
    #[command(flatten)]
    pub existing: ExistingFilesArguments,
    #[command(flatten)]
    pub filters: FilterArguments,
}

#[derive(Args)]
pub struct ListArguments {
    #[arg(help = "Archive to list")]
    pub archive: PathBuf,
    #[arg(value_name = "FILES", help = "Only list these files and folders")]
    pub names: Vec<String>,
    #[command(flatten)]
    pub filters: FilterArguments,
}

#[derive(Args)]
pub struct TestArguments {
    #[arg(help = "Archive to check")]
    pub archive: PathBuf,
    #[arg(value_name = "FILES", help = "Only check these files and folders")]
    pub names: Vec<String>,
    #[command(flatten)]
    pub common: CommonArguments,
    #[command(flatten)]
    pub filters: FilterArguments,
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
}

impl CommonArguments {
    pub fn threads(&self) -> Threads {
        self.threads
            .and_then(|count| NonZeroUsize::new(count as usize))
            .map_or(Threads::Auto, Threads::Exactly)
    }
}

#[derive(Args)]
pub struct ExistingArchiveArguments {
    #[arg(
        long,
        conflicts_with = "skip_existing",
        help_heading = EXISTING_FILES,
        help = "Replace the archive if it already exists"
    )]
    pub overwrite: bool,
    #[arg(
        long,
        help_heading = EXISTING_FILES,
        help = "Do nothing if the archive already exists"
    )]
    pub skip_existing: bool,
}

#[derive(Args)]
pub struct ExistingFilesArguments {
    #[arg(
        long,
        conflicts_with = "skip_existing",
        help_heading = EXISTING_FILES,
        help = "Replace existing files"
    )]
    pub overwrite: bool,
    #[arg(
        long,
        help_heading = EXISTING_FILES,
        help = "Keep existing files and extract the others"
    )]
    pub skip_existing: bool,
}

impl ExistingArchiveArguments {
    pub fn choice(&self) -> ExistingFiles {
        choice(self.overwrite, self.skip_existing)
    }
}

impl ExistingFilesArguments {
    pub fn choice(&self) -> ExistingFiles {
        choice(self.overwrite, self.skip_existing)
    }
}

fn choice(overwrite: bool, skip_existing: bool) -> ExistingFiles {
    if overwrite {
        ExistingFiles::Overwrite
    } else if skip_existing {
        ExistingFiles::Skip
    } else {
        ExistingFiles::Fail
    }
}

#[derive(Args)]
pub struct FilterArguments {
    #[arg(
        long,
        value_name = "PATTERN",
        help_heading = SELECTION,
        help = "Only take matching files or folders, such as \"*.jpg\"; may be repeated"
    )]
    pub include: Vec<String>,
    #[arg(
        long,
        value_name = "PATTERN",
        help_heading = SELECTION,
        help = "Leave out matching files or folders, such as target; may be repeated"
    )]
    pub exclude: Vec<String>,
}
