use fastzip::{Error, FormatError, without_control_characters};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub title: String,
    pub detail: String,
}

impl Failure {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
        }
    }

    pub fn crashed() -> Self {
        Self::new(
            "Something went wrong",
            "fastzip ran into an unexpected problem and stopped this task.",
        )
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let title = match &error {
            Error::Cancelled => "Cancelled",
            Error::Format(FormatError::NotAZip) => "This is not a ZIP archive",
            Error::DamagedContent { .. } | Error::Format(_) => "This archive is damaged",
            Error::Encrypted(_) => "This archive needs a password",
            Error::UnsupportedMethod { .. } => "This archive uses unsupported compression",
            Error::UnsafePath(_) => "This archive is not safe to extract",
            Error::AlreadyExists(_) => "A file already exists",
            Error::Io { .. } | Error::Output(_) | Error::NoSuchFolder(_) | Error::NotAFolder(_) => {
                "A file could not be read or written"
            }
            Error::NothingToCompress => "There is nothing to compress",
            Error::DuplicateName(_) => "Two items have the same name",
            _ => "This did not work",
        };
        Self {
            title: title.to_owned(),
            detail: as_sentence(&without_control_characters(&error.to_string())),
        }
    }
}

fn as_sentence(text: &str) -> String {
    let mut characters = text.chars();
    let mut sentence: String = characters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(characters)
        .collect();
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_read_as_sentences_without_control_characters() {
        let failure = Failure::from(Error::Encrypted("a\nb".to_owned()));
        assert_eq!(failure.title, "This archive needs a password");
        assert_eq!(
            failure.detail,
            "'a\u{FFFD}b' is encrypted, which is not supported."
        );
    }
}
