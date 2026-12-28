use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fastzip_core::{
    Archive, CancelToken, Compressor, EntryKind, ExtractSummary, Extractor, Timestamps, Warning,
};

use crate::arguments::{
    Command, CompressArguments, ExtractArguments, FilterArguments, ListArguments, TestArguments,
};
use crate::failure::Failure;
use crate::report::{Reporter, Totals};
use crate::text::format_size;

pub fn run(command: Command, reporter: &Reporter, cancel: &CancelToken) -> Result<(), Failure> {
    match command {
        Command::Compress(arguments) => compress(&arguments, reporter, cancel),
        Command::Extract(arguments) => extract(&arguments, reporter, cancel),
        Command::List(arguments) => list(&arguments, reporter),
        Command::Test(arguments) => test(&arguments, reporter, cancel),
    }
}

fn compress(
    arguments: &CompressArguments,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let output = match &arguments.output {
        Some(output) => output.clone(),
        None => default_archive(&arguments.inputs)?,
    };
    let mut compressor = Compressor::new()
        .level(arguments.level()?)
        .threads(arguments.common.threads())
        .existing_files(arguments.existing.choice())
        .cancel_with(cancel)
        .on_progress(|event| reporter.event(event));
    let FilterArguments { include, exclude } = &arguments.filters;
    for pattern in include {
        compressor = compressor.include(forward_slashes(pattern));
    }
    for pattern in exclude {
        compressor = compressor.exclude(forward_slashes(pattern));
    }
    let summary = compressor.compress(&arguments.inputs, &output)?;
    report_warnings(&summary.warnings, reporter);
    let output = output.display();
    let text = if summary.skipped_existing_archive {
        format!("{output} already exists, skipped")
    } else {
        format!(
            "{output}: {} files, {} -> {} {}",
            summary.files,
            format_size(summary.input_bytes),
            format_size(summary.archive_bytes),
            time_and_speed(summary.input_bytes, summary.elapsed)
        )
    };
    let totals = Totals {
        files: summary.files,
        directories: summary.directories,
        symlinks: summary.symlinks,
        skipped_existing: summary.skipped_existing_archive.into(),
        content_bytes: summary.input_bytes,
        archive_bytes: summary.archive_bytes,
    };
    reporter.done(&text, summary.elapsed, totals);
    Ok(())
}

fn extract(
    arguments: &ExtractArguments,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let archive = Archive::open(&arguments.archive)?;
    let folder = match &arguments.destination {
        Some(folder) => Destination::named(folder),
        None => default_folder(&arguments.archive, &archive)?,
    };
    let mut extractor = Extractor::new()
        .threads(arguments.common.threads())
        .existing_files(arguments.existing.choice())
        .cancel_with(cancel)
        .on_progress(|event| reporter.event(event));
    let FilterArguments { include, exclude } = &arguments.filters;
    for pattern in include {
        extractor = extractor.include(forward_slashes(pattern));
    }
    for pattern in exclude {
        extractor = extractor.exclude(forward_slashes(pattern));
    }
    if arguments.no_timestamps {
        extractor = extractor.timestamps(Timestamps::Ignore);
    }
    if let Some(limit) = arguments.max_size {
        extractor = extractor.max_total_bytes(limit);
    }
    if let Some(limit) = arguments.max_entries {
        extractor = extractor.max_entries(limit);
    }
    let summary = extractor.extract(&archive, &folder.root)?;
    report_extraction(
        &format!("{}: extracted", folder.shown.display()),
        &summary,
        &archive,
        reporter,
    );
    Ok(())
}

fn test(
    arguments: &TestArguments,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let archive = Archive::open(&arguments.archive)?;
    let summary = Extractor::new()
        .threads(arguments.common.threads())
        .cancel_with(cancel)
        .on_progress(|event| reporter.event(event))
        .verify(&archive)?;
    report_extraction(
        &format!("{}: no damage in", arguments.archive.display()),
        &summary,
        &archive,
        reporter,
    );
    Ok(())
}

fn list(arguments: &ListArguments, reporter: &Reporter) -> Result<(), Failure> {
    let started = Instant::now();
    let archive = Archive::open(&arguments.archive)?;
    let mut totals = Totals::default();
    for entry in archive.entries() {
        match entry.kind() {
            EntryKind::File => totals.files += 1,
            EntryKind::Directory => totals.directories += 1,
            EntryKind::Symlink => totals.symlinks += 1,
            _ => {}
        }
        totals.content_bytes = totals.content_bytes.saturating_add(entry.size());
        totals.archive_bytes = totals.archive_bytes.saturating_add(entry.compressed_size());
    }
    reporter.list_started(totals.content_bytes);
    for entry in archive.entries() {
        reporter.entry(entry);
    }
    let text = format!(
        "{:>14} {:>14}  {:16}  {} files",
        totals.content_bytes, totals.archive_bytes, "", totals.files
    );
    reporter.done(&text, started.elapsed(), totals);
    Ok(())
}

fn report_extraction(
    what: &str,
    summary: &ExtractSummary,
    archive: &Archive<'_>,
    reporter: &Reporter,
) {
    report_warnings(&summary.warnings, reporter);
    let mut text = format!(
        "{what} {} files, {} {}",
        summary.files,
        format_size(summary.output_bytes),
        time_and_speed(summary.output_bytes, summary.elapsed)
    );
    if summary.skipped_existing > 0 {
        text += &format!(", kept {} existing", summary.skipped_existing);
    }
    let totals = Totals {
        files: summary.files,
        directories: summary.directories,
        symlinks: summary.symlinks,
        skipped_existing: summary.skipped_existing,
        content_bytes: summary.output_bytes,
        archive_bytes: archive.file_len(),
    };
    reporter.done(&text, summary.elapsed, totals);
}

fn report_warnings(warnings: &[Warning], reporter: &Reporter) {
    for warning in warnings {
        reporter.warning(&warning.to_string());
    }
}

fn time_and_speed(bytes: u64, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f64();
    let speed = (bytes as f64 / seconds.max(f64::EPSILON)) as u64;
    format!("in {seconds:.2} s ({}/s)", format_size(speed))
}

fn forward_slashes(pattern: &str) -> String {
    if cfg!(windows) {
        pattern.replace('\\', "/")
    } else {
        pattern.to_owned()
    }
}

fn default_archive(inputs: &[PathBuf]) -> Result<PathBuf, Failure> {
    let [input] = inputs else {
        return Err(Failure::usage(
            "several inputs need a name for the archive: add -o NAME.zip",
        ));
    };
    let absolute = std::path::absolute(input).ok();
    let name = input
        .file_name()
        .or_else(|| absolute.as_deref().and_then(Path::file_name));
    let Some(name) = name else {
        return Err(Failure::usage(
            "this input has no name to use for the archive: add -o NAME.zip",
        ));
    };
    let mut archive = name.to_os_string();
    archive.push(".zip");
    Ok(archive.into())
}

struct Destination {
    root: PathBuf,
    shown: PathBuf,
}

impl Destination {
    fn named(folder: impl Into<PathBuf>) -> Self {
        let root = folder.into();
        Self {
            shown: root.clone(),
            root,
        }
    }
}

fn default_folder(path: &Path, archive: &Archive<'_>) -> Result<Destination, Failure> {
    let (Some(folder), Some(_)) = (path.file_stem(), path.extension()) else {
        return Err(Failure::usage(
            "this archive's name suggests no folder name: add -d FOLDER",
        ));
    };
    let already_has_that_folder = archive
        .only_top_folder()
        .is_some_and(|top| folder.to_str() == Some(top));
    if already_has_that_folder {
        Ok(Destination {
            root: PathBuf::from("."),
            shown: folder.into(),
        })
    } else {
        Ok(Destination::named(folder))
    }
}
