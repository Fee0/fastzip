mod arguments;
mod commands;
mod failure;
mod report;
mod text;

use std::process::ExitCode;

use clap::Parser;
use clap::error::ErrorKind;

use arguments::Arguments;
use fastzip_core::CancelToken;
use report::{OutputFormat, Reporter};

fn main() -> ExitCode {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(error) => return report_unusable_arguments(&error),
    };
    let reporter = Reporter::new(arguments.command.output_format());
    let cancel = CancelToken::new();
    if let Err(error) = cancel_on_interrupt(&cancel) {
        reporter.warning(&format!("Ctrl+C will not clean up: {error}"));
    }
    match commands::run(arguments.command, &reporter, &cancel) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            reporter.failure(&failure);
            failure.exit_code()
        }
    }
}

fn report_unusable_arguments(error: &clap::Error) -> ExitCode {
    let is_request = matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    );
    let wants_json = std::env::args_os().any(|argument| argument == "--json");
    if is_request || !wants_json {
        error.exit()
    }
    let failure = failure::Failure::usage(error.to_string().trim_end());
    Reporter::new(OutputFormat::Json).failure(&failure);
    failure.exit_code()
}

fn cancel_on_interrupt(cancel: &CancelToken) -> Result<(), ctrlc::Error> {
    let cancel = cancel.clone();
    ctrlc::set_handler(move || {
        if cancel.is_cancelled() {
            std::process::exit(failure::CANCELLED_EXIT_CODE.into());
        }
        cancel.cancel();
    })
}
