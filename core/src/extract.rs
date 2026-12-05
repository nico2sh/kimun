//! Reading a file the user names or drops as a source for Ask. Only text
//! and Markdown files are read. The file is outside the vault, so this is a
//! host read and not a vault path.

use thiserror::Error;

use crate::error::FSError;
use crate::nfs;
use crate::system::{self, HostRead, SystemPath};
use crate::NoteVault;

/// Largest file Ask reads as a source: 5 MiB.
const MAX_SOURCE_BYTES: u64 = 5 * 1024 * 1024;

/// Extensions read as text, compared in lower case.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "text", "log", "csv", "tsv", "json", "yaml", "yml", "toml", "rst",
    "org",
];

/// Extensions of Markdown files, compared in lower case.
const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown"];

/// The `content_type` a source saved from the file `name` records:
/// `text/markdown` for a Markdown file, `text/plain` for any other.
pub fn source_file_content_type(name: &str) -> &'static str {
    let markdown = std::path::Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| MARKDOWN_EXTENSIONS.contains(&e.as_str()));
    if markdown {
        "text/markdown"
    } else {
        "text/plain"
    }
}

/// Why a file could not be read as a source.
#[derive(Error, Debug)]
pub enum ExtractError {
    /// The extension is not one of the text extensions.
    #[error("Ask reads text and Markdown files only. Add the text to a note, or paste it into the message.")]
    Unsupported {
        /// The extension in lower case, empty when the file has none.
        extension: String,
    },
    /// The bytes are not valid UTF-8 text, or hold a NUL byte.
    #[error("Ask reads text and Markdown files only. Add the text to a note, or paste it into the message.")]
    NotText,
    /// The file is larger than 5 MiB.
    #[error("This file is larger than 5 MB. Ask reads smaller text files.")]
    TooLarge {
        /// Size of the file in bytes.
        bytes: u64,
    },
    /// The path is a directory, a device or a pipe.
    #[error("This path is not a regular file.")]
    NotAFile,
    /// The file could not be read.
    #[error("Could not read {path}: {source}")]
    Io {
        /// The file that failed.
        path: String,
        /// The underlying error.
        source: FSError,
    },
}

impl NoteVault {
    /// Reads a text or Markdown file outside the vault as a source. The
    /// text has `\n` line endings and no BOM. A file with another extension
    /// is `Unsupported`. A text extension over binary bytes is `NotText`.
    /// A file over 5 MiB is `TooLarge`. A file with no extension is read
    /// when its bytes are valid text.
    pub async fn read_source_file(&self, file: &SystemPath) -> Result<String, ExtractError> {
        let extension = file
            .as_path()
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !extension.is_empty() && !TEXT_EXTENSIONS.contains(&extension.as_str()) {
            return Err(ExtractError::Unsupported { extension });
        }
        let data = match system::read_host_file_capped(file, MAX_SOURCE_BYTES).await {
            Ok(HostRead::Bytes(data)) => data,
            Ok(HostRead::NotAFile) => return Err(ExtractError::NotAFile),
            Ok(HostRead::TooLarge(bytes)) => return Err(ExtractError::TooLarge { bytes }),
            Err(source) => {
                return Err(ExtractError::Io {
                    path: system::path_to_string(file.as_path()),
                    source: FSError::System(source),
                })
            }
        };
        if data.contains(&0) {
            return Err(ExtractError::NotText);
        }
        let text = String::from_utf8(data).map_err(|_| ExtractError::NotText)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        Ok(nfs::to_lf(text))
    }
}
