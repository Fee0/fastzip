use std::path::{Path, PathBuf};
use std::time::Instant;

use fastzip::{
    Archive, CancelToken, Compressor, Entry, EntryKind, Error, ExistingFiles, ExtractSummary,
    ExtractionFolder, Extractor, Timestamps, Warning, default_archive_name, format_size,
};

use crate::arguments::{
    Command, CompressArguments, ExtractArguments, FilterArguments, ListArguments, TestArguments,
};
use crate::failure::{Failure, FailureKind};
use crate::report::{Reporter, Totals};
use crate::text::{count, percent_smaller, time_and_speed};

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
        compressor = compressor.include(pattern);
    }
    for pattern in exclude {
        compressor = compressor.exclude(pattern);
    }
    let summary = compressor.compress(&arguments.inputs, &output)?;
    report_warnings(&summary.warnings, reporter);
    let output = output.display();
    let text = if summary.skipped_existing_archive {
        format!("{output} already exists, skipped")
    } else {
        let saved = match percent_smaller(summary.input_bytes, summary.archive_bytes) {
            Some(percent) if percent > 0 => format!(" ({percent}% smaller)"),
            _ => String::new(),
        };
        format!(
            "{output}: {}, {} -> {}{saved} {}",
            count(summary.files, "file"),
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
        compressed_bytes: None,
    };
    reporter.done(&text, summary.elapsed, totals);
    Ok(())
}

fn extract(
    arguments: &ExtractArguments,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let path = &arguments.archive;
    let archive = open(path)?;
    let failed = |error| Failure::in_archive(path, &archive, error);
    let folder = match &arguments.destination {
        Some(folder) => ExtractionFolder::exactly(folder.clone()),
        None => default_folder(path, &archive)?,
    };
    let existing = arguments.existing.choice();
    let mut extractor = extractor_of(&arguments.names, &arguments.filters)
        .threads(arguments.common.threads())
        .existing_files(existing)
        .cancel_with(cancel)
        .on_progress(|event| reporter.event(event));
    if arguments.timestamps {
        extractor = extractor.timestamps(Timestamps::Restore);
    }
    if let Some(limit) = arguments.max_size {
        extractor = extractor.max_total_bytes(limit);
    }
    if let Some(limit) = arguments.max_entries {
        extractor = extractor.max_entries(limit);
    }
    select(&extractor, path, &archive, &arguments.filters)?;
    if existing == ExistingFiles::Fail
        && let Some(existing) = extractor
            .first_existing(&archive, folder.root())
            .map_err(failed)?
    {
        return Err(Error::AlreadyExists(existing).into());
    }
    let summary = extractor
        .extract(&archive, folder.root())
        .map_err(|error| match error {
            Error::Cancelled => Failure::new(
                FailureKind::Cancelled,
                "cancelled; files that were already extracted are kept",
            ),
            error => failed(error),
        })?;
    report_warnings(&summary.warnings, reporter);
    let text = extraction_text(&summary);
    let shown = folder.shown();
    let text = if shown == Path::new(".") {
        text
    } else {
        format!("{}: {text}", shown.display())
    };
    reporter.done(&text, summary.elapsed, totals_of(&summary, &archive));
    Ok(())
}

fn extraction_text(summary: &ExtractSummary) -> String {
    let amount = format!(
        "{} {}",
        format_size(summary.output_bytes),
        time_and_speed(summary.output_bytes, summary.elapsed)
    );
    let files = count(summary.files, "file");
    let existing = summary.skipped_existing;
    match (summary.files, existing) {
        (_, 0) => format!("{files} extracted, {amount}"),
        (0, 1) => "nothing extracted, 1 file already exists".to_owned(),
        (0, _) => format!("nothing extracted, {existing} files already exist"),
        _ => format!("{files} extracted, {existing} already existed, {amount}"),
    }
}

fn test(
    arguments: &TestArguments,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let path = &arguments.archive;
    let archive = open(path)?;
    let extractor = extractor_of(&arguments.names, &arguments.filters)
        .threads(arguments.common.threads())
        .cancel_with(cancel)
        .on_progress(|event| reporter.event(event));
    let selected = select(&extractor, path, &archive, &arguments.filters)?;
    let summary = match extractor.verify(&archive) {
        Ok(summary) => summary,
        Err(error @ (Error::DamagedContent { .. } | Error::Format(_))) => {
            reporter.clear_progress_line();
            let damaged = extractor
                .damaged_entries(&archive)
                .map_err(|error| Failure::in_archive(path, &archive, error))?;
            let checked = selected
                .iter()
                .filter(|entry| entry.kind() != EntryKind::Directory);
            return Err(report_damage(
                path,
                &archive,
                error,
                &damaged,
                checked.count(),
                reporter,
            ));
        }
        Err(error) => return Err(Failure::in_archive(path, &archive, error)),
    };
    report_warnings(&summary.warnings, reporter);
    let text = format!(
        "{}: OK, {} tested, {} {}",
        path.display(),
        count(summary.files, "file"),
        format_size(summary.output_bytes),
        time_and_speed(summary.output_bytes, summary.elapsed)
    );
    reporter.done(&text, summary.elapsed, totals_of(&summary, &archive));
    Ok(())
}

fn report_damage(
    path: &Path,
    archive: &Archive<'_>,
    first_error: Error,
    damaged: &[&Entry],
    checked: usize,
    reporter: &Reporter,
) -> Failure {
    if damaged.is_empty() {
        return Failure::in_archive(path, archive, first_error);
    }
    let first_name = match &first_error {
        Error::DamagedContent { name, .. } => name.clone(),
        _ => String::new(),
    };
    let first_failure = Failure::in_archive(path, archive, first_error).to_string();
    for entry in damaged {
        let name = entry.name();
        if name == first_name {
            reporter.damaged(name, &first_failure);
        } else {
            reporter.damaged(name, &format!("{}: '{name}' is damaged", path.display()));
        }
    }
    let verb = if damaged.len() == 1 { "is" } else { "are" };
    Failure::new(
        FailureKind::CorruptArchive,
        format!(
            "{}: {} of {} {verb} damaged",
            path.display(),
            damaged.len(),
            count(checked as u64, "file")
        ),
    )
}

fn list(arguments: &ListArguments, reporter: &Reporter) -> Result<(), Failure> {
    let started = Instant::now();
    let path = &arguments.archive;
    let archive = open(path)?;
    let extractor = extractor_of(&arguments.names, &arguments.filters);
    let entries = select(&extractor, path, &archive, &arguments.filters)?;
    let mut totals = Totals {
        archive_bytes: archive.file_len(),
        ..Totals::default()
    };
    let mut compressed_bytes: u64 = 0;
    for entry in &entries {
        match entry.kind() {
            EntryKind::File => totals.files += 1,
            EntryKind::Directory => totals.directories += 1,
            EntryKind::Symlink => totals.symlinks += 1,
            _ => {}
        }
        totals.content_bytes = totals.content_bytes.saturating_add(entry.size());
        compressed_bytes = compressed_bytes.saturating_add(entry.compressed_size());
    }
    totals.compressed_bytes = Some(compressed_bytes);
    reporter.list(&entries, started.elapsed(), totals);
    Ok(())
}

fn open(path: &Path) -> Result<Archive<'static>, Failure> {
    Archive::open(path).map_err(|error| Failure::while_opening(path, error))
}

fn extractor_of<'h>(names: &[String], filters: &FilterArguments) -> Extractor<'h> {
    let mut extractor = Extractor::new();
    if !names.is_empty() {
        extractor = extractor.only(names.iter().map(|name| as_entry_name(name)));
    }
    for pattern in &filters.include {
        extractor = extractor.include(pattern);
    }
    for pattern in &filters.exclude {
        extractor = extractor.exclude(pattern);
    }
    extractor
}

fn as_entry_name(typed: &str) -> String {
    if cfg!(windows) {
        typed.replace('\\', "/")
    } else {
        typed.to_owned()
    }
}

fn select<'a>(
    extractor: &Extractor<'_>,
    path: &Path,
    archive: &'a Archive<'_>,
    filters: &FilterArguments,
) -> Result<Vec<&'a Entry>, Failure> {
    let selected = extractor.selected(archive).map_err(|error| {
        let looks_like_a_pattern =
            matches!(&error, Error::NoSuchEntry(name) if name.contains(['*', '?']));
        let failure = Failure::in_archive(path, archive, error);
        if looks_like_a_pattern {
            failure.with_tip("use --include for patterns")
        } else {
            failure
        }
    })?;
    if selected.is_empty() && !filters.include.is_empty() && !archive.entries().is_empty() {
        let patterns: Vec<_> = filters
            .include
            .iter()
            .map(|pattern| format!("'{pattern}'"))
            .collect();
        return Err(Failure::new(
            FailureKind::Failure,
            format!(
                "{}: nothing matches --include {}",
                path.display(),
                patterns.join(" or ")
            ),
        ));
    }
    Ok(selected)
}

fn totals_of(summary: &ExtractSummary, archive: &Archive<'_>) -> Totals {
    Totals {
        files: summary.files,
        directories: summary.directories,
        symlinks: summary.symlinks,
        skipped_existing: summary.skipped_existing,
        content_bytes: summary.output_bytes,
        archive_bytes: archive.file_len(),
        compressed_bytes: None,
    }
}

fn report_warnings(warnings: &[Warning], reporter: &Reporter) {
    for warning in warnings {
        let code = match warning {
            Warning::SkippedArchiveItself(_) => "skippedArchiveItself",
            Warning::SkippedSpecialFile(_) => "skippedSpecialFile",
            Warning::SymlinkNotCreated(_) => "symlinkNotCreated",
            Warning::SkippedUnsafeSymlink { .. } => "skippedUnsafeSymlink",
            Warning::SymlinkLeavesArchive(_) => "symlinkLeavesArchive",
            Warning::Renamed { .. } => "renamed",
            _ => "other",
        };
        reporter.warning(code, &warning.to_string());
    }
}

fn default_archive(inputs: &[PathBuf]) -> Result<PathBuf, Failure> {
    let [input] = inputs else {
        return Err(Failure::usage(
            "several inputs need a name for the archive: add -o NAME.zip",
        ));
    };
    default_archive_name(input)
        .map(PathBuf::from)
        .ok_or_else(|| {
            Failure::usage("this input has no name to use for the archive: add -o NAME.zip")
        })
}

fn default_folder(path: &Path, archive: &Archive<'_>) -> Result<ExtractionFolder, Failure> {
    ExtractionFolder::suggested_by(path, archive, Path::new(""))
        .ok_or_else(|| Failure::usage("this archive's name suggests no folder name: add -d FOLDER"))
}
