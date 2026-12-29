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
    let reporter = Reporter::new(arguments.output_format());
    let cancel = CancelToken::new();
    if let Err(error) = cancel_on_interrupt(&cancel) {
        reporter.warning(&format!("Ctrl+C will not clean up: {error}"));
    }
    let outcome = commands::run(arguments.command, &reporter, &cancel);
    match outcome.and_then(|()| reporter.refuse_incomplete_output()) {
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
    keep_ignored_signals_ignored(|| ctrlc::set_handler(move || cancel_or_exit(&cancel)))
}

fn cancel_or_exit(cancel: &CancelToken) {
    if cancel.is_cancelled() {
        std::process::exit(failure::CANCELLED_EXIT_CODE.into());
    }
    cancel.cancel();
}

#[cfg(not(unix))]
fn keep_ignored_signals_ignored<E>(
    install_handler: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    install_handler()
}

#[cfg(unix)]
fn keep_ignored_signals_ignored<E>(
    install_handler: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    use nix::sys::signal::{SigHandler, Signal, signal};

    let previous_handlers = [Signal::SIGHUP, Signal::SIGINT, Signal::SIGTERM].map(|kind| {
        // SAFETY: ignoring a signal installs no code that could run in a signal handler.
        (kind, unsafe { signal(kind, SigHandler::SigIgn) })
    });
    let installed = install_handler();
    for (kind, previous) in previous_handlers {
        if let Ok(previous) = previous
            && (installed.is_err() || matches!(previous, SigHandler::SigIgn))
        {
            // SAFETY: this only puts back what was set for the signal before.
            let _ = unsafe { signal(kind, previous) };
        }
    }
    installed
}
