use std::fmt;
use std::path::Path;
use std::process::ExitCode;

use fastzip::{Archive, Error};

pub const CANCELLED_EXIT_CODE: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    Failure,
    Usage,
    CorruptArchive,
    UnsupportedFeature,
    UnsafePath,
    DestinationExists,
    Cancelled,
}

#[derive(Debug)]
pub struct Failure {
    pub kind: FailureKind,
    message: String,
    pub tip: Option<String>,
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            tip: None,
        }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(FailureKind::Usage, message)
    }

    pub fn output(error: &std::io::Error) -> Self {
        Self::new(
            FailureKind::Failure,
            format!("cannot write to the standard output: {error}"),
        )
    }

    pub fn with_tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    pub fn while_opening(path: &Path, error: Error) -> Self {
        Self::about_archive(path, error, None)
    }

    pub fn in_archive(path: &Path, archive: &Archive<'_>, error: Error) -> Self {
        Self::about_archive(path, error, Some(archive))
    }

    fn about_archive(path: &Path, error: Error, archive: Option<&Archive<'_>>) -> Self {
        let message = match &error {
            Error::DamagedContent { name, bytes }
                if archive
                    .and_then(|archive| archive.entry(name))
                    .is_some_and(|entry| *bytes == (0..entry.size())) =>
            {
                format!("'{name}' is damaged")
            }
            Error::DamagedContent { .. }
            | Error::Encrypted(_)
            | Error::Format(_)
            | Error::LimitExceeded { .. }
            | Error::NoSuchEntry(_)
            | Error::UnsafePath(_)
            | Error::UnsupportedMethod { .. } => error.to_string(),
            _ => return error.into(),
        };
        Self {
            message: format!("{}: {message}", path.display()),
            ..error.into()
        }
    }

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(match self.kind {
            FailureKind::Failure
            | FailureKind::UnsupportedFeature
            | FailureKind::UnsafePath
            | FailureKind::DestinationExists => 1,
            FailureKind::Usage => 2,
            FailureKind::CorruptArchive => 4,
            FailureKind::Cancelled => CANCELLED_EXIT_CODE,
        })
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let kind = match error {
            Error::DamagedContent { .. } | Error::Format(_) => FailureKind::CorruptArchive,
            Error::Encrypted(_) | Error::UnsupportedMethod { .. } => {
                FailureKind::UnsupportedFeature
            }
            Error::UnsafePath(_) => FailureKind::UnsafePath,
            Error::AlreadyExists(_) => FailureKind::DestinationExists,
            Error::Cancelled => FailureKind::Cancelled,
            _ => FailureKind::Failure,
        };
        let failure = Self::new(kind, error.to_string());
        match error {
            Error::AlreadyExists(_) => {
                failure.with_tip("use --overwrite to replace it or --skip-existing to keep it")
            }
            _ => failure,
        }
    }
}
