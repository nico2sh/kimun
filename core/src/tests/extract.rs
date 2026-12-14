// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::{source_file_content_type, ExtractError, NoteVault, SystemPath, VaultConfig};
use tempfile::TempDir;

const MESSAGE: &str =
    "Ask reads text and Markdown files only. Add the text to a note, or paste it into the message.";

async fn vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    (dir, vault)
}

/// Writes `bytes` to `name` in a fresh directory outside the vault.
fn outside(name: &str, bytes: &[u8]) -> (TempDir, SystemPath) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    (dir, crate::system::sys(&path))
}

#[test]
fn a_markdown_file_is_saved_as_markdown_and_the_rest_as_plain_text() {
    assert_eq!(source_file_content_type("a.md"), "text/markdown");
    assert_eq!(source_file_content_type("A.MARKDOWN"), "text/markdown");
    assert_eq!(source_file_content_type("a.txt"), "text/plain");
    assert_eq!(source_file_content_type("notes"), "text/plain");
}

#[tokio::test]
async fn a_text_file_returns_its_content() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("notes.txt", b"hello\nworld");
    assert_eq!(vault.read_source_file(&file).await.unwrap(), "hello\nworld");
}

#[tokio::test]
async fn a_markdown_file_returns_its_content() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("page.md", "# Title\n\nbody é".as_bytes());
    assert_eq!(
        vault.read_source_file(&file).await.unwrap(),
        "# Title\n\nbody é"
    );
}

#[tokio::test]
async fn a_pdf_is_unsupported_with_the_clear_message() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("paper.pdf", b"%PDF-1.4\n");
    let err = vault.read_source_file(&file).await.unwrap_err();
    assert!(matches!(&err, ExtractError::Unsupported { extension } if extension == "pdf"));
    assert_eq!(err.to_string(), MESSAGE);
}

#[tokio::test]
async fn an_image_is_unsupported() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("shot.png", &[0x89, b'P', b'N', b'G', 0]);
    let err = vault.read_source_file(&file).await.unwrap_err();
    assert!(matches!(err, ExtractError::Unsupported { extension } if extension == "png"));
}

#[tokio::test]
async fn a_binary_file_with_a_text_extension_is_not_text() {
    let (_v, vault) = vault().await;
    let (_d, nul) = outside("a.txt", b"abc\0def");
    let err = vault.read_source_file(&nul).await.unwrap_err();
    assert!(matches!(err, ExtractError::NotText));
    assert_eq!(err.to_string(), MESSAGE);
    let (_d2, bad) = outside("b.md", &[0xff, 0xfe, 0xfd, b'a']);
    assert!(matches!(
        vault.read_source_file(&bad).await,
        Err(ExtractError::NotText)
    ));
    let (_d3, none) = outside("README", b"plain text");
    assert_eq!(vault.read_source_file(&none).await.unwrap(), "plain text");
    let (_d4, none_bin) = outside("blob", b"\0\x01");
    assert!(matches!(
        vault.read_source_file(&none_bin).await,
        Err(ExtractError::NotText)
    ));
}

#[tokio::test]
async fn crlf_is_returned_as_lf_and_a_bom_is_stripped() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("w.txt", b"\xEF\xBB\xBFone\r\ntwo\rthree\n");
    assert_eq!(
        vault.read_source_file(&file).await.unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[tokio::test]
async fn an_extension_check_is_case_insensitive() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("NOTES.MD", b"x");
    assert_eq!(vault.read_source_file(&file).await.unwrap(), "x");
    let (_d2, pdf) = outside("PAPER.PDF", b"x");
    assert!(matches!(
        vault.read_source_file(&pdf).await,
        Err(ExtractError::Unsupported { extension }) if extension == "pdf"
    ));
}

#[tokio::test]
async fn a_file_over_the_cap_is_too_large() {
    let (_v, vault) = vault().await;
    let size = 5 * 1024 * 1024 + 1;
    let (_d, file) = outside("big.txt", &vec![b'a'; size]);
    let err = vault.read_source_file(&file).await.unwrap_err();
    assert!(matches!(&err, ExtractError::TooLarge { bytes } if *bytes == size as u64));
    assert_eq!(
        err.to_string(),
        "This file is larger than 5 MB. Ask reads smaller text files."
    );
}

#[tokio::test]
async fn a_missing_file_is_an_io_error_that_names_the_path() {
    let (_v, vault) = vault().await;
    let dir = TempDir::new().unwrap();
    let file = crate::system::sys(dir.path().join("gone.txt"));
    let err = vault.read_source_file(&file).await.unwrap_err();
    assert!(matches!(err, ExtractError::Io { .. }));
    assert!(err.to_string().contains("gone.txt"));
}

#[tokio::test]
async fn a_directory_is_not_a_file() {
    let (_v, vault) = vault().await;
    let dir = TempDir::new().unwrap();
    let sub = dir.path().join("folder.txt");
    std::fs::create_dir(&sub).unwrap();
    let err = vault
        .read_source_file(&crate::system::sys(&sub))
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::NotAFile));
    assert_eq!(err.to_string(), "This path is not a regular file.");
}

#[tokio::test]
async fn a_file_of_exactly_the_cap_is_accepted() {
    let (_v, vault) = vault().await;
    let size = 5 * 1024 * 1024;
    let (_d, file) = outside("edge.txt", &vec![b'a'; size]);
    assert_eq!(vault.read_source_file(&file).await.unwrap().len(), size);
}

#[cfg(unix)]
#[tokio::test]
async fn a_device_is_not_a_file_and_is_not_read() {
    let (_v, vault) = vault().await;
    assert!(matches!(
        vault
            .read_source_file(&crate::system::sys("/dev/zero"))
            .await,
        Err(ExtractError::NotAFile)
    ));
    let dir = TempDir::new().unwrap();
    let link = dir.path().join("zero.txt");
    std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
    assert!(matches!(
        vault.read_source_file(&crate::system::sys(&link)).await,
        Err(ExtractError::NotAFile)
    ));
}

#[tokio::test]
async fn utf16_bytes_are_not_text() {
    let (_v, vault) = vault().await;
    let (_d, file) = outside("u.txt", &[0xFF, 0xFE, 0x61, 0x00]);
    assert!(matches!(
        vault.read_source_file(&file).await,
        Err(ExtractError::NotText)
    ));
}
