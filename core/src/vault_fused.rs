//! Fused search: several query variants merged by reciprocal rank fusion.

use std::collections::HashMap;

use crate::error::VaultError;
use crate::nfs::{NoteEntryData, VaultPath};
use crate::note::NoteContentData;
use crate::NoteVault;

/// The RRF constant. A hit at 1-based rank `r` adds `1 / (RRF_K + r)`.
const RRF_K: f64 = 60.0;
/// Only this many top hits of each variant contribute to the fused score.
const RRF_DEPTH: usize = 50;
/// The most query variants one call accepts.
pub const MAX_QUERIES: usize = 10;
/// The most hits one call returns.
const MAX_LIMIT: usize = 40;
/// How many top hits the weak check averages over.
const WEAK_TOP: usize = 5;
/// Below this average of matching variants in the top hits, a result is weak.
const WEAK_MIN_AVERAGE: f64 = 2.0;
/// The position whose score the top score is compared with.
const FLAT_POSITION: usize = 20;
/// The share of [`best_single_list_ratio`] the top score must reach over
/// the score at [`FLAT_POSITION`]. Variants that agree reach all of it, and
/// a list whose top hit is no better than its 20th reaches none of it.
const FLAT_SHARE: f64 = 0.5;

/// How far the top score of one ranked list stands above its score at
/// [`FLAT_POSITION`]: `(RRF_K + FLAT_POSITION) / (RRF_K + 1)`, about 1.31.
/// Variants that agree on the order keep this ratio, whatever their count,
/// so no fixed ratio above it can be reached by agreement alone.
fn best_single_list_ratio() -> f64 {
    (RRF_K + FLAT_POSITION as f64) / (RRF_K + 1.0)
}

/// One ranked list that found a note: the list of a query variant, or the
/// embedding list of a query variant. Both indexes are 0-based and count
/// the queries in the order they were given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchedBy {
    /// The text search of query `i`.
    Query(usize),
    /// The embedding search of query `i`.
    Embedding(usize),
}

/// One note found by a fused search.
#[derive(Debug, Clone)]
pub struct FusedHit {
    /// The note's index entry.
    pub entry: NoteEntryData,
    /// The note's title and hash.
    pub content: NoteContentData,
    /// The reciprocal rank fusion sum over the variants that found it.
    pub fused_score: f64,
    /// The lists that found this note: the text search of a query variant,
    /// or its embedding search. Each entry carries the 0-based index of the
    /// query variant.
    pub matched_by: Vec<MatchedBy>,
}

/// The result of [`NoteVault::search_fused`].
#[derive(Debug, Clone)]
pub struct FusedResults {
    /// The best hits, best first, at most the requested limit.
    pub hits: Vec<FusedHit>,
    /// `true` when the evidence is thin: the top hits are found by few
    /// variants, or the scores are flat. A caller may then search again.
    /// A call with one query is always weak, because no hit can match two
    /// variants, so the flag says nothing then.
    pub weak: bool,
    /// Distinct notes found by all variants together, before the limit.
    pub total_hits: usize,
}

/// Fuses ranked lists. Rank is the 1-based position in the list and only
/// the first [`RRF_DEPTH`] entries count. Sorted by score descending only:
/// the order of equal scores is not fixed here, [`final_order`] (called by
/// `fused()`) decides it.
pub(crate) fn rrf(lists: &[Vec<VaultPath>]) -> Vec<(VaultPath, f64, Vec<usize>)> {
    let mut acc: HashMap<&VaultPath, (f64, Vec<usize>)> = HashMap::new();
    for (variant, list) in lists.iter().enumerate() {
        for (i, path) in list.iter().take(RRF_DEPTH).enumerate() {
            let slot = acc.entry(path).or_default();
            slot.0 += 1.0 / (RRF_K + (i + 1) as f64);
            if slot.1.last() != Some(&variant) {
                slot.1.push(variant);
            }
        }
    }
    let mut fused: Vec<_> = acc
        .into_iter()
        .map(|(p, (s, m))| (p.clone(), s, m))
        .collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1));
    fused
}

/// The final order of fused hits: score descending, then more matching
/// variants, then `title`, then path.
fn final_order(fused: &mut [(VaultPath, f64, Vec<usize>)], title: impl Fn(&VaultPath) -> String) {
    fused.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then(b.2.len().cmp(&a.2.len()))
            .then_with(|| title(&a.0).cmp(&title(&b.0)))
            .then_with(|| a.0.cmp(&b.0))
    });
}

/// Whether a fused list is thin evidence. True when it is empty, when the
/// top [`WEAK_TOP`] hits average fewer than [`WEAK_MIN_AVERAGE`] matching
/// variants, or when the scores are flat: the top score stands above the
/// score at position [`FLAT_POSITION`] by less than [`FLAT_SHARE`] of what
/// one ranked list gives ([`best_single_list_ratio`]). The flat rule needs
/// that many results.
/// `text_variants` is the number of text queries: matches by the embedding
/// lists after them do not count.
pub(crate) fn is_weak(fused: &[(VaultPath, f64, Vec<usize>)], text_variants: usize) -> bool {
    if fused.is_empty() {
        return true;
    }
    let top = &fused[..fused.len().min(WEAK_TOP)];
    // Only text variants count: an embedding list (index `text_variants`
    // and up) is not independent evidence that the words match.
    let text_count = |m: &[usize]| m.iter().filter(|i| **i < text_variants).count();
    let average = top.iter().map(|f| text_count(&f.2)).sum::<usize>() as f64 / top.len() as f64;
    if average < WEAK_MIN_AVERAGE {
        return true;
    }
    let flat_ratio = 1.0 + FLAT_SHARE * (best_single_list_ratio() - 1.0);
    fused.len() >= FLAT_POSITION && fused[0].1 < flat_ratio * fused[FLAT_POSITION - 1].1
}

impl NoteVault {
    /// Runs 1 to 10 query variants and fuses their rankings with reciprocal
    /// rank fusion. `limit` is clamped to 40. Synonyms are read once and
    /// shared by every variant. Fails with a user error when the number of
    /// queries is outside 1 to 10.
    pub async fn search_fused(
        &self,
        queries: &[String],
        limit: usize,
    ) -> Result<FusedResults, VaultError> {
        self.fused(queries, limit, Vec::new()).await
    }

    /// [`Self::search_fused`] with one more ranked list per query variant:
    /// the notes whose sections are nearest to the variant in `embeddings`
    /// (`None` is the same as `search_fused`). The list for variant `i` is
    /// reported in `matched_by` as `MatchedBy::Embedding(i)`. Only the agent's
    /// search uses this; typed search never does.
    #[cfg(feature = "embeddings")]
    pub async fn search_fused_with(
        &self,
        queries: &[String],
        limit: usize,
        embeddings: Option<&crate::embeddings::SectionVectors>,
    ) -> Result<FusedResults, VaultError> {
        let extra = match embeddings {
            Some(vectors) => queries
                .iter()
                .map(|q| vectors.nearest(q, RRF_DEPTH))
                .collect(),
            None => Vec::new(),
        };
        self.fused(queries, limit, extra).await
    }

    /// The shared body. `extra` holds the embedding lists, none or one per
    /// query, and joins the text lists in the fusion.
    async fn fused(
        &self,
        queries: &[String],
        limit: usize,
        extra: Vec<Vec<VaultPath>>,
    ) -> Result<FusedResults, VaultError> {
        if queries.is_empty() || queries.len() > MAX_QUERIES {
            return Err(VaultError::InvalidInput(format!(
                "Give between 1 and {MAX_QUERIES} queries, got {}",
                queries.len()
            )));
        }
        let limit = limit.min(MAX_LIMIT);
        let synonyms = crate::nfs::synonyms::read_synonyms(self.workspace_path()).await?;

        let mut notes: HashMap<VaultPath, (NoteEntryData, NoteContentData)> = HashMap::new();
        let mut lists = Vec::with_capacity(queries.len());
        for query in queries {
            let scored = self.index.search_scored(query, &synonyms).await?;
            let mut list = Vec::with_capacity(scored.len());
            for s in scored {
                list.push(s.entry.path.clone());
                notes
                    .entry(s.entry.path.clone())
                    .or_insert((s.entry, s.content));
            }
            lists.push(list);
        }

        // Notes only an embedding list found are not in `notes` yet. A path
        // the index no longer has (the vectors are older than the index) is
        // dropped.
        if extra.iter().flatten().any(|p| !notes.contains_key(p)) {
            let known: HashMap<VaultPath, _> = self
                .index
                .get_all_notes()
                .await?
                .into_iter()
                .map(|(e, c)| (e.path.clone(), (e, c)))
                .collect();
            for list in extra {
                let list: Vec<VaultPath> = list
                    .into_iter()
                    .filter(|p| match known.get(p) {
                        Some(found) => {
                            notes.entry(p.clone()).or_insert_with(|| found.clone());
                            true
                        }
                        None => false,
                    })
                    .collect();
                lists.push(list);
            }
        } else {
            lists.extend(extra);
        }

        let mut fused = rrf(&lists);
        final_order(&mut fused, |p| notes[p].1.title.to_lowercase());
        let text_variants = queries.len();
        let weak = is_weak(&fused, text_variants);
        let total_hits = notes.len();
        let hits = fused
            .into_iter()
            .take(limit)
            .map(|(path, fused_score, matched_by)| {
                let (entry, content) = notes[&path].clone();
                FusedHit {
                    entry,
                    content,
                    fused_score,
                    matched_by: matched_by
                        .into_iter()
                        .map(|i| match i.checked_sub(text_variants) {
                            Some(e) => MatchedBy::Embedding(e),
                            None => MatchedBy::Query(i),
                        })
                        .collect(),
                }
            })
            .collect();
        Ok(FusedResults {
            hits,
            weak,
            total_hits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> VaultPath {
        VaultPath::note_path_from(name)
    }

    fn entry(n: usize, variants: &[usize]) -> (VaultPath, f64, Vec<usize>) {
        (p(&format!("n{n}")), 1.0, variants.to_vec())
    }

    #[test]
    fn rrf_scores_by_rank() {
        let f = rrf(&[vec![p("a"), p("b")], vec![p("b")]]);
        assert_eq!(f[0].0, p("b"));
        assert!((f[0].1 - (1.0 / 62.0 + 1.0 / 61.0)).abs() < 1e-12);
        assert_eq!(f[0].2, vec![0, 1]);
        assert_eq!(f[1].0, p("a"));
        assert!((f[1].1 - 1.0 / 61.0).abs() < 1e-12);
    }

    #[test]
    fn rrf_uses_top_50_of_each_list() {
        let list: Vec<VaultPath> = (0..51).map(|i| p(&format!("n{i}"))).collect();
        let f = rrf(&[list]);
        assert_eq!(f.len(), 50);
        assert!(f.iter().all(|e| e.0 != p("n50")));
    }

    #[test]
    fn final_order_breaks_ties_by_variant_count_then_path() {
        // a: rank 1 in list 0. b: rank 1 in list 1. Equal scores, equal counts.
        let mut f = rrf(&[vec![p("b")], vec![p("a")]]);
        final_order(&mut f, |_| String::new());
        assert_eq!(f[0].0, p("a"));
    }

    #[test]
    fn final_order_ranks_by_variant_count_then_title_then_path() {
        let mut f = vec![
            (p("e"), 1.0, vec![0]),
            (p("c"), 1.0, vec![0]),
            (p("a"), 1.0, vec![0]),
            (p("b"), 1.0, vec![0, 1]),
            (p("d"), 2.0, vec![0]),
        ];
        // Score first, then variant count. c's title sorts before a's and
        // e's; a and e share a title, so the path decides between them.
        let title = |path: &VaultPath| {
            if *path == p("c") {
                "alpha".to_string()
            } else {
                "beta".to_string()
            }
        };
        final_order(&mut f, title);
        let order: Vec<VaultPath> = f.into_iter().map(|e| e.0).collect();
        assert_eq!(order, [p("d"), p("b"), p("c"), p("a"), p("e")]);
    }

    #[test]
    fn weak_when_empty() {
        assert!(is_weak(&[], 2));
    }

    #[test]
    fn weak_when_top_five_match_one_variant_each() {
        let f: Vec<_> = (0..5).map(|i| entry(i, &[0])).collect();
        assert!(is_weak(&f, 2));
    }

    #[test]
    fn strong_when_few_results_match_several_variants() {
        let f: Vec<_> = (0..5).map(|i| entry(i, &[0, 1])).collect();
        assert!(!is_weak(&f, 2));
    }

    /// 25 notes as three variants list them, each variant starting the
    /// same order at a different note.
    fn rotated(by: &[usize]) -> Vec<Vec<VaultPath>> {
        by.iter()
            .map(|start| {
                (0..25)
                    .map(|i| VaultPath::new(format!("/n{}.md", (i + start) % 25)))
                    .collect()
            })
            .collect()
    }

    /// Real RRF scores: variants that disagree on the order give flat
    /// scores, with every top hit still found by all three.
    #[test]
    fn weak_when_top_score_is_flat() {
        let fused = rrf(&rotated(&[0, 8, 16]));
        assert!(fused[..WEAK_TOP].iter().all(|f| f.2.len() == 3));
        assert!(is_weak(&fused, 3));
    }

    /// Three variants that agree on 25 notes are strong evidence: the top
    /// score stands above the 20th as far as one list allows.
    #[test]
    fn agreeing_variants_are_not_weak() {
        let fused = rrf(&rotated(&[0, 0, 0]));
        assert_eq!(fused.len(), 25);
        assert!(!is_weak(&fused, 3));
    }

    #[test]
    fn embedding_match_does_not_make_a_hit_strong() {
        // Each top hit: one text variant (0) plus the embedding list (2).
        let f: Vec<_> = (0..5).map(|i| entry(i, &[0, 2])).collect();
        assert!(is_weak(&f, 2));
        // The same indices with three text variants really are two matches.
        assert!(!is_weak(&f, 3));
    }
}
