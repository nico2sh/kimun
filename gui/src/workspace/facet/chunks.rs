//! Chunk planning of the facet view.
//!
//! It owns which chunks show and the read-only editor of each chunk. It
//! does not draw. Each editor measures its own height (module
//! `editor_view::measure`), so nothing here sizes a chunk.

use gpui_kit::{AppContext as _, Context};
use kimun_core::toolkit::Reveal;

use super::members::chunk_plan;
use super::{FacetEvent, FacetView};
use crate::editor_view::{EditorEvent, EditorView};

impl FacetView {
    /// Drop the selection of every chunk: a selection appeared in the
    /// footnote peek, and only one selection shows at a time.
    pub(crate) fn clear_selections(&mut self, cx: &mut Context<Self>) {
        for chunk in &self.chunks {
            chunk.update(cx, |view, cx| view.clear_selection(cx));
        }
    }

    /// Show what the picks select, nothing revealed.
    pub(super) fn select(&mut self, cx: &mut Context<Self>) {
        self.members.select(self.bar.picks());
        self.plan(cx);
    }

    /// Plan the chunks for every member's `shown` and bring the editors in
    /// step: one per drawn chunk, an editor whose text is unchanged left
    /// alone.
    pub(super) fn plan(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.plans_run += 1;
        }
        self.plan_revision += 1;
        let (old_plans, old_refs) = self.members.plan(self.limit);
        let len = self.members.len();
        self.chunks.truncate(len);
        self._chunk_events.truncate(len);
        for i in 0..len {
            let plan = self
                .members
                .chunk(i)
                .expect("every chunk below `len` has a plan");
            match self.chunks.get(i) {
                Some(editor) => {
                    let old = chunk_plan(&old_plans, &old_refs, i);
                    if old.is_none_or(|old| old.text != plan.text) {
                        editor.update(cx, |editor, cx| editor.set_text_read_only(&plan.text, cx));
                    }
                }
                None => {
                    let editor = cx.new(|cx| EditorView::new_read_only(&plan.text, cx));
                    let events = cx.subscribe(&editor, |this, editor, event: &EditorEvent, cx| {
                        let Some(i) = this.chunks.iter().position(|c| *c == editor) else {
                            return;
                        };
                        match event {
                            EditorEvent::ReadOnlyFollow { target } => {
                                this.follow(i, target.clone(), cx)
                            }
                            EditorEvent::TaskToggle { row, line } => {
                                this.toggle_task(i, *row, line.clone(), cx)
                            }
                            EditorEvent::LinkMenu { at, target } => {
                                this.link_menu(i, *at, target.clone(), cx)
                            }
                            EditorEvent::Copy { text } => {
                                cx.emit(FacetEvent::Copy { text: text.clone() })
                            }
                            // "Always load from" on a placeholder in the
                            // chunk: the host writes the setting, then the
                            // chunk loads the image.
                            EditorEvent::AlwaysLoadFrom { host, url } => {
                                cx.emit(FacetEvent::AlwaysLoadFrom {
                                    chunk: editor.clone(),
                                    host: host.clone(),
                                    url: url.clone(),
                                })
                            }
                            _ => {}
                        }
                    });
                    self.chunks.push(editor);
                    self._chunk_events.push(events);
                }
            }
        }
        // Markers color and number by their whole note: a definition or a
        // first use can sit in a piece the picks hide.
        self.sync_footnote_source(cx);
        // A new chunk, or one now from another note, draws its images from
        // its own note.
        self.sync_image_sources(cx);
        self.close_list_if_gone(cx);
        // A plan can change the picks, the summary and the counts. The bar
        // eases to its new height only when what it draws changed.
        let shape = self.bar_shape();
        self.bar_motion.mark_if_shape_changed(shape);
        cx.notify();
    }

    /// Hand each chunk the footnote model of its whole note, which the
    /// member builds once per text. A chunk whose model is unchanged does
    /// nothing.
    fn sync_footnote_source(&mut self, cx: &mut Context<Self>) {
        for (i, chunk) in self.chunks.iter().enumerate() {
            let Some(member) = self.members.member_of(i) else {
                continue;
            };
            let model = member.footnotes();
            chunk.update(cx, |chunk, cx| chunk.set_footnote_source(Some(model), cx));
        }
    }

    /// Reveal one block hidden in gap `g`: next to the chunk above it
    /// ([`Reveal::Below`]) or below it ([`Reveal::Above`]), inside that
    /// chunk's note. Nothing when the gap has no chunk on that side.
    pub(super) fn reveal(&mut self, g: usize, dir: Reveal, cx: &mut Context<Self>) {
        let gap = self.members.gaps.get(g);
        let chunk = match dir {
            Reveal::Below => gap.and_then(|gap| gap.above),
            Reveal::Above => gap.and_then(|gap| gap.below),
        };
        if let Some(chunk) = chunk {
            self.members.reveal(chunk, dir);
            self.plan(cx);
        }
    }

    /// Reveal every block hidden in gap `g`: `Show all`.
    pub(super) fn reveal_all(&mut self, g: usize, cx: &mut Context<Self>) {
        self.members.reveal_gap(g);
        self.plan(cx);
    }

    pub(super) fn show_more(&mut self, cx: &mut Context<Self>) {
        self.limit = self.limit.saturating_mul(2);
        self.plan(cx);
    }

    /// `Show N more`, while chunks are left out: N is what the next click
    /// shows, the limit or what is left when that is less.
    pub(crate) fn show_more_label(&self) -> Option<String> {
        let cut = self.members.cut;
        (cut > 0).then(|| format!("Show {} more", cut.min(self.limit)))
    }

    /// `100 of 340 pieces shown`, beside `Show N more` while it shows.
    pub(super) fn show_more_count(&self) -> Option<String> {
        let (drawn, cut) = (self.members.len(), self.members.cut);
        (cut > 0).then(|| format!("{drawn} of {} pieces shown", drawn + cut))
    }
}
