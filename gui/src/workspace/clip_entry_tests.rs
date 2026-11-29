//! UI integration tests for the clip web page dialog: a real `Workspace` on
//! a real temp vault, the dialog driven through the window's keys and
//! pointer. The network is never used: a clip's result is handed to
//! `Workspace::clip_finished` directly.
#![cfg(test)]

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{AppContext as _, ClipboardItem, Entity, TestAppContext};
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_notes::clip::{ClipDestination, ClipOutcome, ClipResult};
use tokio::runtime::Runtime;

use super::clip_entry::{
    CLIP_ENTRY_CHANGE_ID, CLIP_ENTRY_ERROR_ID, CLIP_ENTRY_INPUT_ID, CLIP_ENTRY_PLAIN_ID,
    CLIP_ENTRY_SUGGESTION_ID, CLIP_ENTRY_TOGGLE_ID, CLIP_ENTRY_WIKI_ID, ClipEntryDialog,
};
use super::directory_choice::{choice_row_id, directory_label};
use super::files::{FILES_NEW_CLIP_ID, FILES_NEW_ID, FILES_NEW_QUICK_NOTE_ID, NEW_MENU_LABEL};
use super::modal::ModalKind;
use super::start_tests::{Started, drive, open_started, runtime, vault_start};
use crate::startup::FirstNote;
use crate::test_vault::{TestVault, test_vault};

const ADDRESS: &str = "https://example.com/a-page";

fn path(p: &str) -> VaultPath {
    VaultPath::new(p)
}

fn started(cx: &mut TestAppContext, rt: &Runtime, declared: bool) -> (TestVault, Started) {
    let v = rt.block_on(test_vault(&[("a.md", "alpha"), ("b.md", "beta")], &[]));
    if declared {
        rt.block_on(v.vault.wiki_init(kimun_core::WikiInitOptions::default()))
            .unwrap();
    }
    let s = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(rt, cx, |cx| s.text(cx) == "alpha" && !s.indexing(cx));
    (v, s)
}

fn press(s: &Started, key: &str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

fn click(s: &Started, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx)
    })
    .unwrap();
    cx.run_until_parked();
}

fn present(s: &Started, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn open_dialog(s: &Started, cx: &mut TestAppContext) {
    cx.update_window(s.handle, |_, window, cx| {
        s.workspace
            .update(cx, |w, cx| w.open_clip_entry(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

fn dialog(s: &Started, cx: &gpui_kit::App) -> Entity<ClipEntryDialog> {
    s.workspace
        .read(cx)
        .clip_entry
        .clone()
        .and_then(|d| d.upgrade())
        .expect("the clip dialog is up")
}

fn field(s: &Started, cx: &TestAppContext) -> String {
    cx.read(|cx| dialog(s, cx).read(cx).field(cx))
}

fn open_note(s: &Started, cx: &TestAppContext) -> Option<VaultPath> {
    cx.read(|cx| s.workspace.read(cx).status.note.clone())
}

fn vault_of(s: &Started, cx: &TestAppContext) -> Arc<NoteVault> {
    cx.read(|cx| s.workspace.read(cx).vault().unwrap())
}

fn saved(p: &str) -> Result<ClipResult, kimun_notes::clip::ClipFailure> {
    Ok(ClipResult::Saved(ClipOutcome {
        path: path(p),
        title: "B page".into(),
        words: 250,
    }))
}

fn finish(
    s: &Started,
    vault: Arc<NoteVault>,
    destination: ClipDestination,
    result: Result<ClipResult, kimun_notes::clip::ClipFailure>,
    cx: &mut TestAppContext,
) {
    s.workspace.update(cx, |w, cx| {
        w.clip_finished(&vault, &destination, result, cx)
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_files_new_menu_has_a_clip_row_after_the_quick_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    assert!(
        NEW_MENU_LABEL.to_lowercase().contains("clip"),
        "{NEW_MENU_LABEL}"
    );
    click(&s, FILES_NEW_ID, cx);
    assert!(present(&s, FILES_NEW_CLIP_ID, cx));
    assert!(present(&s, FILES_NEW_QUICK_NOTE_ID, cx));
    click(&s, FILES_NEW_CLIP_ID, cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::ClipWebPage));
}

#[gpui_kit::test]
fn a_https_address_on_the_clipboard_is_offered_and_the_field_starts_empty(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
    open_dialog(&s, cx);
    assert_eq!(field(&s, cx), "");
    assert!(present(&s, CLIP_ENTRY_SUGGESTION_ID, cx));
    click(&s, CLIP_ENTRY_SUGGESTION_ID, cx);
    assert_eq!(field(&s, cx), ADDRESS);
    assert!(!present(&s, CLIP_ENTRY_SUGGESTION_ID, cx));
}

#[gpui_kit::test]
fn tab_fills_the_field_from_the_suggestion(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
    open_dialog(&s, cx);
    press(&s, "tab", cx);
    assert_eq!(field(&s, cx), ADDRESS);
}

#[gpui_kit::test]
fn text_that_is_not_an_address_is_not_offered(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    cx.write_to_clipboard(ClipboardItem::new_string("just some words".into()));
    open_dialog(&s, cx);
    assert!(!present(&s, CLIP_ENTRY_SUGGESTION_ID, cx));
}

#[gpui_kit::test]
fn enter_on_an_empty_field_does_nothing_and_escape_closes(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    open_dialog(&s, cx);
    drive(&rt, cx, |cx| {
        cx.read(|cx| dialog(&s, cx).read(cx).declaration_known())
    });
    press(&s, "enter", cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::ClipWebPage));
    assert_eq!(s.flash(cx), None);
    press(&s, "escape", cx);
    s.settle_dialog(cx);
    assert_eq!(s.shown_modal(cx), None);
}

#[gpui_kit::test]
fn a_vault_without_a_declaration_has_no_toggle(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    open_dialog(&s, cx);
    drive(&rt, cx, |cx| {
        cx.read(|cx| dialog(&s, cx).read(cx).declaration_known())
    });
    assert!(!present(&s, CLIP_ENTRY_TOGGLE_ID, cx));
    let text = cx.read(|cx| dialog(&s, cx).read(cx).copy().to_lowercase());
    assert!(!text.contains("wiki"), "{text}");
}

#[gpui_kit::test]
fn a_wiki_vault_has_the_toggle_once_the_declaration_is_read(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, true);
    open_dialog(&s, cx);
    drive(&rt, cx, |cx| {
        cx.read(|cx| dialog(&s, cx).read(cx).declaration_known())
    });
    assert!(present(&s, CLIP_ENTRY_TOGGLE_ID, cx));
    // Both options show at once, the active one marked, and the key to
    // switch is named.
    assert!(present(&s, CLIP_ENTRY_WIKI_ID, cx));
    assert!(present(&s, CLIP_ENTRY_PLAIN_ID, cx));
    let copy = copy(&s, cx);
    assert!(copy.contains("Wiki source"), "{copy}");
    assert!(copy.contains("Plain note"), "{copy}");
    assert!(copy.contains("F2"), "{copy}");
    assert_eq!(marked(&s, CLIP_ENTRY_WIKI_ID, cx), Some(true));
    assert_eq!(marked(&s, CLIP_ENTRY_PLAIN_ID, cx), Some(false));
    // A click chooses the option clicked; clicking the active one again
    // changes nothing.
    click(&s, CLIP_ENTRY_WIKI_ID, cx);
    assert_eq!(
        cx.read(|cx| dialog(&s, cx).read(cx).destination()),
        ClipDestination::Source
    );
    click(&s, CLIP_ENTRY_PLAIN_ID, cx);
    assert!(matches!(
        cx.read(|cx| dialog(&s, cx).read(cx).destination()),
        ClipDestination::Note { .. }
    ));
    assert_eq!(marked(&s, CLIP_ENTRY_WIKI_ID, cx), Some(false));
    assert_eq!(marked(&s, CLIP_ENTRY_PLAIN_ID, cx), Some(true));
    click(&s, CLIP_ENTRY_PLAIN_ID, cx);
    assert!(matches!(
        cx.read(|cx| dialog(&s, cx).read(cx).destination()),
        ClipDestination::Note { .. }
    ));
    click(&s, CLIP_ENTRY_WIKI_ID, cx);
    assert_eq!(
        cx.read(|cx| dialog(&s, cx).read(cx).destination()),
        ClipDestination::Source
    );
}

/// Whether the option `id` is drawn as the chosen one.
fn marked(s: &Started, id: &'static str, cx: &mut TestAppContext) -> Option<bool> {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        let option = window.find(id);
        option.selected().or(option.checked())
    })
    .unwrap()
}

fn top_of(s: &Started, id: &'static str, cx: &mut TestAppContext) -> f32 {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        f32::from(window.find(id).bounds().origin.y)
    })
    .unwrap()
}

/// The suggestion is under the address field, and under the reason when
/// there is one: the reason stays next to the field.
#[gpui_kit::test]
fn the_suggestion_is_under_the_field_and_the_error(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    let field_top = top_of(&s, CLIP_ENTRY_INPUT_ID, cx);
    let suggestion_top = top_of(&s, CLIP_ENTRY_SUGGESTION_ID, cx);
    assert!(suggestion_top > field_top, "{suggestion_top} > {field_top}");
    let input = cx.read(|cx| dialog(&s, cx).read(cx).input.clone());
    cx.update_window(s.handle, |_, window, cx| {
        input.update(cx, |input, cx| {
            input.set_value("http://example.com/a", window, cx)
        })
    })
    .unwrap();
    press(&s, "enter", cx);
    let error_top = top_of(&s, CLIP_ENTRY_ERROR_ID, cx);
    assert!(error_top > field_top);
    assert!(top_of(&s, CLIP_ENTRY_SUGGESTION_ID, cx) > error_top);
}

#[gpui_kit::test]
fn the_field_has_the_shared_caption(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    open_dialog(&s, cx);
    let found = cx
        .update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find_by_label(kimun_notes::logic::clip_flow::ADDRESS_LABEL)
                .is_some()
        })
        .unwrap();
    assert!(found);
}

/// The Files `New` menu's clip row names the leader sequence, as the
/// sibling rows name their chords.
#[gpui_kit::test]
fn the_new_menu_clip_row_names_its_leader_sequence(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    let hint = cx.read(|cx| {
        let files = s.workspace.read(cx).files.clone().expect("files");
        files.read(cx).clip_hint(cx)
    });
    let hint = hint.expect("a hint");
    assert!(hint.ends_with(" n c"), "{hint}");
    assert!(hint.len() > " n c".len(), "{hint}");
}

/// Enter before the declaration is read must not clip: in a wiki vault it
/// would make a plain note.
#[gpui_kit::test]
fn enter_waits_for_the_declaration(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, true);
    cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
    open_dialog(&s, cx);
    press(&s, "tab", cx);
    assert!(!cx.read(|cx| dialog(&s, cx).read(cx).declaration_known()));
    press(&s, "enter", cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::ClipWebPage));
    assert_eq!(s.flash(cx), None);
}

/// A bad address is refused in the dialog: its reason shows, the text stays,
/// and editing the field clears the reason.
#[gpui_kit::test]
fn a_bad_address_stays_in_the_dialog_with_its_reason(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    let input = cx.read(|cx| dialog(&s, cx).read(cx).input.clone());
    cx.update_window(s.handle, |_, window, cx| {
        input.update(cx, |input, cx| {
            input.set_value("http://example.com/a", window, cx)
        })
    })
    .unwrap();
    press(&s, "enter", cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::ClipWebPage));
    assert_eq!(s.flash(cx), None);
    assert_eq!(field(&s, cx), "http://example.com/a");
    assert!(
        copy(&s, cx).contains("Only https addresses can be clipped"),
        "{}",
        copy(&s, cx)
    );
    press(&s, "x", cx);
    assert!(!copy(&s, cx).contains("Only https"), "{}", copy(&s, cx));
}

#[gpui_kit::test]
fn a_saved_plain_note_opens_in_the_editor(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    let vault = vault_of(&s, cx);
    finish(
        &s,
        vault,
        ClipDestination::Note { folder: path("/") },
        saved("/b.md"),
        cx,
    );
    drive(&rt, cx, |cx| open_note(&s, cx) == Some(path("/b.md")));
    assert_eq!(s.flash(cx).as_deref(), Some("Saved /b (250 words)."));
}

#[gpui_kit::test]
fn a_saved_source_leaves_the_open_note_and_flashes_the_message(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, true);
    let vault = vault_of(&s, cx);
    finish(
        &s,
        vault,
        ClipDestination::Source,
        saved("/sources/b.md"),
        cx,
    );
    drive(&rt, cx, |_| true);
    assert_eq!(open_note(&s, cx), Some(path("a.md")));
    assert_eq!(
        s.flash(cx).as_deref(),
        Some("Saved /sources/b (250 words).")
    );
}

#[gpui_kit::test]
fn a_result_after_a_vault_switch_opens_nothing_and_says_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    let other = rt.block_on(test_vault(&[("b.md", "beta")], &[]));
    finish(
        &s,
        other.vault.clone(),
        ClipDestination::Note { folder: path("/") },
        saved("/b.md"),
        cx,
    );
    drive(&rt, cx, |_| true);
    assert_eq!(open_note(&s, cx), Some(path("a.md")));
    assert_eq!(s.flash(cx), None);
}

fn known(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    drive(rt, cx, |cx| {
        cx.read(|cx| dialog(s, cx).read(cx).declaration_known())
    });
}

fn copy(s: &Started, cx: &TestAppContext) -> String {
    cx.read(|cx| dialog(s, cx).read(cx).copy())
}

/// Open the folder choice, wait for it to load, and pick `dir`.
fn pick_folder(s: &Started, rt: &Runtime, dir: &str, cx: &mut TestAppContext) {
    click(s, CLIP_ENTRY_CHANGE_ID, cx);
    let choice = cx
        .read(|cx| dialog(s, cx).read(cx).choice().cloned())
        .expect("the choice is open");
    drive(rt, cx, |cx| !cx.read(|cx| choice.read(cx).is_loading()));
    let id = choice_row_id(&path(dir));
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx)
    })
    .unwrap();
    cx.run_until_parked();
}

fn started_with_dirs(
    cx: &mut TestAppContext,
    rt: &Runtime,
    declared: bool,
) -> (TestVault, Started) {
    let (v, s) = started(cx, rt, declared);
    rt.block_on(v.vault.create_directory(&path("other")))
        .unwrap();
    (v, s)
}

#[gpui_kit::test]
fn the_change_control_shows_only_for_a_plain_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started_with_dirs(cx, &rt, true);
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    assert!(
        !present(&s, CLIP_ENTRY_CHANGE_ID, cx),
        "a source has no folder"
    );
    click(&s, CLIP_ENTRY_PLAIN_ID, cx);
    assert!(present(&s, CLIP_ENTRY_CHANGE_ID, cx));
}

#[gpui_kit::test]
fn a_chosen_folder_changes_the_saving_in_line(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started_with_dirs(cx, &rt, false);
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    assert!(copy(&s, cx).starts_with("Saving in:"), "{}", copy(&s, cx));
    pick_folder(&s, &rt, "/other", cx);
    let want = format!("Saving in: {}", directory_label(&path("/other")));
    assert!(copy(&s, cx).contains(&want), "{}", copy(&s, cx));
    assert!(cx.read(|cx| dialog(&s, cx).read(cx).choice().is_none()));
}

#[gpui_kit::test]
fn the_request_carries_the_chosen_absolute_folder(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started_with_dirs(cx, &rt, false);
    cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    pick_folder(&s, &rt, "/other", cx);
    press(&s, "tab", cx);
    let request = cx
        .update_window(s.handle, |_, _, cx| {
            dialog(&s, cx).update(cx, |d, cx| d.request(cx))
        })
        .unwrap()
        .expect("a request");
    assert_eq!(request.address, ADDRESS);
    assert_eq!(
        request.destination,
        ClipDestination::Note {
            folder: path("/other")
        }
    );
}

#[gpui_kit::test]
fn f2_toggles_the_destination(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, true);
    open_dialog(&s, cx);
    known(&s, &rt, cx);
    press(&s, "f2", cx);
    assert!(matches!(
        cx.read(|cx| dialog(&s, cx).read(cx).destination()),
        ClipDestination::Note { .. }
    ));
}

#[gpui_kit::test]
fn a_broken_wiki_declaration_shows_its_message_and_keeps_the_plain_note(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = rt.block_on(test_vault(&[("a.md", "alpha"), ("b.md", "beta")], &[]));
    let root = v.workspace.clone().into_path_buf();
    std::fs::create_dir_all(root.join(".kimun")).unwrap();
    std::fs::write(root.join(".kimun").join("wiki.toml"), "not = [valid").unwrap();
    let s = open_started(
        cx,
        vault_start(&v, FirstNote::Note(path("a.md"))),
        v.settings.clone(),
    );
    drive(&rt, cx, |cx| s.text(cx) == "alpha" && !s.indexing(cx));
    open_dialog(&s, cx);
    drive(&rt, cx, |cx| {
        cx.read(|cx| dialog(&s, cx).read(cx).declaration_known())
    });
    // The message shows, with no source and no toggle.
    assert!(present(&s, CLIP_ENTRY_ERROR_ID, cx));
    let text = copy(&s, cx);
    assert!(text.contains("wiki.toml"), "{text}");
    assert!(!present(&s, CLIP_ENTRY_TOGGLE_ID, cx));
    assert!(!text.contains("Wiki source"), "{text}");
    // Typing keeps the message, and Enter makes a plain note request.
    cx.update_window(s.handle, |_, window, cx| {
        let input = dialog(&s, cx).read(cx).input.clone();
        input.update(cx, |input, cx| input.set_value(ADDRESS, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(copy(&s, cx).contains("wiki.toml"));
    let request = cx
        .update_window(s.handle, |_, _, cx| {
            dialog(&s, cx).update(cx, |d, cx| d.request(cx))
        })
        .unwrap()
        .expect("Enter still works for a plain note");
    assert!(matches!(request.destination, ClipDestination::Note { .. }));
}

#[gpui_kit::test]
fn a_clip_that_panics_flashes_the_stopped_message_as_an_error(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    let vault = vault_of(&s, cx);
    cx.update_window(s.handle, |_, _, cx| {
        s.workspace.update(cx, |w, cx| {
            w.run_clip_job(
                async { panic!("forced") },
                vault.clone(),
                ClipDestination::Source,
                cx,
            )
        })
    })
    .unwrap();
    drive(&rt, cx, |cx| {
        s.flash(cx).as_deref() == Some("The clip stopped with an error.")
    });
    assert!(s.flash_is_error(cx));
}

#[gpui_kit::test]
fn the_clipping_message_names_the_host_without_port_or_user_info(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (_v, s) = started(cx, &rt, false);
    let vault = vault_of(&s, cx);
    let request = kimun_notes::logic::clip_flow::ClipRequest {
        address: "https://user:pw@localhost:8443/x".into(),
        destination: ClipDestination::Note { folder: path("/") },
    };
    s.workspace
        .update(cx, |w, cx| w.start_clip(vault, request, cx));
    assert_eq!(s.flash(cx).as_deref(), Some("Clipping localhost…"));
}
