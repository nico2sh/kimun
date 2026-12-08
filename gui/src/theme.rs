//! `ThemeColor` -> GPUI. `Rgb` maps directly; `Ansi` and `Reset` are
//! terminal-relative and have no terminal here, so they get a fixed meaning:
//! the xterm 16-colour palette, the standard 6x6x6 cube and 24-step grey ramp
//! for 16-255, and, for `Reset`, the colour the *token* implies.
//!
//! Two things a naive mapping gets wrong, both handled here:
//! - **Light themes.** A `Reset` background/foreground falls back to a light or
//!   dark pair depending on the theme's *other* explicit colour, never to a
//!   fixed dark pair.
//! - **Selection.** A `Reset` selection background must not collapse into the
//!   background (an invisible selection); it becomes a tint of the foreground
//!   over the background. An explicit selection equal to the background gets
//!   the same treatment.

use gpui_kit::Rgba;
use kimun_notes::logic::editor::markdown::runs::{Role, Run};
use kimun_notes::logic::editor::markdown::{ElementKind, MOD_BOLD, MOD_ITALIC, MOD_STRIKE};
use kimun_notes::logic::editor::overlay::OverlayKind;
use kimun_notes::settings::themes::{Theme, ThemeColor};

/// What a `ThemeColor::Reset` resolves against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Background,
    Foreground,
    SelectionBackground,
}

type Rgb8 = (u8, u8, u8);

const ANSI16: [Rgb8; 16] = [
    (0, 0, 0),
    (205, 0, 0),
    (0, 205, 0),
    (205, 205, 0),
    (0, 0, 238),
    (205, 0, 205),
    (0, 205, 205),
    (229, 229, 229),
    (127, 127, 127),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (92, 92, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

const DARK_BG: Rgb8 = (30, 30, 30);
const DARK_FG: Rgb8 = (220, 220, 220);
const LIGHT_BG: Rgb8 = (250, 250, 250);
const LIGHT_FG: Rgb8 = (30, 30, 30);

/// How far the foreground is mixed into the background for a derived selection.
const SELECTION_MIX: f32 = 0.22;

fn ansi(n: u8) -> Rgb8 {
    match n {
        0..=15 => ANSI16[n as usize],
        16..=231 => {
            let i = n - 16;
            let step = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            (step(i / 36), step((i / 6) % 6), step(i % 6))
        }
        232..=255 => {
            let v = 8 + 10 * (n - 232);
            (v, v, v)
        }
    }
}

/// `None` for `Reset`.
fn explicit(c: &ThemeColor) -> Option<Rgb8> {
    match c {
        ThemeColor::Rgb(r, g, b) => Some((*r, *g, *b)),
        ThemeColor::Ansi(n) => Some(ansi(*n)),
        ThemeColor::Reset => None,
    }
}

/// Perceived brightness, 0.0 (black) ..= 1.0 (white).
fn luma((r, g, b): Rgb8) -> f32 {
    (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
}

fn mix(a: Rgb8, b: Rgb8, t: f32) -> Rgb8 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The theme's plain background and text, with `Reset` filled in from whichever
/// of the two is explicit so a light theme stays light.
fn base(theme: &Theme) -> (Rgb8, Rgb8) {
    match (explicit(&theme.bg), explicit(&theme.fg)) {
        (Some(bg), Some(fg)) => (bg, fg),
        (Some(bg), None) => (bg, if luma(bg) > 0.5 { LIGHT_FG } else { DARK_FG }),
        (None, Some(fg)) => (if luma(fg) > 0.5 { DARK_BG } else { LIGHT_BG }, fg),
        (None, None) => (DARK_BG, DARK_FG),
    }
}

fn resolve(color: &ThemeColor, token: Token, theme: &Theme) -> Rgb8 {
    let (bg, fg) = base(theme);
    let derived_selection = mix(bg, fg, SELECTION_MIX);
    match (explicit(color), token) {
        // An explicit selection identical to the page would be invisible.
        (Some(c), Token::SelectionBackground) if c == bg => derived_selection,
        (Some(c), _) => c,
        // `Reset` means "the terminal's default". The nearest honest equivalent
        // is the theme's own plain background / text colour, never transparent.
        (None, Token::Background) => bg,
        (None, Token::Foreground) => fg,
        (None, Token::SelectionBackground) => derived_selection,
    }
}

fn rgba((r, g, b): Rgb8) -> Rgba {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
}

/// Resolve any theme colour to an opaque GPUI colour.
pub fn to_gpui(color: &ThemeColor, token: Token, theme: &Theme) -> Rgba {
    rgba(resolve(color, token, theme))
}

/// The window background.
pub fn background(theme: &Theme) -> Rgba {
    to_gpui(&theme.bg, Token::Background, theme)
}

/// Primary text.
pub fn foreground(theme: &Theme) -> Rgba {
    to_gpui(&theme.fg, Token::Foreground, theme)
}

/// Background of a selected row or selected text; always distinguishable from
/// [`background`].
pub fn selection_background(theme: &Theme) -> Rgba {
    to_gpui(&theme.selection_bg, Token::SelectionBackground, theme)
}

/// The caret. `Reset` (terminal default) falls back to the bright text colour,
/// as the TUI does for its preview-current highlight.
pub fn caret(theme: &Theme) -> Rgba {
    match theme.cursor {
        ThemeColor::Reset => to_gpui(&theme.fg_bright, Token::Foreground, theme),
        ref c => to_gpui(c, Token::Foreground, theme),
    }
}

/// The vim mode label in the mode line: the colour the TUI footer gives the
/// modal-mode label.
pub fn mode_label(theme: &Theme) -> Rgba {
    to_gpui(&theme.accent, Token::Foreground, theme)
}

/// Secondary text (the mode line's pending-input hint): the TUI footer's hint
/// colour.
pub fn secondary(theme: &Theme) -> Rgba {
    to_gpui(&theme.fg_secondary, Token::Foreground, theme)
}

/// The most contrast muted text needs against the page (WCAG AA's 4.5:1
/// for small text).
const MUTED_CONTRAST: f32 = 4.5;

/// How much quieter than the text muted text stays: its target contrast
/// against the page is at most the text's own contrast divided by this.
const MUTED_STEP: f32 = 1.5;

/// The least contrast muted text keeps against the page, whatever
/// [`MUTED_STEP`] gives: small text read for long stretches needs 3:1.
const MUTED_FLOOR: f32 = 3.0;

/// Quiet information (the find bar's match count and key hints): the TUI
/// find bar's `gray`, while it meets its target contrast against
/// [`background`]. The target is [`MUTED_CONTRAST`], or the text's own
/// contrast divided by [`MUTED_STEP`] when that is less, so muted text
/// stays quieter than the text on a theme with faint text. The target never
/// drops under [`MUTED_FLOOR`]: there muted text sits closer to the text
/// and stays quiet by its size. Every view that shows muted text reads
/// this, not only the facet view. A gray that
/// already meets the target is kept. A fainter gray is moved toward
/// [`foreground`] in small steps until it does, never past the foreground.
/// No theme file changes.
pub fn muted(theme: &Theme) -> Rgba {
    let own = to_gpui(&theme.gray, Token::Foreground, theme);
    let page = background(theme);
    let text = foreground(theme);
    let target = (contrast(text, page) / MUTED_STEP).clamp(MUTED_FLOOR, MUTED_CONTRAST);
    (0..=20)
        .map(|step| mix_rgba(own, text, step as f32 / 20.0))
        .find(|c| contrast(*c, page) >= target)
        .unwrap_or(text)
}

/// The note that stands in for an inline image that cannot be drawn: muted
/// text, secondary to the note's own text.
pub fn image_note(theme: &Theme) -> Rgba {
    muted(theme)
}

/// How far the text is mixed into the page for an image's empty box.
const IMAGE_PLACEHOLDER_MIX: f32 = 0.08;

/// The empty box an inline image takes while its pixels decode: the text
/// faintly over the editor's page, so the room shows without a border or a
/// glyph, in every theme.
pub fn image_placeholder(theme: &Theme) -> Rgba {
    mix_rgba(background(theme), foreground(theme), IMAGE_PLACEHOLDER_MIX)
}

/// A problem the user has to act on (no match, an invalid regex, the armed
/// replace-all confirm): the TUI find bar's `red`.
pub fn error(theme: &Theme) -> Rgba {
    to_gpui(&theme.red, Token::Foreground, theme)
}

/// A check that passed (a free name in the rename and move dialogs): the
/// TUI dialogs' `green`.
pub fn available(theme: &Theme) -> Rgba {
    to_gpui(&theme.green, Token::Foreground, theme)
}

/// A note with unsaved edits (the Footer's save-state dot): the TUI
/// footer's `● modified` colour.
pub fn unsaved(theme: &Theme) -> Rgba {
    to_gpui(&theme.yellow, Token::Foreground, theme)
}

/// A step that replaces something kept (the save-search dialog's
/// "Overwrites …" hint): the TUI dialog's yellow warning.
pub fn caution(theme: &Theme) -> Rgba {
    to_gpui(&theme.yellow, Token::Foreground, theme)
}

/// How far a resting scrollbar thumb sits from the page toward [`muted`].
const SCROLLBAR_THUMB_MIX: f32 = 0.6;

/// A scrollbar's thumb at rest: [`muted`] part way back toward the page, so
/// it shows on every theme without competing with the text.
pub fn scrollbar_thumb(theme: &Theme) -> Rgba {
    mix_rgba(background(theme), muted(theme), SCROLLBAR_THUMB_MIX)
}

/// A scrollbar's thumb under the pointer or held: the full [`muted`].
pub fn scrollbar_thumb_hover(theme: &Theme) -> Rgba {
    muted(theme)
}

/// The hairline that separates docked chrome (the find bar) from the text.
pub fn divider(theme: &Theme) -> Rgba {
    to_gpui(theme.resting_border(), Token::Foreground, theme)
}

/// How far [`divider_faint`] moves the divider toward the page.
const DIVIDER_FAINT_MIX: f32 = 0.5;

/// A fainter hairline: the [`divider`] halfway to the page. The border of a
/// facet chip with no result in view, so its dimming shows.
pub fn divider_faint(theme: &Theme) -> Rgba {
    mix_rgba(divider(theme), background(theme), DIVIDER_FAINT_MIX)
}

// ---- The shell (rail, slot, focus) ----------------------------------------

/// How far the foreground is mixed into the background for a derived hover.
const HOVER_MIX: f32 = 0.08;

/// The rail and slot surface: the TUI's panel background (the page when
/// the theme leaves it to the terminal).
pub fn panel_background(theme: &Theme) -> Rgba {
    to_gpui(&theme.bg_panel, Token::Background, theme)
}

/// How far the foreground is mixed into the panel for a slot's header strip.
const SLOT_HEADER_MIX: f32 = 0.05;

/// A slot's header strip: the panel nudged toward the text colour, so it
/// sits slightly off the view below it in light and dark themes alike.
pub fn slot_header_background(theme: &Theme) -> Rgba {
    let panel = resolve(&theme.bg_panel, Token::Background, theme);
    let tint = match theme.header.as_ref().and_then(explicit) {
        Some(c) => c,
        None => base(theme).1,
    };
    rgba(mix(panel, tint, SLOT_HEADER_MIX))
}

/// The facet strip's least contrast against the page: a faint step off it.
const FACET_STRIP_CONTRAST: f32 = 1.08;

/// The facet strip hover's least contrast against the strip: a clear step.
const FACET_HOVER_CONTRAST: f32 = 1.2;

/// How much text one step of [`lift`] mixes into its base.
const LIFT_STEP: f32 = 0.005;

/// The most text [`lift`] mixes into its base. Past it a fill stops reading
/// as a surface.
const LIFT_MAX: f32 = 0.5;

/// `base` moved toward `toward` in small steps until its contrast against
/// `base` reaches `target`. It always moves at least one step, so the result
/// never equals `base`. It stops at [`LIFT_MAX`].
fn lift(base: Rgba, toward: Rgba, target: f32) -> Rgba {
    let steps = (LIFT_MAX / LIFT_STEP).round() as usize;
    (1..=steps)
        .map(|step| mix_rgba(base, toward, step as f32 * LIFT_STEP))
        .find(|c| contrast(*c, base) >= target)
        .unwrap_or_else(|| mix_rgba(base, toward, LIFT_MAX))
}

/// The header strip of a facet view piece (its crumbs row). It starts from
/// [`background`], the surface the view sits on, and moves toward
/// [`foreground`] until it has [`FACET_STRIP_CONTRAST`] against it. So it is
/// a faint step off the view in every theme, light or dark, whatever the
/// panel colour is. A search, so a caller takes it once per frame.
pub fn facet_strip_background(theme: &Theme) -> Rgba {
    lift(background(theme), foreground(theme), FACET_STRIP_CONTRAST)
}

/// A pointer on a control on the facet strip: the strip moved toward
/// [`foreground`] until it has [`FACET_HOVER_CONTRAST`] against the strip.
/// A search, so a caller takes it once per frame.
pub fn facet_strip_hover(theme: &Theme) -> Rgba {
    lift(
        facet_strip_background(theme),
        foreground(theme),
        FACET_HOVER_CONTRAST,
    )
}

/// A control while it is pressed: its `hover` fill one more step toward
/// [`foreground`], the same step a derived hover takes from the panel.
pub fn pressed_background(hover: Rgba, theme: &Theme) -> Rgba {
    mix_rgba(hover, foreground(theme), HOVER_MIX)
}

/// The focused panel's edge and the active rail view's marker: the TUI's
/// focused-border colour.
pub fn focus_border(theme: &Theme) -> Rgba {
    to_gpui(&theme.focus_border, Token::Foreground, theme)
}

/// The least contrast a focus ring keeps against the page (WCAG's 3:1 for
/// what marks a control's state).
const FOCUS_RING_CONTRAST: f32 = 3.0;

/// The focus ring around a tab stop: [`focus_border`] while it keeps
/// [`FOCUS_RING_CONTRAST`] against [`background`] and against the facet
/// strip ([`facet_strip_background`]), where some stops sit. A theme whose
/// focus colour is fainter gets it moved toward [`foreground`] in small
/// steps until it does (or the foreground itself, as the last step).
pub fn focus_ring(theme: &Theme) -> Rgba {
    let own = focus_border(theme);
    let page = background(theme);
    let strip = facet_strip_background(theme);
    let text = foreground(theme);
    (0..=10)
        .map(|step| mix_rgba(own, text, step as f32 / 10.0))
        .find(|c| {
            contrast(*c, page) >= FOCUS_RING_CONTRAST && contrast(*c, strip) >= FOCUS_RING_CONTRAST
        })
        .unwrap_or(text)
}

/// WCAG relative luminance of an sRGB colour.
pub(crate) fn luminance(c: Rgba) -> f32 {
    let lin = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// The WCAG contrast ratio of two opaque colours, from 1 to 21.
pub(crate) fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Bright text: the rail cell under the keyboard cursor.
pub fn bright(theme: &Theme) -> Rgba {
    to_gpui(&theme.fg_bright, Token::Foreground, theme)
}

/// A pointer or cursor sitting on a control: the theme's soft background,
/// or a tint of the text over the page when that would not show (left to
/// the terminal, or equal to the panel it sits on).
pub fn hover_background(theme: &Theme) -> Rgba {
    let panel = resolve(&theme.bg_panel, Token::Background, theme);
    match explicit(&theme.bg_soft) {
        Some(soft) if soft != panel => rgba(soft),
        _ => {
            let (_, fg) = base(theme);
            rgba(mix(panel, fg, HOVER_MIX))
        }
    }
}

/// How far the accent is mixed into the panel for a selected item.
const SELECTED_MIX: f32 = 0.2;

/// A selected item's fill (the rail's shown view): the panel tinted toward
/// the focus colour, so it reads as chosen, not as hovered.
pub fn selected_background(theme: &Theme) -> Rgba {
    let panel = resolve(&theme.bg_panel, Token::Background, theme);
    let accent = resolve(
        theme.selected.as_ref().unwrap_or(&theme.focus_border),
        Token::Foreground,
        theme,
    );
    rgba(mix(panel, accent, SELECTED_MIX))
}

// ---- The which-key popup -------------------------------------------------------

/// A key in the which-key popup (the pressed keys, each row's key): the
/// TUI's which-key keycap colour.
pub fn key_cap(theme: &Theme) -> Rgba {
    to_gpui(&theme.yellow, Token::Foreground, theme)
}

/// A row of the which-key popup that opens a group rather than running a
/// command: the TUI's which-key group colour.
pub fn key_group(theme: &Theme) -> Rgba {
    to_gpui(&theme.aqua, Token::Foreground, theme)
}

// ---- The kit's own theme ------------------------------------------------------

/// Give the kit's components (the command palette's dialog, its filter
/// input, its rows) kimün's colours instead of the kit's stock white. Only
/// the roles the GUI's kit-drawn surfaces read are set; the rest keep the
/// kit's values.
pub fn apply_to_kit(theme: &Theme, kit: &mut gpui_kit::component::Theme) {
    apply_ui_family(kit, crate::ui_font::family());
    let surface = panel_background(theme);
    let text = foreground(theme);
    let hover = hover_background(theme);
    let focus = focus_border(theme);
    // One tone for the dialog frame and its list (`popover`), so no seam shows
    // where the frame is taller than the rows: the panel surface, as the slots.
    kit.background = surface.into();
    kit.foreground = text.into();
    kit.popover = surface.into();
    kit.popover_foreground = text.into();
    kit.border = divider(theme).into();
    kit.input = divider(theme).into();
    kit.muted = hover.into();
    kit.muted_foreground = muted(theme).into();
    kit.accent = hover.into();
    kit.accent_foreground = text.into();
    kit.secondary = hover.into();
    kit.secondary_foreground = text.into();
    kit.primary = focus.into();
    kit.primary_foreground = background(theme).into();
    kit.ring = focus.into();
    // A focused kit input gets a ring colour border; the kit's extra tinted ring around
    // it reads as a doubled border. Keep the border only.
    kit.focus_ring = false;
    kit.selection = selection_background(theme).into();
    kit.caret = caret(theme).into();
    kit.list_even = surface.into();
    kit.list_hover = hover.into();
    kit.list_active = selected_background(theme).into();
    kit.list_active_border = focus.into();
    kit.secondary_hover = hover.into();
    kit.secondary_active = selected_background(theme).into();
    // Tabs (LINKS' segmented control): the bar sits on the panel, the segmented
    // track is the soft background, the active segment the selected tint.
    kit.tab_bar = surface.into();
    kit.tab_bar_segmented = hover.into();
    kit.tab_active = selected_background(theme).into();
    kit.tab_foreground = muted(theme).into();
    kit.tab_active_foreground = bright(theme).into();
    // The notification toasts (the flashes, N1): their icon takes the kind's
    // colour, the card the `popover` surface with the `border` hairline, the
    // message the `foreground`, its close button the ghost Button's roles.
    kit.danger = error(theme).into();
    kit.warning = caution(theme).into();
    kit.info = accent(theme).into();
    kit.success = available(theme).into();
    // The default Button (the attachment view's `Open externally`, the
    // dialogs' Cancel, the CFG view's `Theme…` / `Preferences…`): its fill,
    // label, hover and press; its border is the `input` role above. Its
    // fill is the panel surface, so on the editor's page it reads as a
    // control, in a dialog as the dialog's own tone.
    kit.button = surface.into();
    kit.button_foreground = text.into();
    kit.button_hover = hover.into();
    kit.button_active = selected_background(theme).into();
    // The ghost Button (the search browser's `?`) and its tooltip read only
    // roles mapped above: `secondary_foreground`, hover `accent` /
    // `accent_foreground`, press `button_active`; the tooltip `popover`,
    // `popover_foreground`, `border` and `muted_foreground`.
    // The kit Switch (the sort dialog's "Folders first"): checked, the
    // `primary` role above; off, its track; the thumb the page colour, so it
    // reads on both.
    kit.switch = muted(theme).into();
    kit.switch_thumb = background(theme).into();
    // The kit Select (the properties form's Type, the sort dialog's Sort by
    // and Order) reads only roles mapped
    // above: its trigger `input` / `background` / `foreground` / `ring`, its
    // menu `popover` / `popover_foreground`, its rows `accent`, `list_hover`,
    // `list_active`, `selection` and `muted_foreground`.
    // The primary Button (the file dialogs' commit, the setup assistant's
    // Next and Finish) and the danger Button (the assistant's Quit and
    // Discard): kimün's focus and error colours, the label on the page
    // colour, hover and press a step toward the page.
    let page = background(theme);
    let (hovered, pressed) = (0.15, 0.3);
    kit.button_primary = focus.into();
    kit.button_primary_foreground = page.into();
    kit.button_primary_hover = mix_rgba(focus, page, hovered).into();
    kit.button_primary_active = mix_rgba(focus, page, pressed).into();
    let danger = error(theme);
    kit.button_danger = danger.into();
    kit.button_danger_foreground = page.into();
    kit.button_danger_hover = mix_rgba(danger, page, hovered).into();
    kit.button_danger_active = mix_rgba(danger, page, pressed).into();
    // The kit's TitleBar (the window's bar, M10a): its surface and hairline,
    // and the close control, which is the danger colour under the pointer
    // with its glyph on the page colour (its other controls read the
    // `foreground` / `secondary_*` roles above).
    kit.title_bar = surface.into();
    kit.title_bar_border = divider(theme).into();
    kit.danger_foreground = page.into();
    kit.danger_active = mix_rgba(danger, page, pressed).into();
    // The kit Radio (the setup assistant's Editor backend and Updates
    // choices, Preferences' sort and backend choices) reads only roles mapped
    // above: checked `primary` with its mark `primary_foreground`, unchecked
    // `input` (border and fill), the label `foreground`, a disabled label
    // `muted_foreground`, and the focus `ring`.
    // The kit Checkbox (Preferences' update check, the sort dialog's "save
    // as default") reads the same roles:
    // checked `primary` with its tick `primary_foreground`, unchecked the
    // `input` border on `input_background()` (derived from `input` and
    // `background`), the label `foreground`, a disabled label
    // `muted_foreground`, the focus `ring`.
    // The kit scrollbar (the scroll panes and the editor): no track, the
    // thumb a quiet gray that firms up under the pointer.
    kit.scrollbar = gpui_kit::transparent_black();
    kit.scrollbar_thumb = scrollbar_thumb(theme).into();
    kit.scrollbar_thumb_hover = scrollbar_thumb_hover(theme).into();
    // The kit Spinner (Preferences' reindex progress panel, and every
    // Button's `loading`) is an Icon drawn in the text colour it is given,
    // else the kit `foreground`: mapped above.
}

/// The UI family (Inter, [`crate::ui_font`]) on the kit theme, which the
/// kit's window root sets on the whole window. `None` (not registered) keeps
/// the kit's own family, the system UI font. The monospace family is left
/// alone: the Edit surface and code-like runs keep it.
pub fn apply_ui_family(
    kit: &mut gpui_kit::component::Theme,
    family: Option<gpui_kit::SharedString>,
) {
    if let Some(family) = family {
        kit.font_family = family;
    }
}

// ---- FILES rows --------------------------------------------------------------

/// The open-note marker and the `Create:` row: the TUI's accent.
pub fn accent(theme: &Theme) -> Rgba {
    to_gpui(&theme.accent, Token::Foreground, theme)
}

/// A link drawn outside the editor (a wikilink in a property value): the
/// colour the editor gives a `[[wikilink]]`.
pub fn link(theme: &Theme) -> Rgba {
    role_style(Role::Element(ElementKind::WikiLink), theme).fg
}

/// A folder's glyph and name: the TUI's directory colour.
pub fn directory(theme: &Theme) -> Rgba {
    to_gpui(&theme.color_directory, Token::Foreground, theme)
}

/// A journal entry's date line: the TUI's journal-date colour.
pub fn journal_date(theme: &Theme) -> Rgba {
    to_gpui(&theme.color_journal_date, Token::Foreground, theme)
}

/// A query's match in the search browser's preview: the colour the editor
/// gives the same needles once the note opens (the TUI's search match).
pub fn search_match(theme: &Theme) -> Rgba {
    to_gpui(&theme.color_search_match, Token::Foreground, theme)
}

/// A tag's glyph and name in TAGS: the colour a `#tag` has in the editor.
pub fn tag(theme: &Theme) -> Rgba {
    to_gpui(&theme.color_tag, Token::Foreground, theme)
}

// ---- Edit surface: Role -> style --------------------------------------------

/// How one run of the **Editor frame** paints: the GPUI counterpart of the
/// TUI's ratatui `Style` (`tui/src/components/text_editor/markdown_style.rs`
/// `role_style` + `view.rs` `run_style`), whose semantics it mirrors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellStyle {
    pub fg: Rgba,
    /// `None` = the page background shows through.
    pub bg: Option<Rgba>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// How far a dimmed (completed-task) foreground is pulled toward the page.
const DIM_MIX: f32 = 0.45;

pub(crate) fn fg_of(c: &ThemeColor, theme: &Theme) -> Rgba {
    to_gpui(c, Token::Foreground, theme)
}

/// A background colour; `Reset` means "no background of its own".
fn bg_of(c: &ThemeColor, theme: &Theme) -> Option<Rgba> {
    match c {
        ThemeColor::Reset => None,
        c => Some(to_gpui(c, Token::Background, theme)),
    }
}

/// The style a [`Role`] paints with (mirror of the TUI's `role_style`).
/// The color of a markdown sigil (`Role::Sigil`). The footnote peek heading
/// draws in it too.
pub(crate) fn sigil_color(theme: &Theme) -> Rgba {
    fg_of(&theme.gray, theme)
}

fn role_style(role: Role, theme: &Theme) -> CellStyle {
    let mut s = CellStyle {
        fg: foreground(theme),
        bg: None,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
    };
    match role {
        Role::Plain | Role::CodeText | Role::CodeBoxPad => {}
        Role::Sigil | Role::Revealed | Role::Rule | Role::ElementSigil(_) => {
            s.fg = sigil_color(theme);
        }
        Role::BlockquoteBar => s.fg = fg_of(&theme.blockquote_bar, theme),
        Role::FrontmatterTitle | Role::FrontmatterText => {
            s.fg = fg_of(&theme.fg_secondary, theme);
        }
        Role::Element(kind) => match kind {
            // Weight only: the GUI has a real bold face, so no colour cue
            // (the TUI needs one; a terminal cell can't always embolden).
            ElementKind::Bold => s.bold = true,
            ElementKind::Italic => {
                s.fg = fg_of(&theme.fg_secondary, theme);
                s.italic = true;
            }
            ElementKind::Strikethrough => {
                s.fg = fg_of(&theme.fg_secondary, theme);
                s.strike = true;
            }
            ElementKind::InlineCode => {
                s.fg = fg_of(theme.code_color(), theme);
                s.bg = bg_of(&theme.bg_soft, theme);
            }
            ElementKind::Link => {
                s.fg = fg_of(theme.link_color(), theme);
                s.underline = true;
            }
            ElementKind::Image => {
                s.fg = fg_of(theme.link_color(), theme);
                s.italic = true;
            }
            ElementKind::HeadingH1 => {
                s.fg = fg_of(theme.heading_color(), theme);
                s.bold = true;
            }
            ElementKind::HeadingH2 => s.fg = fg_of(theme.heading_color(), theme),
            ElementKind::HeadingH3 => {
                s.fg = fg_of(&theme.yellow, theme);
                s.bold = true;
            }
            ElementKind::Blockquote => s.fg = fg_of(&theme.fg_secondary, theme),
            ElementKind::WikiLink => {
                s.fg = fg_of(&theme.blue, theme);
                s.underline = true;
            }
            ElementKind::Label => {
                s.fg = fg_of(&theme.color_tag, theme);
                s.bold = true;
            }
            // A footnote reads as a quiet label: link colour, no underline.
            ElementKind::FootnoteMarker | ElementKind::FootnoteDefinition => {
                s.fg = fg_of(theme.link_color(), theme);
            }
        },
    }
    s
}

/// The style a [`Run`] paints with: role + emphasis mask, then the code-box
/// background, then each overlay in stacking order (mirror of the TUI's
/// `run_style` / `overlay_style`).
pub fn run_style(run: &Run, theme: &Theme) -> CellStyle {
    let mut s = role_style(run.role, theme);
    s.bold |= run.mods & MOD_BOLD != 0;
    s.italic |= run.mods & MOD_ITALIC != 0;
    s.strike |= run.mods & MOD_STRIKE != 0;
    if run.code_box {
        s.bg = bg_of(&theme.code_bg, theme);
    }
    let mut dim = false;
    for kind in run.overlays.iter() {
        match kind {
            OverlayKind::BrokenFootnote => s.fg = error(theme),
            OverlayKind::TaskBox => s.fg = fg_of(&theme.accent, theme),
            OverlayKind::TaskDone => {
                dim = true;
                s.strike = true;
            }
            OverlayKind::Needle | OverlayKind::Match => {
                s.fg = fg_of(&theme.color_search_match, theme);
                s.bold = true;
            }
            OverlayKind::Selection | OverlayKind::CurrentMatch => {
                s.bg = Some(selection_background(theme));
            }
            OverlayKind::Preview => s.bg = bg_of(&theme.color_replace_preview, theme),
            // Clickable cells, for the pointer (`RowPaint::targets`); no ink.
            OverlayKind::FollowTarget => {}
            OverlayKind::PreviewCurrent => {
                // The match about to be replaced: inverse video in the search
                // accent, so it stands apart from the other previewed matches
                // (which share the preview background) at a glance.
                let (bg, _) = base(theme);
                s.bg = Some(fg_of(&theme.color_search_match, theme));
                s.fg = rgba(bg);
                s.bold = true;
            }
        }
    }
    // A terminal's DIM applies to whatever foreground the cell ends with.
    if dim {
        let (bg, _) = base(theme);
        s.fg = mix_rgba(s.fg, rgba(bg), DIM_MIX);
    }
    s
}

/// `a` moved toward `b` by `t` (0 to 1), opaque: `b` at alpha `t` drawn
/// over the opaque `a`.
pub fn mix_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: 1.0,
    }
}

/// `from` moved toward `to` by `amount`, in a straight line through every
/// channel, alpha included. The amount is held between 0 and 1. A color that
/// fades in or out (the focus indicator) is a mix of its two ends.
pub fn fade_between(from: Rgba, to: Rgba, amount: f32) -> Rgba {
    let t = amount.clamp(0.0, 1.0);
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba {
        r: m(from.r, to.r),
        g: m(from.g, to.g),
        b: m(from.b, to.b),
        a: m(from.a, to.a),
    }
}

/// The theme the window is drawn in, shared by every view: they read it
/// when they render ([`current`]) instead of keeping a copy, so a theme
/// change is one [`set_current`] and no view can be left on the old one.
struct AppTheme(std::sync::Arc<Theme>);

impl gpui_kit::Global for AppTheme {}

/// Make `theme` the one every view draws in, and redraw the window. Cached
/// views follow through [`observe`]. Needs the kit initialised; the kit's
/// own component colours are the caller's ([`apply_to_kit`]).
pub(crate) fn set_current(cx: &mut gpui_kit::App, theme: Theme) {
    cx.set_global(AppTheme(std::sync::Arc::new(theme)));
}

/// The theme in effect. Cheap to take (a shared pointer); take it once per
/// render and borrow from it. The default theme before [`set_current`] has
/// run (a view built outside the app, in a test).
pub(crate) fn current(cx: &gpui_kit::App) -> std::sync::Arc<Theme> {
    cx.try_global::<AppTheme>()
        .map(|t| t.0.clone())
        .unwrap_or_default()
}

/// Redraw `view` whenever the theme changes. Only for a view the window
/// keeps cached (it is not drawn again when its parent is): every other
/// view reads [`current`] as it renders.
pub(crate) fn observe<T: 'static>(cx: &mut gpui_kit::Context<T>) -> gpui_kit::Subscription {
    cx.observe_global::<AppTheme>(|_, cx| cx.notify())
}

#[cfg(test)]
mod tests {
    use gpui_kit::Rgba;

    fn colour(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    #[test]
    fn fade_between_returns_each_end_at_the_limits() {
        let (from, to) = (colour(0.1, 0.2, 0.3, 1.0), colour(0.9, 0.8, 0.7, 0.5));
        assert_eq!(super::fade_between(from, to, 0.0), from);
        assert_eq!(super::fade_between(from, to, 1.0), to);
    }

    #[test]
    fn fade_between_is_halfway_at_one_half() {
        let black = colour(0.0, 0.0, 0.0, 1.0);
        let white = colour(1.0, 1.0, 1.0, 1.0);
        assert_eq!(
            super::fade_between(black, white, 0.5),
            colour(0.5, 0.5, 0.5, 1.0)
        );
    }

    #[test]
    fn fade_between_limits_the_amount() {
        let (from, to) = (colour(0.1, 0.2, 0.3, 1.0), colour(0.9, 0.8, 0.7, 1.0));
        assert_eq!(super::fade_between(from, to, -1.0), from);
        assert_eq!(super::fade_between(from, to, 2.0), to);
    }

    #[test]
    fn fade_between_moves_alpha_too() {
        let color = colour(0.2, 0.4, 0.6, 0.8);
        let clear = Rgba { a: 0.0, ..color };
        let half = super::fade_between(clear, color, 0.5);
        assert_eq!((half.r, half.g, half.b), (0.2, 0.4, 0.6));
        assert!((half.a - 0.4).abs() < 1e-6);
    }

    use super::*;

    /// Muted text reads at its target against the page in every built-in
    /// theme, with no theme file changed: 4.5:1, or the text's own
    /// contrast divided by 1.5 when that is less, but never under 3:1. A gray that is too faint
    /// moves toward the text colour. The text colour itself always meets
    /// the target, so the fallback is never needed past it.
    #[test]
    fn muted_text_reaches_its_target_in_every_builtin_theme() {
        for t in Theme::builtins() {
            let page = background(&t);
            let ratio = contrast(muted(&t), page);
            let best = contrast(foreground(&t), page);
            let target = (best / 1.5).clamp(3.0, 4.5);
            assert!(
                ratio >= target || muted(&t) == foreground(&t),
                "{}: {ratio:.2} under {target:.2}",
                t.name
            );
        }
    }

    /// An image's empty box shows against the editor's page in every theme,
    /// yet stays quieter than the text; a failed image's note is muted text.
    #[test]
    fn the_image_placeholder_shows_on_the_page_in_every_builtin_theme() {
        for t in Theme::builtins() {
            let page = background(&t);
            let fill = image_placeholder(&t);
            assert_ne!(fill, page, "{}", t.name);
            assert!(
                contrast(fill, page) < contrast(foreground(&t), page),
                "{}",
                t.name
            );
            assert_eq!(image_note(&t), muted(&t));
        }
    }

    /// Muted text never drops under 3:1 against the page, the floor for
    /// small text that is read for long stretches. A theme with faint text
    /// gets a muted colour closer to its text instead.
    #[test]
    fn muted_text_keeps_three_to_one_in_every_builtin_theme() {
        for t in Theme::builtins() {
            let ratio = contrast(muted(&t), background(&t));
            assert!(ratio >= 3.0, "{}: {ratio:.2}", t.name);
        }
    }

    /// Muted text stays a step quieter than the text: at 1.5:1 or more
    /// against it on every built-in theme whose text has 6.75:1 or more
    /// against the page, and never the text colour itself on a theme whose
    /// text has 3:1 or more.
    ///
    /// Exception: Material. Its own gray already has 4.5:1 against the
    /// page, so it is kept as the theme draws it, and it sits at 1.46:1
    /// from the text. Changing it would mean overriding a gray that passes.
    #[test]
    fn muted_stays_visibly_quieter_than_the_foreground_when_the_theme_allows() {
        const OWN_GRAY_KEPT: [&str; 1] = ["Material"];
        let mut close = Vec::new();
        for t in Theme::builtins() {
            let page = background(&t);
            let text = foreground(&t);
            let best = contrast(text, page);
            if best >= 6.75 {
                let apart = contrast(muted(&t), text);
                if apart < 1.5 {
                    close.push(t.name.clone());
                }
            }
            if best >= 3.0 {
                assert_ne!(muted(&t), text, "{}", t.name);
            }
        }
        assert_eq!(close, OWN_GRAY_KEPT, "too close to the text");
    }

    /// A gray that already reads is the theme's own, unchanged.
    #[test]
    fn muted_keeps_the_theme_gray_when_it_already_passes() {
        let t = Theme {
            bg: ThemeColor::Rgb(255, 255, 255),
            fg: ThemeColor::Rgb(0, 0, 0),
            gray: ThemeColor::Rgb(100, 100, 100),
            ..Theme::default()
        };
        assert!(contrast(to_gpui(&t.gray, Token::Foreground, &t), background(&t)) >= 4.5);
        assert_eq!(muted(&t), rgba((100, 100, 100)));
        for t in Theme::builtins() {
            let own = to_gpui(&t.gray, Token::Foreground, &t);
            if contrast(own, background(&t)) >= 4.5 {
                assert_eq!(muted(&t), own, "{}", t.name);
            }
        }
    }

    /// The scrollbar thumb shows on every built-in theme, on the page and on
    /// the panel surface, and firms up under the pointer.
    #[test]
    fn the_scrollbar_thumb_shows_on_every_builtin_theme() {
        for t in Theme::builtins() {
            let (rest, hover) = (scrollbar_thumb(&t), scrollbar_thumb_hover(&t));
            for under in [background(&t), panel_background(&t)] {
                let c = contrast(rest, under);
                assert!(c >= 1.5, "{}: {c:.3}", t.name);
                assert!(contrast(hover, under) > c, "{}", t.name);
            }
        }
    }

    /// The dialog surface reads the kit's per-component tokens, not its
    /// colours: `Theme::update` must carry kimün's panel surface (the dialog's one tone) to both.
    #[gpui_kit::test]
    fn the_kit_dialog_surface_takes_the_panel_surface(cx: &mut gpui_kit::TestAppContext) {
        let t = theme(
            ThemeColor::Rgb(10, 20, 30),
            ThemeColor::Rgb(200, 200, 200),
            ThemeColor::Rgb(60, 60, 90),
        );
        let want: gpui_kit::Hsla = panel_background(&t).into();
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::update(cx, |kit| apply_to_kit(&t, kit));
            let kit = gpui_kit::component::Theme::global(cx);
            assert_eq!(kit.background, want);
            assert_eq!(kit.tokens.background.color, want);
            // The tab bar follows too (it reads its own colours, not the page's).
            assert_eq!(kit.tab_bar, want);
            assert_eq!(kit.tokens.tab_bar.color, want);
            assert_eq!(kit.tab_active_foreground, bright(&t).into());
            // The Select (the properties form's Type): trigger, menu, rows.
            let hsla = |c: Rgba| -> gpui_kit::Hsla { c.into() };
            assert_eq!(kit.input, hsla(divider(&t)));
            assert_eq!(kit.ring, hsla(focus_border(&t)));
            assert_eq!(kit.popover, want);
            assert_eq!(kit.popover_foreground, hsla(foreground(&t)));
            assert_eq!(kit.accent, hsla(hover_background(&t)));
            assert_eq!(kit.list_hover, hsla(hover_background(&t)));
            assert_eq!(kit.list_active, hsla(selected_background(&t)));
            assert_eq!(kit.selection, hsla(selection_background(&t)));
            assert_eq!(kit.muted_foreground, hsla(muted(&t)));
            // The default Button, through its tokens (what it paints with).
            assert_eq!(kit.tokens.button.color, want);
            assert_eq!(kit.button_foreground, hsla(foreground(&t)));
            assert_eq!(kit.tokens.button_hover.color, hsla(hover_background(&t)));
            assert_eq!(
                kit.tokens.button_active.color,
                hsla(selected_background(&t))
            );
            // The ghost Button and its tooltip (the search browser's `?`).
            assert_eq!(kit.secondary_foreground, hsla(foreground(&t)));
            assert_eq!(kit.tokens.accent.color, hsla(hover_background(&t)));
            assert_eq!(kit.accent_foreground, hsla(foreground(&t)));
            assert_eq!(kit.tokens.popover.color, want);
            assert_eq!(kit.border, hsla(divider(&t)));
            // The Switch (the sort dialog's "Folders first"), through its
            // tokens: on is `primary`, off the track, and the thumb.
            assert_eq!(kit.tokens.primary.color, hsla(focus_border(&t)));
            assert_eq!(kit.tokens.switch.color, hsla(muted(&t)));
            assert_eq!(kit.tokens.switch_thumb.color, hsla(background(&t)));
            // The notification toasts: the kinds' icons, the card's surface
            // and hairline (the card reads `tokens.popover`), the message.
            assert_eq!(kit.info, hsla(accent(&t)));
            assert_eq!(kit.success, hsla(available(&t)));
            assert_eq!(kit.warning, hsla(caution(&t)));
            assert_eq!(kit.danger, hsla(error(&t)));
            // The window's title bar: the surface and hairline, and the
            // close control's danger roles.
            assert_eq!(kit.title_bar, hsla(panel_background(&t)));
            assert_eq!(kit.title_bar_border, hsla(divider(&t)));
            assert_eq!(kit.danger_foreground, hsla(background(&t)));
            // The scrollbar, through its tokens: no track, the thumb at rest
            // and under the pointer.
            assert_eq!(kit.scrollbar.a, 0.);
            assert_eq!(kit.tokens.scrollbar_thumb.color, hsla(scrollbar_thumb(&t)));
            assert_eq!(
                kit.tokens.scrollbar_thumb_hover.color,
                hsla(scrollbar_thumb_hover(&t))
            );
            assert_eq!(kit.tokens.popover.color, want);
            assert_eq!(kit.border, hsla(divider(&t)));
            assert_eq!(kit.foreground, hsla(foreground(&t)));
            // The primary and danger Buttons (the setup assistant's Next /
            // Finish, Quit / Discard), through their tokens.
            assert_eq!(kit.tokens.button_primary.color, hsla(focus_border(&t)));
            assert_eq!(kit.button_primary_foreground, hsla(background(&t)));
            assert_ne!(
                kit.tokens.button_primary_hover.color,
                hsla(focus_border(&t))
            );
            assert_eq!(kit.tokens.button_danger.color, hsla(error(&t)));
            assert_eq!(kit.button_danger_foreground, hsla(background(&t)));
            // The Radio (the assistant's small choices): checked, unchecked,
            // its mark and a disabled label.
            assert_eq!(kit.tokens.primary.color, hsla(focus_border(&t)));
            assert_eq!(kit.primary_foreground, hsla(background(&t)));
            assert_eq!(kit.input, hsla(divider(&t)));
            assert_eq!(kit.muted_foreground, hsla(muted(&t)));
            // The Checkbox (Preferences' update check, the sort dialog's
            // "save as default"): checked fill and
            // its tick, the unchecked box (border `input`, fill derived
            // from `input` / `background`), the label and a disabled one.
            assert_eq!(kit.primary, hsla(focus_border(&t)));
            assert_eq!(kit.foreground, hsla(foreground(&t)));
            assert_eq!(kit.background, hsla(panel_background(&t)));
            assert_ne!(
                kit.input_background(),
                hsla(focus_border(&t)),
                "the empty box never reads as checked"
            );
            // The Spinner (Preferences' reindex progress): its icon falls
            // back to the kit's `foreground`.
            assert_eq!(kit.foreground, hsla(foreground(&t)));
            // No UI font registered in a test process (the stub text system
            // installs nothing): the kit keeps its own family.
            assert_eq!(crate::ui_font::family(), None);
            assert_ne!(kit.font_family.as_ref(), crate::ui_font::FAMILY);
        });
    }

    /// A registered UI family is named on the kit theme (the window root
    /// sets it on every view); the monospace family is never touched, and
    /// no family keeps the kit's own.
    #[gpui_kit::test]
    fn the_kit_takes_the_ui_family_once_registered(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let before = gpui_kit::component::Theme::global(cx).clone();
            gpui_kit::component::Theme::update(cx, |kit| apply_ui_family(kit, None));
            let kit = gpui_kit::component::Theme::global(cx);
            assert_eq!(kit.font_family, before.font_family);
            gpui_kit::component::Theme::update(cx, |kit| {
                apply_ui_family(kit, Some(crate::ui_font::FAMILY.into()))
            });
            let kit = gpui_kit::component::Theme::global(cx);
            assert_eq!(kit.font_family.as_ref(), crate::ui_font::FAMILY);
            assert_eq!(kit.mono_font_family, before.mono_font_family);
            assert_eq!(
                kit.typography_tokens().sans.as_ref(),
                crate::ui_font::FAMILY
            );
        });
    }

    /// The facet view's header strip starts from the page, not the panel.
    /// In every built-in theme it sits a faint step off the page (about
    /// 1.08:1), never equal to it, and its hover a clear step off the strip
    /// (about 1.2:1). A press is a step past the hover.
    #[test]
    fn the_facet_strip_and_its_hover_land_in_range_on_every_builtin_theme() {
        for t in Theme::builtins() {
            let page = background(&t);
            let strip = facet_strip_background(&t);
            let hover = facet_strip_hover(&t);
            assert_ne!(strip, page, "{}: the strip shows", t.name);
            let off = contrast(strip, page);
            assert!((1.08..1.16).contains(&off), "{}: strip {off:.3}", t.name);
            let lift = contrast(hover, strip);
            assert!((1.2..1.3).contains(&lift), "{}: hover {lift:.3}", t.name);
            let press = pressed_background(hover, &t);
            assert!(contrast(press, strip) > lift, "{}: press", t.name);
        }
    }

    /// The focus ring reads on the facet strip too, not only on the page:
    /// 3:1 or more against both in every built-in theme.
    #[test]
    fn the_focus_ring_reads_on_the_facet_strip_on_every_builtin_theme() {
        for t in Theme::builtins() {
            let ring = focus_ring(&t);
            let on_strip = contrast(ring, facet_strip_background(&t));
            assert!(on_strip >= 3.0, "{}: {on_strip:.2} on the strip", t.name);
            assert!(contrast(ring, background(&t)) >= 3.0, "{}", t.name);
        }
    }

    /// Every built-in theme, light and dark, keeps a toast readable on its
    /// card (the panel surface). The message is the slots' own text on the
    /// same surface: at least 3:1 on all of them (the lowest, Solarized
    /// Light, is 3.6). The kinds' icons are the theme's own palette, as the
    /// editor and the TUI use it, and only repeat what the message says;
    /// some light themes keep them faint (Kanagawa Lotus' yellow is 1.8), so
    /// the floor here is that they show at all.
    #[test]
    fn toasts_read_on_every_builtin_theme() {
        for t in Theme::builtins() {
            let card = panel_background(&t);
            let text = contrast(foreground(&t), card);
            assert!(text >= 3.0, "{}: message {text:.2}", t.name);
            for (role, c) in [
                ("info", accent(&t)),
                ("success", available(&t)),
                ("warning", caution(&t)),
                ("error", error(&t)),
            ] {
                let ratio = contrast(c, card);
                assert!(ratio >= 1.5, "{}: {role} icon {ratio:.2}", t.name);
            }
        }
    }

    fn theme(bg: ThemeColor, fg: ThemeColor, sel: ThemeColor) -> Theme {
        Theme {
            bg,
            fg,
            selection_bg: sel,
            ..Theme::default()
        }
    }

    #[test]
    fn rgb_passes_through() {
        let t = Theme::default();
        assert_eq!(
            to_gpui(&ThemeColor::Rgb(255, 0, 51), Token::Foreground, &t),
            Rgba {
                r: 1.0,
                g: 0.0,
                b: 0.2,
                a: 1.0
            }
        );
    }

    #[test]
    fn ansi_cube_and_ramp_match_xterm() {
        assert_eq!(ansi(16), (0, 0, 0));
        assert_eq!(ansi(21), (0, 0, 255));
        assert_eq!(ansi(196), (255, 0, 0));
        assert_eq!(ansi(232), (8, 8, 8));
        assert_eq!(ansi(255), (238, 238, 238));
    }

    #[test]
    fn reset_is_opaque() {
        let t = Theme::default();
        for tok in [
            Token::Background,
            Token::Foreground,
            Token::SelectionBackground,
        ] {
            assert_eq!(to_gpui(&ThemeColor::Reset, tok, &t).a, 1.0);
        }
    }

    #[test]
    fn reset_background_follows_the_theme_not_a_constant() {
        let t = theme(
            ThemeColor::Rgb(10, 20, 30),
            ThemeColor::Reset,
            ThemeColor::Reset,
        );
        assert_eq!(
            to_gpui(&ThemeColor::Reset, Token::Background, &t),
            rgba((10, 20, 30))
        );
    }

    #[test]
    fn light_theme_with_reset_bg_stays_light() {
        // Dark explicit text, Reset page: page must be light, not the dark default.
        let t = theme(
            ThemeColor::Reset,
            ThemeColor::Rgb(20, 20, 20),
            ThemeColor::Reset,
        );
        assert!(luma(resolve(&t.bg, Token::Background, &t)) > 0.5);
    }

    #[test]
    fn light_theme_with_reset_fg_gets_dark_text() {
        let t = theme(
            ThemeColor::Rgb(250, 250, 240),
            ThemeColor::Reset,
            ThemeColor::Reset,
        );
        assert!(luma(resolve(&t.fg, Token::Foreground, &t)) < 0.5);
    }

    #[test]
    fn reset_selection_is_visible_on_dark_and_light() {
        for (bg, fg) in [
            (ThemeColor::Rgb(20, 20, 20), ThemeColor::Rgb(230, 230, 230)),
            (ThemeColor::Rgb(250, 250, 250), ThemeColor::Rgb(20, 20, 20)),
            (ThemeColor::Reset, ThemeColor::Reset),
        ] {
            let t = theme(bg, fg, ThemeColor::Reset);
            assert_ne!(selection_background(&t), background(&t));
        }
    }

    #[test]
    fn explicit_selection_equal_to_background_is_still_visible() {
        let c = ThemeColor::Rgb(40, 40, 40);
        let t = theme(c.clone(), ThemeColor::Rgb(230, 230, 230), c);
        assert_ne!(selection_background(&t), background(&t));
    }

    #[test]
    fn distinct_explicit_selection_is_kept() {
        let t = theme(
            ThemeColor::Rgb(0, 0, 0),
            ThemeColor::Rgb(255, 255, 255),
            ThemeColor::Rgb(1, 2, 3),
        );
        assert_eq!(selection_background(&t), rgba((1, 2, 3)));
    }
    #[test]
    fn hover_is_visible_on_the_panel_it_sits_on() {
        for (panel, soft) in [
            (ThemeColor::Reset, ThemeColor::Reset),
            (ThemeColor::Rgb(40, 40, 40), ThemeColor::Rgb(40, 40, 40)),
            (ThemeColor::Rgb(40, 40, 40), ThemeColor::Rgb(60, 60, 60)),
        ] {
            let t = Theme {
                bg_panel: panel,
                bg_soft: soft,
                ..Theme::default()
            };
            assert_ne!(hover_background(&t), panel_background(&t));
            assert_ne!(selected_background(&t), panel_background(&t));
            assert_ne!(selected_background(&t), hover_background(&t));
        }
    }

    #[test]
    fn unset_roles_keep_the_derived_surfaces() {
        let t = Theme::default();
        assert_eq!(divider(&t), to_gpui(&t.border_dim, Token::Foreground, &t));
        assert!(t.border.is_none() && t.header.is_none() && t.selected.is_none());
    }

    #[test]
    fn a_border_override_replaces_the_divider() {
        let t = Theme {
            border: Some(ThemeColor::Rgb(1, 2, 3)),
            ..Theme::default()
        };
        assert_eq!(divider(&t), rgba((1, 2, 3)));
    }

    #[test]
    fn a_header_override_tints_the_slot_header() {
        let plain = Theme::default();
        let green = Theme {
            header: Some(ThemeColor::Rgb(0, 255, 0)),
            ..Theme::default()
        };
        assert_ne!(
            slot_header_background(&green),
            slot_header_background(&plain)
        );
        assert!(slot_header_background(&green).g > slot_header_background(&green).r);
    }

    #[test]
    fn a_selected_override_replaces_the_focus_tint() {
        let plain = Theme::default();
        let t = Theme {
            selected: Some(ThemeColor::Rgb(0, 0, 255)),
            ..Theme::default()
        };
        assert_ne!(selected_background(&t), selected_background(&plain));
    }

    #[test]
    fn editor_roles_default_to_accent_and_aqua_and_take_overrides() {
        let plain = Theme {
            heading: None,
            link: None,
            code: None,
            ..rgb_theme()
        };
        let heading = |t: &Theme, kind| run_style(&run(Role::Element(kind), 0), t);
        assert_eq!(
            heading(&plain, ElementKind::HeadingH1).fg,
            fg_of(&plain.accent, &plain)
        );
        assert!(heading(&plain, ElementKind::HeadingH1).bold);
        assert!(!heading(&plain, ElementKind::HeadingH2).bold);
        let t = Theme {
            heading: Some(ThemeColor::Rgb(1, 2, 3)),
            link: Some(ThemeColor::Rgb(4, 5, 6)),
            code: Some(ThemeColor::Rgb(7, 8, 9)),
            ..rgb_theme()
        };
        assert_eq!(heading(&t, ElementKind::HeadingH2).fg, rgba((1, 2, 3)));
        assert_eq!(heading(&t, ElementKind::Link).fg, rgba((4, 5, 6)));
        assert_eq!(heading(&t, ElementKind::Image).fg, rgba((4, 5, 6)));
        assert_eq!(heading(&t, ElementKind::InlineCode).fg, rgba((7, 8, 9)));
    }

    // ---- run_style ----

    fn run(role: Role, mods: u8) -> Run {
        Run::new("x", role, mods)
    }

    fn rgb_theme() -> Theme {
        Theme {
            bg: ThemeColor::Rgb(0, 0, 0),
            fg: ThemeColor::Rgb(200, 200, 200),
            gray: ThemeColor::Rgb(100, 100, 100),
            accent: ThemeColor::Rgb(10, 20, 250),
            yellow: ThemeColor::Rgb(250, 250, 0),
            code_bg: ThemeColor::Rgb(30, 30, 30),
            bg_soft: ThemeColor::Reset,
            selection_bg: ThemeColor::Rgb(60, 60, 90),
            ..Theme::default()
        }
    }

    #[test]
    fn plain_text_is_the_theme_foreground_with_no_background() {
        let t = rgb_theme();
        let s = run_style(&run(Role::Plain, 0), &t);
        assert_eq!(s.fg, foreground(&t));
        assert_eq!(s.bg, None);
        assert!(!(s.bold || s.italic || s.underline || s.strike));
    }

    #[test]
    fn roles_mirror_the_tui_table() {
        let t = rgb_theme();
        let sigil = run_style(&run(Role::Sigil, 0), &t);
        assert_eq!(sigil.fg, rgba((100, 100, 100)));
        let bold = run_style(&run(Role::Element(ElementKind::Bold), 0), &t);
        assert_eq!((bold.fg, bold.bold), (foreground(&t), true));
        let h3 = run_style(&run(Role::Element(ElementKind::HeadingH3), 0), &t);
        assert_eq!((h3.fg, h3.bold), (rgba((250, 250, 0)), true));
        let link = run_style(&run(Role::Element(ElementKind::Link), 0), &t);
        assert_eq!(link.fg, rgba((10, 20, 250)));
        let wiki = run_style(&run(Role::Element(ElementKind::WikiLink), 0), &t);
        assert_eq!(wiki.fg, fg_of(&t.blue, &t));
        // Underlined like the TUI editor (user decision, M3 review).
        assert!(link.underline && wiki.underline);
        assert!(!(link.bold || link.strike || wiki.bold || wiki.strike));
        // InlineCode's bg_soft is Reset here: no background of its own.
        let code = run_style(&run(Role::Element(ElementKind::InlineCode), 0), &t);
        assert_eq!(code.bg, None);
    }

    #[test]
    fn emphasis_mask_adds_modifiers() {
        let t = rgb_theme();
        let s = run_style(&run(Role::Plain, MOD_BOLD | MOD_ITALIC | MOD_STRIKE), &t);
        assert!(s.bold && s.italic && s.strike);
    }

    #[test]
    fn code_box_then_selection_stack_in_order() {
        let t = rgb_theme();
        let mut r = run(Role::CodeText, 0);
        r.code_box = true;
        assert_eq!(run_style(&r, &t).bg, Some(rgba((30, 30, 30))));
        r.overlays.insert(OverlayKind::Selection);
        assert_eq!(run_style(&r, &t).bg, Some(selection_background(&t)));
    }

    #[test]
    fn done_task_is_dimmed_toward_the_page_and_struck() {
        let t = rgb_theme();
        let mut r = run(Role::Plain, 0);
        r.overlays.insert(OverlayKind::TaskDone);
        let s = run_style(&r, &t);
        assert!(s.strike);
        assert!(s.fg.r < foreground(&t).r && s.fg.r > 0.0);
    }

    #[test]
    fn reset_caret_falls_back_to_bright_text() {
        let t = Theme {
            cursor: ThemeColor::Reset,
            fg_bright: ThemeColor::Rgb(255, 255, 255),
            ..rgb_theme()
        };
        assert_eq!(caret(&t), rgba((255, 255, 255)));
    }

    /// A view that reads [`current`] as it renders, and one that opted into
    /// [`observe`] (a cached view): one `set_current` reaches both, and
    /// `current` is the default theme until something installs one.
    struct Probe {
        drawn_in: Vec<String>,
        _theme: Option<gpui_kit::Subscription>,
    }

    impl gpui_kit::Render for Probe {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            self.drawn_in.push(current(cx).name.clone());
            gpui_kit::div()
        }
    }

    #[gpui_kit::test]
    fn one_set_current_redraws_the_observing_view_in_the_new_theme(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        assert_eq!(
            cx.read(|cx| current(cx).name.clone()),
            Theme::default().name,
            "before any is installed"
        );
        let (view, cx) = cx.add_window_view(|_, cx| Probe {
            drawn_in: Vec::new(),
            _theme: Some(observe(cx)),
        });
        cx.run_until_parked();
        let other = Theme {
            name: "Some Other Theme".to_string(),
            ..Theme::default()
        };
        cx.update(|_, cx| set_current(cx, other));
        cx.run_until_parked();
        view.read_with(cx, |p, _| {
            assert_eq!(
                p.drawn_in.last().map(String::as_str),
                Some("Some Other Theme"),
                "drawn again in the new theme: {:?}",
                p.drawn_in
            );
        });
    }

    /// A link drawn outside the editor has the colour the editor gives a
    /// `[[wikilink]]`, in every built-in theme.
    #[test]
    fn a_property_link_has_the_editors_wikilink_colour() {
        for t in Theme::builtins() {
            let editor = run_style(&Run::new("x", Role::Element(ElementKind::WikiLink), 0), &t);
            assert_eq!(link(&t), editor.fg, "{}", t.name);
        }
    }
}
