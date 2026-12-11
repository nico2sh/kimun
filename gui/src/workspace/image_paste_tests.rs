//! UI integration tests for an image pasted in the editor
//! ([`super::Workspace::paste_image`]): a real `Workspace` on a real temp
//! vault, with the clipboard of the GPUI test platform (ADR 0080).
#![cfg(test)]

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ClipboardItem, Image, ImageFormat, TestAppContext};
use kimun_core::nfs::VaultPath;
use tokio::runtime::Runtime;

use super::start_tests::{Started, drive, open_started_with, runtime, vault_start};
use crate::startup::FirstNote;
use crate::test_vault::{TestVault, test_vault};
use kimun_notes::logic::image_paste;

const NOTE: &str = "some text\n";

/// The paste chord in the editor (Cmd-V on macOS, Ctrl-V elsewhere).
const PASTE: &str = if cfg!(target_os = "macos") {
    "cmd-v"
} else {
    "ctrl-v"
};

/// A vault holding one note in a folder, open in the editor.
fn start(cx: &mut TestAppContext, rt: &Runtime) -> (TestVault, Started) {
    start_on(cx, rt, NOTE)
}

/// [`start`] with the note holding `text`.
fn start_on(cx: &mut TestAppContext, rt: &Runtime, text: &str) -> (TestVault, Started) {
    let v = rt.block_on(test_vault(&[("folder/a.md", text)], &[]));
    let s = open_started_with(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("folder/a.md"))),
        v.settings.clone(),
        false,
    );
    drive(rt, cx, |cx| s.text(cx) == text && !s.indexing(cx));
    (v, s)
}

/// Draw a frame: whether an image is painted ready, and the notes of the
/// images that failed.
fn painted(s: &Started, cx: &mut TestAppContext) -> (bool, Vec<String>) {
    cx.update_window(s.handle, |_, window, cx| {
        window.refresh();
        window.render_frame(cx);
    })
    .unwrap();
    let view = cx.read(|cx| s.workspace.read(cx).active_state().editor.clone());
    cx.read(|cx| {
        let painted = view.read(cx).painted.clone();
        let painted = painted.as_ref();
        (
            painted.is_some_and(|p| p.images.iter().any(|i| i.ready)),
            painted
                .map(|p| p.image_notes.iter().map(|(_, n)| n.clone()).collect())
                .unwrap_or_default(),
        )
    })
}

fn press(s: &Started, key: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx)
    })
    .unwrap();
    cx.run_until_parked();
}

/// A 2x3 PNG.
fn png() -> Vec<u8> {
    let rgba = image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn image_item(format: ImageFormat, bytes: Vec<u8>) -> ClipboardItem {
    ClipboardItem::new_image(&Image::from_bytes(format, bytes))
}

/// The attachments that are images, as the vault lists them.
fn pngs(v: &TestVault) -> Vec<VaultPath> {
    v.vault
        .list_attachments()
        .into_iter()
        .filter(|p| p.to_string().ends_with(".png"))
        .collect()
}

#[gpui_kit::test]
fn pasting_a_png_inserts_an_image_embed(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = start(cx, &rt);
    cx.write_to_clipboard(image_item(ImageFormat::Png, png()));
    press(&s, PASTE, cx);
    drive(&rt, cx, |cx| s.text(cx).contains("![]("));
    let text = s.text(cx);
    assert!(
        text.starts_with("![](../"),
        "linked from the folder: {text}"
    );
    assert_eq!(pngs(&v).len(), 1, "the attachment is in the vault");
    assert_eq!(s.flash(cx).as_deref(), Some("image pasted"));
}

/// The pasted image draws at once: the editor lists the vault's
/// attachments again after the save, so the new file resolves without a
/// reopen of the note.
#[gpui_kit::test]
fn a_pasted_image_draws_without_a_reopen(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = start_on(cx, &rt, "\nend\n");
    // The editor listed the attachments for the note before the paste.
    painted(&s, cx);
    cx.write_to_clipboard(image_item(ImageFormat::Png, png()));
    press(&s, PASTE, cx);
    drive(&rt, cx, |cx| s.text(cx).starts_with("![]("));
    // The caret leaves the line, so the line gives way to the image.
    press(&s, "down", cx);
    drive(&rt, cx, |cx| {
        let (ready, notes) = painted(&s, cx);
        ready || !notes.is_empty()
    });
    let (ready, notes) = painted(&s, cx);
    assert!(notes.is_empty(), "{notes:?}");
    assert!(ready);
}

/// Review focus 2: an image the GUI cannot decode pastes the text that
/// came with it, and makes no attachment.
#[gpui_kit::test]
fn pasting_an_svg_pastes_its_text_instead(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = start(cx, &rt);
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#;
    let mut item = image_item(ImageFormat::Svg, svg.as_bytes().to_vec());
    item.entries
        .extend(ClipboardItem::new_string(svg.to_string()).entries);
    cx.write_to_clipboard(item);
    press(&s, PASTE, cx);
    assert!(s.text(cx).starts_with(svg), "{}", s.text(cx));
    assert!(pngs(&v).is_empty());
    assert_eq!(s.flash(cx).as_deref(), Some("pasted"));
}

/// Review focus 4: with nothing on the clipboard the paste says nothing
/// and changes nothing (spec decision 7).
#[gpui_kit::test]
fn pasting_with_an_empty_clipboard_does_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = start(cx, &rt);
    let before = s.flash(cx);
    press(&s, PASTE, cx);
    rt.block_on(tokio::time::sleep(std::time::Duration::from_millis(50)));
    cx.run_until_parked();
    assert_eq!(s.text(cx), NOTE);
    assert_eq!(s.flash(cx), before, "no notice");
    assert!(pngs(&v).is_empty());
}

/// After the open note is closed or deleted, the group shows its "No note
/// open" empty state and does not draw the editor, so a paste there reaches
/// no editor: nothing is pasted and no file is made. A paste that reached
/// `paste_image` with no note anyway says so in the terminal app's words.
#[gpui_kit::test]
fn an_image_paste_with_no_note_open_makes_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = start(cx, &rt);
    s.workspace.update(cx, |workspace, cx| {
        let group = workspace.layout.active_group();
        workspace.empty_group(group, cx);
    });
    cx.run_until_parked();
    assert_eq!(s.placeholder(cx).as_deref(), Some("No note open"));
    cx.write_to_clipboard(image_item(ImageFormat::Png, png()));
    press(&s, PASTE, cx);
    assert_eq!(s.text(cx), "");
    assert!(pngs(&v).is_empty());
    let image = kimun_notes::logic::editor::claim::ClipboardImage {
        width: 1,
        height: 1,
        rgba: vec![1, 2, 3, 4],
    };
    s.workspace.update(cx, |workspace, cx| {
        let group = workspace.layout.active_group();
        let editor = workspace.state(group).unwrap().editor.clone();
        workspace.paste_image(editor, image, cx);
    });
    cx.run_until_parked();
    assert_eq!(s.flash(cx).as_deref(), Some("no note open"));
    assert!(pngs(&v).is_empty());
}

/// Review finding 3: the group's editor is reused for every note it opens.
/// When the user moves to another note while the image is saved, the link
/// goes into neither note, and a flash says so. The attachment stays.
#[gpui_kit::test]
fn a_note_switch_during_the_save_pastes_no_link(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (v, s) = start(cx, &rt);
    rt.block_on(
        v.vault
            .create_note(&VaultPath::new("folder/b.md"), "other\n"),
    )
    .unwrap();
    cx.write_to_clipboard(image_item(ImageFormat::Png, png()));
    // The save waits for the runtime, which runs only in `drive`: the note
    // changes before it ends. Leaving the note empties the group at once.
    press(&s, PASTE, cx);
    s.workspace.update(cx, |workspace, cx| {
        let group = workspace.layout.active_group();
        workspace.empty_group(group, cx);
        workspace.open_note(VaultPath::new("folder/b.md"), cx);
    });
    drive(&rt, cx, |cx| {
        s.text(cx) == "other\n" && s.flash(cx).as_deref() == Some(image_paste::NOTE_CHANGED)
    });
    assert_eq!(s.text(cx), "other\n", "no link in the note shown now");
    let a = rt
        .block_on(v.vault.get_note_text(&VaultPath::new("folder/a.md")))
        .unwrap();
    assert_eq!(a, NOTE, "no link in the note of the paste");
    assert_eq!(pngs(&v).len(), 1, "the attachment is saved");
}
