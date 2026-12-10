pub mod activity_rail;
pub mod ask_composer;
pub mod ask_sources;
pub mod ask_thread;
pub mod attachment_view;
pub mod autocomplete;
pub mod button_row;
pub mod clickable;
pub mod command_palette;
pub mod config_panel;
pub mod dialogs;
pub mod dir_browser;
pub mod drawer;
pub mod drawer_views;
pub mod event_state;
pub mod events;
pub mod expand_chevron;
pub mod file_list;
pub mod footer_bar;
pub mod hint_row;
pub mod hints;
pub mod indexing;
pub mod key_picker;
pub mod markdown_lines;
pub mod note_browser;
pub mod note_reader;
pub mod overlay;
pub mod panel;
pub mod preferences;
pub mod preview_highlight;
pub mod preview_pane;
pub mod query_highlight;
pub mod query_list_panel;
pub mod query_panel;
pub mod query_vars;
pub mod rich_row;
pub mod saved_search_breadcrumb;
pub mod saved_searches_modal;
pub mod search_list;
pub mod sidebar;
pub mod single_line_input;
pub mod sortable;
pub mod text_editor;
pub mod which_key;

use ratatui::Frame;
use ratatui::layout::Rect;

/// How close together two clicks have to be to read as one gesture (a
/// double-click). Shorter than `TypingRun::IDLE`, which measures something
/// else: that is a *pause* (how long before a human stops feeling they are
/// still typing), this is a *deliberate burst*. macOS and Windows default to
/// 500ms, GNOME to 400ms.
pub const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::logic::message::{AppMessage, AppTx};
use crate::settings::themes::Theme;

/// Perform a [`crate::components::search_list::KeyReaction::Yank`]: copy the
/// row's target and name what was copied ("path copied", "tag copied"), or say
/// there was nothing to copy.
///
/// The `None` branch is the point. Silence there is indistinguishable from a
/// clipboard failure or from an unbound key, which is precisely how the missing
/// note-browser yank stayed invisible.
pub fn yank_row(target: Option<search_list::YankTarget>, tx: &AppTx) {
    match target {
        Some(t) => crate::logic::clipboard::with_app_clipboard(|clip| {
            clip.yank(t.text, format!("{} copied", t.noun), tx)
        }),
        None => {
            tx.send(AppMessage::FlashMessage("nothing to copy".into()))
                .ok();
        }
    }
}

/// Centre a popup occupying `percent_x`% × `percent_y`% of `area`.
/// A centered rect of fixed cell size, clamped to `r` — the counterpart to
/// the percentage-based [`centered_rect`] for dialogs with intrinsic sizes.
pub fn fixed_centered_rect(width: u16, height: u16, r: Rect) -> Rect {
    let width = width.min(r.width);
    let height = height.min(r.height);
    Rect {
        x: r.x + (r.width - width) / 2,
        y: r.y + (r.height - height) / 2,
        width,
        height,
    }
}

pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_height = (area.height as u32 * percent_y as u32 / 100) as u16;
    let popup_width = (area.width as u32 * percent_x as u32 / 100) as u16;
    Rect {
        x: area.x + (area.width.saturating_sub(popup_width)) / 2,
        y: area.y + (area.height.saturating_sub(popup_height)) / 2,
        width: popup_width,
        height: popup_height,
    }
}

pub trait Component {
    /// Handle an event. Send `AppMessage`s through `tx` for app-level effects.
    /// Returns whether this component consumed the event.
    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        let _ = (event, tx);
        EventState::NotConsumed
    }

    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool);

    /// Context-sensitive shortcut hints shown in the hints bar when this
    /// component is focused.  Each entry is `(key_display, label)`.
    fn hint_shortcuts(&self) -> Vec<(String, String)> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_rect_is_centered() {
        let area = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 40,
        };
        let r = centered_rect(80, 75, area);
        assert_eq!(r.width, 80);
        assert_eq!(r.height, 30);
        assert_eq!(r.x, 10); // (100 - 80) / 2
        assert_eq!(r.y, 5); // (40 - 30) / 2
    }

    #[test]
    fn centered_rect_does_not_underflow() {
        // Very small area — must not panic.
        let area = Rect {
            x: 0,
            y: 0,
            width: 5,
            height: 5,
        };
        let _ = centered_rect(80, 75, area);
    }
}
