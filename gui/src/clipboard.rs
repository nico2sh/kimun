//! The GUI's one clipboard (ADR 0080): every copy and paste of the window
//! goes through GPUI, the stack the gpui-kit text fields use too. The
//! logic editor gets it as a lent [`Clipboard`] for one call at a time.

use gpui_kit::{App, ClipboardEntry, ClipboardItem, ImageFormat};
use kimun_notes::logic::clipboard::Clipboard;
use kimun_notes::logic::editor::claim::ClipboardImage;

/// The GPUI clipboard, lent for one call. Built around the app context and
/// dropped after the call, because nothing may keep that context.
// Task 3 of the clipboard-seam plan gives the adapter its callers and
// removes these two allows.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct GpuiClipboard<'a>(&'a mut App);

#[cfg_attr(not(test), allow(dead_code))]
impl<'a> GpuiClipboard<'a> {
    pub(crate) fn new(cx: &'a mut App) -> Self {
        Self(cx)
    }
}

impl Clipboard for GpuiClipboard<'_> {
    /// GPUI gives no reason when it has nothing, so an empty or a textless
    /// clipboard reads as `Err(None)`, and the paste says nothing.
    fn read_text(&mut self) -> Result<String, Option<String>> {
        self.0
            .read_from_clipboard()
            .and_then(|item| item.text())
            .ok_or(None)
    }

    /// The first image on the clipboard, decoded to RGBA. A format the
    /// `image` crate cannot decode here, an SVG, or broken bytes give no
    /// image, so the paste falls back to the text.
    fn read_image(&mut self) -> Option<ClipboardImage> {
        let item = self.0.read_from_clipboard()?;
        let image = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        })?;
        let format = match image.format {
            ImageFormat::Png => image::ImageFormat::Png,
            ImageFormat::Jpeg => image::ImageFormat::Jpeg,
            ImageFormat::Webp => image::ImageFormat::WebP,
            ImageFormat::Gif => image::ImageFormat::Gif,
            ImageFormat::Bmp => image::ImageFormat::Bmp,
            ImageFormat::Tiff => image::ImageFormat::Tiff,
            _ => return None,
        };
        let rgba = image::load_from_memory_with_format(&image.bytes, format)
            .ok()?
            .to_rgba8();
        Some(ClipboardImage {
            width: rgba.width() as usize,
            height: rgba.height() as usize,
            rgba: rgba.into_raw(),
        })
    }

    fn write_text(&mut self, text: String) -> Result<(), String> {
        self.0.write_to_clipboard(ClipboardItem::new_string(text));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Image, TestAppContext};

    fn lent<T>(cx: &mut TestAppContext, f: impl FnOnce(&mut dyn Clipboard) -> T) -> T {
        cx.update(|cx| f(&mut GpuiClipboard::new(cx)))
    }

    /// A 2x3 image in `format`, encoded in memory.
    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let rgba = image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]));
        let picture = image::DynamicImage::ImageRgba8(rgba);
        // JPEG has no alpha channel.
        let picture = if format == image::ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(picture.to_rgb8())
        } else {
            picture
        };
        let mut out = Vec::new();
        picture
            .write_to(&mut std::io::Cursor::new(&mut out), format)
            .unwrap();
        out
    }

    fn put_image(cx: &mut TestAppContext, format: ImageFormat, bytes: Vec<u8>) {
        let image = Image::from_bytes(format, bytes);
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
    }

    #[gpui_kit::test]
    fn reads_the_text_the_platform_holds(cx: &mut TestAppContext) {
        cx.write_to_clipboard(ClipboardItem::new_string("hello".into()));
        assert_eq!(lent(cx, |c| c.read_text()), Ok("hello".to_string()));
    }

    #[gpui_kit::test]
    fn an_empty_clipboard_reads_as_nothing_with_no_reason(cx: &mut TestAppContext) {
        assert_eq!(lent(cx, |c| c.read_text()), Err(None));
        assert!(lent(cx, |c| c.read_image()).is_none());
    }

    #[gpui_kit::test]
    fn writes_land_on_the_platform_clipboard(cx: &mut TestAppContext) {
        assert_eq!(lent(cx, |c| c.copy("sel".into(), "copied")), "copied");
        let held = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(held.as_deref(), Some("sel"));
    }

    #[gpui_kit::test]
    fn decodes_each_supported_image_format(cx: &mut TestAppContext) {
        for (gpui, format) in [
            (ImageFormat::Png, image::ImageFormat::Png),
            (ImageFormat::Jpeg, image::ImageFormat::Jpeg),
            (ImageFormat::Gif, image::ImageFormat::Gif),
            (ImageFormat::Webp, image::ImageFormat::WebP),
            (ImageFormat::Bmp, image::ImageFormat::Bmp),
            (ImageFormat::Tiff, image::ImageFormat::Tiff),
        ] {
            put_image(cx, gpui, encoded(format));
            let got = lent(cx, |c| c.read_image());
            let got = got.unwrap_or_else(|| panic!("{format:?} decodes"));
            assert_eq!((got.width, got.height), (2, 3), "{format:?}");
            assert_eq!(got.rgba.len(), 24, "{format:?}");
        }
    }

    #[gpui_kit::test]
    fn an_svg_or_broken_image_is_no_image(cx: &mut TestAppContext) {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"/>"#;
        put_image(cx, ImageFormat::Svg, svg.to_vec());
        assert!(lent(cx, |c| c.read_image()).is_none(), "an svg");
        put_image(cx, ImageFormat::Png, b"not a png".to_vec());
        assert!(lent(cx, |c| c.read_image()).is_none(), "broken bytes");
    }
}
