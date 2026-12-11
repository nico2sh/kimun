//! The save path of a pasted clipboard image, shared by both apps
//! (ADR 0080, spec decision 15): check the image, name its attachment and
//! its link, then encode it as PNG and save it in the vault.

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;

use crate::logic::editor::claim::ClipboardImage;

/// The notice after an image was saved and its link pasted, in both apps.
pub const IMAGE_PASTED: &str = "image pasted";

/// The notice when the note changed while its pasted image was saved: the
/// attachment exists, but its link goes into no other note.
pub const NOTE_CHANGED: &str = "image saved, link not pasted: another note is open";

/// The notice when an image is pasted where no note is open to hold it.
/// The terminal app's words for a note action with no note.
pub const NO_NOTE_OPEN: &str = "no note open";

/// A checked clipboard image, with the attachment it becomes and the
/// markdown that links to it from the note.
#[derive(Debug)]
pub struct ImagePaste {
    /// Where the PNG goes, under the vault's attachments folder.
    pub asset_path: VaultPath,
    /// The image link to insert, relative to the note: `![](link)`.
    pub markdown: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Check `image` and name its attachment for `note`.
///
/// `Ok(None)`: the image has no pixels, so the paste takes the text.
/// `Err`: the RGBA length is not `width * height * 4`, a clipboard
/// provider that misbehaves, so nothing is pasted.
pub fn prepare(
    vault: &NoteVault,
    note: &VaultPath,
    image: ClipboardImage,
) -> Result<Option<ImagePaste>, String> {
    if image.rgba.is_empty() || image.width == 0 || image.height == 0 {
        return Ok(None);
    }
    let expected = image
        .width
        .checked_mul(image.height)
        .and_then(|n| n.checked_mul(4));
    let (Some(len), Ok(width), Ok(height)) = (
        expected.filter(|n| *n == image.rgba.len()),
        u32::try_from(image.width),
        u32::try_from(image.height),
    ) else {
        return Err("Clipboard image size mismatch".to_string());
    };
    debug_assert_eq!(len, image.rgba.len());
    let asset_path = vault.generate_attachment_path("image", "png");
    let link_path = asset_path.relative_link_from_note(note);
    Ok(Some(ImagePaste {
        markdown: format!("![]({link_path})"),
        asset_path,
        width,
        height,
        rgba: image.rgba,
    }))
}

/// Encode `paste` as PNG off the async workers and save it. `Ok` gives the
/// markdown to insert, `Err` the message for the user.
pub async fn save(vault: Arc<NoteVault>, paste: ImagePaste) -> Result<String, String> {
    let ImagePaste {
        asset_path,
        markdown,
        width,
        height,
        rgba,
    } = paste;
    // PNG encoding is CPU-bound: keep it off the runtime worker threads.
    let png = tokio::task::spawn_blocking(move || encode_rgba_to_png(width, height, &rgba))
        .await
        .map_err(|e| format!("Image encode task failed: {e}"))?
        .map_err(|e| format!("Image encode failed: {e}"))?;
    vault
        .save_attachment(&asset_path, &png)
        .await
        .map_err(|e| format!("Image save failed: {e}"))?;
    Ok(markdown)
}

/// Encodes raw RGBA pixels as a PNG byte stream.
fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: usize, height: usize, len: usize) -> ClipboardImage {
        ClipboardImage {
            width,
            height,
            rgba: vec![200; len],
        }
    }

    #[tokio::test]
    async fn prepare_refuses_a_wrong_byte_length() {
        let vault = crate::test_support::temp_vault("image-paste").await;
        let note = VaultPath::note_path_from("/a");
        let got = prepare(&vault, &note, image(2, 3, 23));
        assert_eq!(got.unwrap_err(), "Clipboard image size mismatch");
    }

    #[tokio::test]
    async fn an_image_with_no_pixels_is_no_image() {
        let vault = crate::test_support::temp_vault("image-paste").await;
        let note = VaultPath::note_path_from("/a");
        assert!(prepare(&vault, &note, image(0, 3, 0)).unwrap().is_none());
    }

    #[tokio::test]
    async fn prepare_links_the_asset_from_the_note() {
        let vault = crate::test_support::temp_vault("image-paste").await;
        let note = VaultPath::note_path_from("/deep/folder/a");
        let paste = prepare(&vault, &note, image(2, 3, 24)).unwrap().unwrap();
        let link = paste.asset_path.relative_link_from_note(&note);
        assert_eq!(paste.markdown, format!("![]({link})"));
        assert!(paste.markdown.starts_with("![](../"), "{}", paste.markdown);
    }

    #[tokio::test]
    async fn save_writes_a_png_the_vault_can_read() {
        let vault = crate::test_support::temp_vault("image-paste").await;
        let note = VaultPath::note_path_from("/a");
        let paste = prepare(&vault, &note, image(2, 3, 24)).unwrap().unwrap();
        let asset = paste.asset_path.clone();
        let markdown = save(vault.clone(), paste).await.unwrap();
        assert!(markdown.starts_with("![]("));
        let file = asset.to_pathbuf(vault.workspace_path());
        let bytes = std::fs::read(file).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (2, 3));
    }
}
