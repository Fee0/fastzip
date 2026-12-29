use std::fmt;
use std::process::ExitCode;

use fastzip_core::Error;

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
}

impl Failure {
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Usage,
            message: message.into(),
        }
    }

    pub fn output(error: &std::io::Error) -> Self {
        Self {
            kind: FailureKind::Failure,
            message: format!("cannot write to the standard output: {error}"),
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
            Error::AlreadyExists(_) | Error::SamePath { .. } => FailureKind::DestinationExists,
            Error::Cancelled => FailureKind::Cancelled,
            _ => FailureKind::Failure,
        };
        Self {
            kind,
            message: error.to_string(),
        }
    }
}
