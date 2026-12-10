//! The shared Markdown style table: what each [`Role`] and each
//! [`OverlayKind`] looks like, in theme colors plus flags.
//!
//! Both apps read this one table and adapt a [`MarkStyle`] to their own
//! style type: the terminal app to a ratatui style, the desktop app to its
//! cell style. So a new role or overlay kind gets its look in one place.
//! Each `match` here has no wildcard arm, so a new variant does not compile
//! until it has a style.

use super::ElementKind;
use super::runs::Role;
use crate::logic::editor::overlay::OverlayKind;
use crate::settings::themes::{Theme, ThemeColor};

/// A color of the theme, named by its part in Markdown styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeSlot {
    Fg,
    FgSecondary,
    Gray,
    Accent,
    /// The inline code color (`Theme::code_color`).
    Code,
    BgSoft,
    /// The link color (`Theme::link_color`).
    Link,
    /// The heading color (`Theme::heading_color`).
    Heading,
    Yellow,
    Blue,
    Tag,
    BlockquoteBar,
    Red,
    SelectionBg,
    SearchMatch,
    ReplacePreview,
    /// The cursor color. A theme whose cursor is `Reset` defers to the
    /// terminal, and `Reset` text on `Reset` text marks nothing, so the
    /// slot then gives the bright text color.
    CursorFg,
    /// The background of a code box.
    CodeBg,
}

impl ThemeSlot {
    /// The theme color this slot names.
    pub fn color(self, theme: &Theme) -> &ThemeColor {
        match self {
            ThemeSlot::Fg => &theme.fg,
            ThemeSlot::FgSecondary => &theme.fg_secondary,
            ThemeSlot::Gray => &theme.gray,
            ThemeSlot::Accent => &theme.accent,
            ThemeSlot::Code => theme.code_color(),
            ThemeSlot::BgSoft => &theme.bg_soft,
            ThemeSlot::Link => theme.link_color(),
            ThemeSlot::Heading => theme.heading_color(),
            ThemeSlot::Yellow => &theme.yellow,
            ThemeSlot::Blue => &theme.blue,
            ThemeSlot::Tag => &theme.color_tag,
            ThemeSlot::BlockquoteBar => &theme.blockquote_bar,
            ThemeSlot::Red => &theme.red,
            ThemeSlot::SelectionBg => &theme.selection_bg,
            ThemeSlot::SearchMatch => &theme.color_search_match,
            ThemeSlot::ReplacePreview => &theme.color_replace_preview,
            ThemeSlot::CursorFg => match theme.cursor {
                ThemeColor::Reset => &theme.fg_bright,
                ref c => c,
            },
            ThemeSlot::CodeBg => &theme.code_bg,
        }
    }
}

/// The app a style is for. The two apps differ on purpose in one place:
/// the terminal app draws bold text in the accent color, because a terminal
/// cell cannot always draw a heavier face. The desktop app uses weight only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Terminal,
    Desktop,
}

/// A look in theme terms: optional colors plus flags. Each app adapts it
/// to its own style type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarkStyle {
    /// `None` keeps the color below. For a role, it means no color of its own.
    pub fg: Option<ThemeSlot>,
    /// `None` keeps the background below.
    pub bg: Option<ThemeSlot>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Faded toward the page: a done task.
    pub dim: bool,
}

impl MarkStyle {
    /// `top` laid over `self`: a color of `top` replaces the one below, and
    /// a flag of `top` adds to the flags below.
    pub fn over(self, top: MarkStyle) -> MarkStyle {
        MarkStyle {
            fg: top.fg.or(self.fg),
            bg: top.bg.or(self.bg),
            bold: self.bold || top.bold,
            italic: self.italic || top.italic,
            underline: self.underline || top.underline,
            strike: self.strike || top.strike,
            dim: self.dim || top.dim,
        }
    }

    fn fg(slot: ThemeSlot) -> MarkStyle {
        MarkStyle {
            fg: Some(slot),
            ..MarkStyle::default()
        }
    }
}

/// The look of a [`Role`] in `app`.
pub fn role_style(role: Role, app: App) -> MarkStyle {
    use ElementKind::*;
    match role {
        Role::Plain | Role::CodeText => MarkStyle::fg(ThemeSlot::Fg),
        Role::Sigil
        | Role::Revealed
        | Role::Rule
        | Role::ElementSigil(_)
        | Role::TableLine
        | Role::TableEdge => MarkStyle::fg(ThemeSlot::Gray),
        Role::CodeBoxPad => MarkStyle::default(),
        Role::FrontmatterTitle | Role::FrontmatterText => MarkStyle::fg(ThemeSlot::FgSecondary),
        Role::BlockquoteBar => MarkStyle::fg(ThemeSlot::BlockquoteBar),
        // A header cell with no element of its own reads as bold text.
        Role::TableHeader => role_style(Role::Element(Bold), app),
        Role::Element(kind) => match kind {
            Bold => MarkStyle {
                fg: Some(match app {
                    App::Terminal => ThemeSlot::Accent,
                    App::Desktop => ThemeSlot::Fg,
                }),
                bold: true,
                ..MarkStyle::default()
            },
            Italic => MarkStyle {
                italic: true,
                ..MarkStyle::fg(ThemeSlot::FgSecondary)
            },
            Strikethrough => MarkStyle {
                strike: true,
                ..MarkStyle::fg(ThemeSlot::FgSecondary)
            },
            InlineCode => MarkStyle {
                bg: Some(ThemeSlot::BgSoft),
                ..MarkStyle::fg(ThemeSlot::Code)
            },
            Link => MarkStyle {
                underline: true,
                ..MarkStyle::fg(ThemeSlot::Link)
            },
            Image => MarkStyle {
                italic: true,
                ..MarkStyle::fg(ThemeSlot::Link)
            },
            HeadingH1 => MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::Heading)
            },
            HeadingH2 => MarkStyle::fg(ThemeSlot::Heading),
            HeadingH3 => MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::Yellow)
            },
            Blockquote => MarkStyle::fg(ThemeSlot::FgSecondary),
            WikiLink => MarkStyle {
                underline: true,
                ..MarkStyle::fg(ThemeSlot::Blue)
            },
            Label => MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::Tag)
            },
            // A footnote reads as a quiet label: link color, no underline.
            FootnoteMarker | FootnoteDefinition => MarkStyle::fg(ThemeSlot::Link),
        },
    }
}

/// The look an [`OverlayKind`] lays over the run below it, in both apps.
pub fn overlay_style(kind: OverlayKind) -> MarkStyle {
    match kind {
        OverlayKind::BrokenFootnote => MarkStyle::fg(ThemeSlot::Red),
        OverlayKind::TaskBox => MarkStyle::fg(ThemeSlot::Accent),
        // No color of its own: the dim flag fades whatever color the run has.
        OverlayKind::TaskDone => MarkStyle {
            dim: true,
            strike: true,
            ..MarkStyle::default()
        },
        OverlayKind::Needle | OverlayKind::Match => MarkStyle {
            bold: true,
            ..MarkStyle::fg(ThemeSlot::SearchMatch)
        },
        OverlayKind::Selection | OverlayKind::CurrentMatch => MarkStyle {
            bg: Some(ThemeSlot::SelectionBg),
            ..MarkStyle::default()
        },
        OverlayKind::Preview => MarkStyle {
            bg: Some(ThemeSlot::ReplacePreview),
            ..MarkStyle::default()
        },
        // A foreground of its own, not only a flag: bold adds nothing to
        // text that is already bold, which once left the current match
        // looking like the rest.
        OverlayKind::PreviewCurrent => MarkStyle {
            fg: Some(ThemeSlot::CursorFg),
            bg: Some(ThemeSlot::ReplacePreview),
            bold: true,
            ..MarkStyle::default()
        },
        // Marks the cells a pointer can click. The role already styles the
        // link, so the overlay adds no ink.
        OverlayKind::FollowTarget => MarkStyle::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_its_style() {
        use ElementKind::*;
        let both = [App::Terminal, App::Desktop];
        for app in both {
            assert_eq!(role_style(Role::Plain, app), MarkStyle::fg(ThemeSlot::Fg));
            assert_eq!(
                role_style(Role::CodeText, app),
                MarkStyle::fg(ThemeSlot::Fg)
            );
            for role in [
                Role::Sigil,
                Role::Revealed,
                Role::Rule,
                Role::ElementSigil(HeadingH1),
                Role::ElementSigil(HeadingH2),
                Role::ElementSigil(HeadingH3),
                Role::TableLine,
                Role::TableEdge,
            ] {
                assert_eq!(
                    role_style(role, app),
                    MarkStyle::fg(ThemeSlot::Gray),
                    "{role:?}"
                );
            }
            assert_eq!(role_style(Role::CodeBoxPad, app), MarkStyle::default());
            assert_eq!(
                role_style(Role::FrontmatterTitle, app),
                MarkStyle::fg(ThemeSlot::FgSecondary)
            );
            assert_eq!(
                role_style(Role::FrontmatterText, app),
                MarkStyle::fg(ThemeSlot::FgSecondary)
            );
            assert_eq!(
                role_style(Role::BlockquoteBar, app),
                MarkStyle::fg(ThemeSlot::BlockquoteBar)
            );
            assert_eq!(
                role_style(Role::TableHeader, app),
                role_style(Role::Element(Bold), app)
            );
            let el = |k| role_style(Role::Element(k), app);
            assert_eq!(
                el(Italic),
                MarkStyle {
                    italic: true,
                    ..MarkStyle::fg(ThemeSlot::FgSecondary)
                }
            );
            assert_eq!(
                el(Strikethrough),
                MarkStyle {
                    strike: true,
                    ..MarkStyle::fg(ThemeSlot::FgSecondary)
                }
            );
            assert_eq!(
                el(InlineCode),
                MarkStyle {
                    bg: Some(ThemeSlot::BgSoft),
                    ..MarkStyle::fg(ThemeSlot::Code)
                }
            );
            assert_eq!(
                el(Link),
                MarkStyle {
                    underline: true,
                    ..MarkStyle::fg(ThemeSlot::Link)
                }
            );
            assert_eq!(
                el(Image),
                MarkStyle {
                    italic: true,
                    ..MarkStyle::fg(ThemeSlot::Link)
                }
            );
            assert_eq!(
                el(HeadingH1),
                MarkStyle {
                    bold: true,
                    ..MarkStyle::fg(ThemeSlot::Heading)
                }
            );
            assert_eq!(el(HeadingH2), MarkStyle::fg(ThemeSlot::Heading));
            assert_eq!(
                el(HeadingH3),
                MarkStyle {
                    bold: true,
                    ..MarkStyle::fg(ThemeSlot::Yellow)
                }
            );
            assert_eq!(el(Blockquote), MarkStyle::fg(ThemeSlot::FgSecondary));
            assert_eq!(
                el(WikiLink),
                MarkStyle {
                    underline: true,
                    ..MarkStyle::fg(ThemeSlot::Blue)
                }
            );
            assert_eq!(
                el(Label),
                MarkStyle {
                    bold: true,
                    ..MarkStyle::fg(ThemeSlot::Tag)
                }
            );
            assert_eq!(el(FootnoteMarker), MarkStyle::fg(ThemeSlot::Link));
            assert_eq!(el(FootnoteDefinition), MarkStyle::fg(ThemeSlot::Link));
        }
        // The one deliberate difference between the apps (spec rule 24).
        assert_eq!(
            role_style(Role::Element(Bold), App::Terminal),
            MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::Accent)
            }
        );
        assert_eq!(
            role_style(Role::Element(Bold), App::Desktop),
            MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::Fg)
            }
        );
    }

    #[test]
    fn every_overlay_kind_has_its_style() {
        let expected = |kind| match kind {
            OverlayKind::BrokenFootnote => MarkStyle::fg(ThemeSlot::Red),
            OverlayKind::TaskBox => MarkStyle::fg(ThemeSlot::Accent),
            OverlayKind::TaskDone => MarkStyle {
                dim: true,
                strike: true,
                ..MarkStyle::default()
            },
            OverlayKind::Needle | OverlayKind::Match => MarkStyle {
                bold: true,
                ..MarkStyle::fg(ThemeSlot::SearchMatch)
            },
            OverlayKind::Selection | OverlayKind::CurrentMatch => MarkStyle {
                bg: Some(ThemeSlot::SelectionBg),
                ..MarkStyle::default()
            },
            OverlayKind::Preview => MarkStyle {
                bg: Some(ThemeSlot::ReplacePreview),
                ..MarkStyle::default()
            },
            OverlayKind::PreviewCurrent => MarkStyle {
                fg: Some(ThemeSlot::CursorFg),
                bg: Some(ThemeSlot::ReplacePreview),
                bold: true,
                ..MarkStyle::default()
            },
            OverlayKind::FollowTarget => MarkStyle::default(),
        };
        for kind in OverlayKind::ALL {
            assert_eq!(overlay_style(kind), expected(kind), "{kind:?}");
        }
    }

    #[test]
    fn a_top_color_replaces_and_a_top_flag_adds() {
        let below = MarkStyle {
            bg: Some(ThemeSlot::BgSoft),
            italic: true,
            ..MarkStyle::fg(ThemeSlot::Code)
        };
        let top = MarkStyle {
            bold: true,
            ..MarkStyle::fg(ThemeSlot::Red)
        };
        assert_eq!(
            below.over(top),
            MarkStyle {
                fg: Some(ThemeSlot::Red),
                bg: Some(ThemeSlot::BgSoft),
                bold: true,
                italic: true,
                ..MarkStyle::default()
            }
        );
    }

    #[test]
    fn a_reset_cursor_falls_back_to_bright_text() {
        let theme = Theme {
            cursor: ThemeColor::Reset,
            fg_bright: ThemeColor::Rgb(255, 255, 255),
            ..Theme::default()
        };
        assert_eq!(
            ThemeSlot::CursorFg.color(&theme),
            &ThemeColor::Rgb(255, 255, 255)
        );
        let theme = Theme {
            cursor: ThemeColor::Rgb(1, 2, 3),
            ..Theme::default()
        };
        assert_eq!(ThemeSlot::CursorFg.color(&theme), &ThemeColor::Rgb(1, 2, 3));
    }
}
