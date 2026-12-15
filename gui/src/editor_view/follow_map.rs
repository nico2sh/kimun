//! The **follow map**: what a click at each point of the last frame
//! follows. The editor element builds it in every frame from the text
//! spans the shared editor reports, the image embeds and the drawn
//! pictures. The hand, the primary-modifier press, the read-only press
//! and the Link menu all read this one map, so the hand shows exactly
//! where a click follows (spec decisions 11 and 27 to 31 of
//! `design/specs/2026-12-10-click-select-design.md`).

use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::editor::ScreenFollow;

use crate::grid::CellMetrics;
use crate::image_core::Embed;

/// What a click on one area of the map follows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Follow {
    /// A link, a label or a footnote: the workspace follows it.
    Target(FollowTarget),
    /// A vault image, by its embed text or its picture. `link` is the
    /// embed's link on the text, `None` on the picture.
    Image {
        path: VaultPath,
        link: Option<FollowTarget>,
    },
    /// A remote image, by its embed text or its loaded picture.
    Remote {
        url: String,
        link: Option<FollowTarget>,
    },
}

/// An image line of the note, as the map needs it.
#[derive(Clone, Debug)]
pub(crate) struct EmbedFollow {
    pub buffer_row: usize,
    /// The vault image the embed resolved to.
    pub found: Option<VaultPath>,
    /// The web address of a remote embed.
    pub remote: Option<String>,
}

impl From<&Embed> for EmbedFollow {
    fn from(embed: &Embed) -> Self {
        Self {
            buffer_row: embed.row,
            found: embed.found.clone(),
            remote: embed.remote.as_ref().map(|remote| remote.url.clone()),
        }
    }
}

/// What [`FollowMap::build`] reads.
pub(crate) struct FollowInputs<'a> {
    /// The window position of the text grid's cell (0, 0).
    pub origin: Point<Pixels>,
    pub cells: &'a CellMetrics,
    /// Per screen row, from `Editor::follow_spans_on_screen`.
    pub text: &'a [(u16, Vec<ScreenFollow>)],
    pub embeds: &'a [EmbedFollow],
    /// The visible part of each drawn picture, and its embed's buffer row.
    /// A remote image is here only once it is loaded.
    pub pictures: &'a [(Bounds<Pixels>, usize)],
    /// The screen rows each image spot that draws a picture or a remote
    /// placeholder takes, from `EditorDisplay::image_spots`: off the caret
    /// row the embed line and its pads, on it the pads only. Their text is
    /// not drawn, so it follows nothing. A failed image's note is left out:
    /// its embed text acts as before images were drawn.
    pub covered: &'a [std::ops::Range<isize>],
    pub read_only: bool,
}

/// The areas of the last frame that follow something, in window
/// coordinates. The pictures come first, so a picture wins over text under
/// it.
#[derive(Clone, Debug, Default)]
pub(crate) struct FollowMap {
    entries: Vec<(Bounds<Pixels>, Follow)>,
}

impl FollowMap {
    pub(crate) fn build(inputs: &FollowInputs) -> Self {
        let embed_on = |row: usize| inputs.embeds.iter().find(|e| e.buffer_row == row);
        let mut entries = Vec::new();
        for (bounds, row) in inputs.pictures {
            if let Some(follow) = embed_on(*row).and_then(|embed| image_follow(embed, None)) {
                entries.push((*bounds, follow));
            }
        }
        let c = inputs.cells;
        let covered = |row: u16| {
            let row = row as isize;
            inputs.covered.iter().any(|rows| rows.contains(&row))
        };
        for (row, spans) in inputs.text {
            if covered(*row) {
                continue;
            }
            for span in spans {
                let bounds = Bounds::new(
                    point(
                        inputs.origin.x + px(c.x_of(span.cols.start)),
                        inputs.origin.y + px(c.y_of(*row)),
                    ),
                    size(
                        px(c.width() * f32::from(span.cols.end - span.cols.start)),
                        px(c.height()),
                    ),
                );
                // An image line holds nothing but its embed, so a link on
                // it is the embed's own link.
                let image = matches!(span.target, FollowTarget::Link { .. })
                    .then(|| embed_on(span.buffer_row))
                    .flatten()
                    .and_then(|embed| image_follow(embed, Some(span.target.clone())));
                entries.push((
                    bounds,
                    image.unwrap_or_else(|| Follow::Target(span.target.clone())),
                ));
            }
        }
        if inputs.read_only {
            entries.retain(|(_, follow)| matches!(follow, Follow::Target(_)));
        }
        Self { entries }
    }

    /// What a click at `at` follows. A picture wins over text under it.
    pub(crate) fn at(&self, at: Point<Pixels>) -> Option<&Follow> {
        self.entries
            .iter()
            .find(|(bounds, _)| bounds.contains(&at))
            .map(|(_, follow)| follow)
    }

    /// The target the Link menu offers at `at`: a `Target`, or the `link`
    /// of an embed text. None on a picture.
    pub(crate) fn link_at(&self, at: Point<Pixels>) -> Option<&FollowTarget> {
        match self.at(at)? {
            Follow::Target(target) => Some(target),
            Follow::Image { link, .. } | Follow::Remote { link, .. } => link.as_ref(),
        }
    }

    /// Every area that follows, for the hand.
    pub(crate) fn areas(&self) -> impl Iterator<Item = &Bounds<Pixels>> {
        self.entries.iter().map(|(bounds, _)| bounds)
    }
}

/// What `embed` opens, with `link` as the link of its text. `None` when it
/// resolved to no vault file and is not remote.
fn image_follow(embed: &EmbedFollow, link: Option<FollowTarget>) -> Option<Follow> {
    if let Some(path) = &embed.found {
        return Some(Follow::Image {
            path: path.clone(),
            link,
        });
    }
    embed.remote.as_ref().map(|url| Follow::Remote {
        url: url.clone(),
        link,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::toolkit::scan::LinkSpanKind;

    const ORIGIN: (f32, f32) = (100.0, 50.0);

    fn cells() -> CellMetrics {
        CellMetrics::new(10.0, 20.0)
    }

    /// The window point in the middle of cell (`col`, `row`).
    fn cell(col: u16, row: u16) -> Point<Pixels> {
        point(
            px(ORIGIN.0 + 10.0 * f32::from(col) + 5.0),
            px(ORIGIN.1 + 20.0 * f32::from(row) + 10.0),
        )
    }

    fn link(target: &str, kind: LinkSpanKind) -> FollowTarget {
        FollowTarget::Link {
            target: target.to_string(),
            kind,
        }
    }

    fn span(cols: std::ops::Range<u16>, buffer_row: usize, target: FollowTarget) -> ScreenFollow {
        ScreenFollow {
            cols,
            buffer_row,
            target,
        }
    }

    fn pic() -> VaultPath {
        VaultPath::new("pic.png")
    }

    fn map(
        text: &[(u16, Vec<ScreenFollow>)],
        embeds: &[EmbedFollow],
        pictures: &[(Bounds<Pixels>, usize)],
        read_only: bool,
    ) -> FollowMap {
        map_covered(text, embeds, pictures, &[], read_only)
    }

    fn map_covered(
        text: &[(u16, Vec<ScreenFollow>)],
        embeds: &[EmbedFollow],
        pictures: &[(Bounds<Pixels>, usize)],
        covered: &[std::ops::Range<isize>],
        read_only: bool,
    ) -> FollowMap {
        let cells = cells();
        FollowMap::build(&FollowInputs {
            origin: point(px(ORIGIN.0), px(ORIGIN.1)),
            cells: &cells,
            text,
            embeds,
            pictures,
            covered,
            read_only,
        })
    }

    /// A picture over screen rows 2 to 5, columns 0 to 9.
    fn picture_rect() -> Bounds<Pixels> {
        Bounds::new(
            point(px(ORIGIN.0), px(ORIGIN.1 + 40.0)),
            size(px(100.0), px(80.0)),
        )
    }

    #[test]
    fn a_text_span_covers_exactly_its_cells() {
        let target = link("bravo", LinkSpanKind::WikiLink);
        let m = map(
            &[(1, vec![span(4..13, 0, target.clone())])],
            &[],
            &[],
            false,
        );
        assert_eq!(m.at(cell(4, 1)), Some(&Follow::Target(target.clone())));
        assert_eq!(m.at(cell(12, 1)), Some(&Follow::Target(target.clone())));
        assert_eq!(m.link_at(cell(8, 1)), Some(&target));
        assert_eq!(m.at(cell(3, 1)), None, "the cell before");
        assert_eq!(m.at(cell(13, 1)), None, "the cell after");
        assert_eq!(m.at(cell(8, 0)), None, "the row above");
        assert_eq!(m.at(cell(8, 2)), None, "the row below");
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn an_embed_text_opens_the_image_and_keeps_its_link() {
        let target = link("pic.png", LinkSpanKind::Image);
        let embeds = [EmbedFollow {
            buffer_row: 3,
            found: Some(pic()),
            remote: None,
        }];
        let m = map(
            &[(0, vec![span(0..15, 3, target.clone())])],
            &embeds,
            &[],
            false,
        );
        assert_eq!(
            m.at(cell(5, 0)),
            Some(&Follow::Image {
                path: pic(),
                link: Some(target.clone()),
            })
        );
        assert_eq!(m.link_at(cell(5, 0)), Some(&target));
        assert_eq!(m.at(cell(15, 0)), None, "beside the embed text");
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn an_embed_with_no_file_follows_its_link() {
        let target = link("gone.png", LinkSpanKind::Image);
        let embeds = [EmbedFollow {
            buffer_row: 0,
            found: None,
            remote: None,
        }];
        let m = map(
            &[(0, vec![span(0..16, 0, target.clone())])],
            &embeds,
            &[],
            false,
        );
        assert_eq!(m.at(cell(3, 0)), Some(&Follow::Target(target.clone())));
        assert_eq!(m.link_at(cell(3, 0)), Some(&target));
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn a_picture_opens_the_image_and_offers_no_link() {
        let embeds = [EmbedFollow {
            buffer_row: 0,
            found: Some(pic()),
            remote: None,
        }];
        let m = map(&[], &embeds, &[(picture_rect(), 0)], false);
        assert_eq!(
            m.at(cell(5, 3)),
            Some(&Follow::Image {
                path: pic(),
                link: None,
            })
        );
        assert_eq!(m.link_at(cell(5, 3)), None);
        assert_eq!(m.at(cell(5, 6)), None, "below the picture");
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn a_remote_picture_opens_the_browser() {
        let url = "https://example.com/a.png".to_string();
        let embeds = [EmbedFollow {
            buffer_row: 0,
            found: None,
            remote: Some(url.clone()),
        }];
        let m = map(&[], &embeds, &[(picture_rect(), 0)], false);
        assert_eq!(m.at(cell(5, 3)), Some(&Follow::Remote { url, link: None }));
        assert_eq!(m.link_at(cell(5, 3)), None);
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn a_picture_wins_over_text_under_it() {
        let target = link("x", LinkSpanKind::WikiLink);
        let embeds = [EmbedFollow {
            buffer_row: 0,
            found: Some(pic()),
            remote: None,
        }];
        let m = map(
            &[(3, vec![span(0..5, 7, target.clone())])],
            &embeds,
            &[(picture_rect(), 0)],
            false,
        );
        assert_eq!(
            m.at(cell(2, 3)),
            Some(&Follow::Image {
                path: pic(),
                link: None,
            })
        );
        assert_eq!(m.link_at(cell(2, 3)), None);
        assert_eq!(m.areas().count(), 2);
    }

    #[test]
    fn a_read_only_map_keeps_text_targets_only() {
        let tag = FollowTarget::Label("tag".to_string());
        let image = link("pic.png", LinkSpanKind::Image);
        let embeds = [EmbedFollow {
            buffer_row: 1,
            found: Some(pic()),
            remote: None,
        }];
        let m = map(
            &[
                (0, vec![span(0..4, 0, tag.clone())]),
                (1, vec![span(0..15, 1, image)]),
            ],
            &embeds,
            &[(picture_rect(), 1)],
            true,
        );
        assert_eq!(m.at(cell(1, 0)), Some(&Follow::Target(tag)));
        assert_eq!(m.at(cell(5, 1)), None, "the embed text");
        assert_eq!(m.at(cell(5, 3)), None, "the picture");
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn text_under_an_image_spot_follows_nothing() {
        // Off the caret row, a spot takes the embed line and its pads. The
        // text of the embed is not drawn there.
        let image = link("pic.png", LinkSpanKind::Image);
        let other = link("x", LinkSpanKind::WikiLink);
        let embeds = [
            EmbedFollow {
                buffer_row: 1,
                found: None,
                remote: Some("https://example.com/a.png".to_string()),
            },
            EmbedFollow {
                buffer_row: 4,
                found: Some(pic()),
                remote: None,
            },
        ];
        let m = map_covered(
            &[
                (0, vec![span(0..5, 0, other.clone())]),
                (2, vec![span(0..14, 1, image.clone())]),
                (6, vec![span(0..14, 4, image)]),
            ],
            &embeds,
            &[],
            &[2..5, 6..7],
            false,
        );
        assert_eq!(m.at(cell(2, 0)), Some(&Follow::Target(other)));
        assert_eq!(m.at(cell(2, 2)), None, "an unloaded remote placeholder");
        assert_eq!(m.at(cell(2, 6)), None, "the embed line under a picture");
        assert_eq!(m.areas().count(), 1);
    }

    #[test]
    fn a_point_off_every_area_follows_nothing() {
        let m = FollowMap::default();
        assert_eq!(m.at(cell(0, 0)), None);
        assert_eq!(m.link_at(cell(0, 0)), None);
        assert_eq!(m.areas().count(), 0);
        let embeds = [EmbedFollow {
            buffer_row: 0,
            found: None,
            remote: None,
        }];
        let m = map(&[], &embeds, &[(picture_rect(), 0)], false);
        assert_eq!(
            m.at(cell(5, 3)),
            None,
            "a picture of an embed that opens nothing"
        );
        assert_eq!(m.areas().count(), 0);
    }
}
