//! Word stems for recall: `throttling` finds `throttled`.
//!
//! The index keeps a `stemmed` column next to `text`. A section is stemmed in
//! the language it is written in when that is English or Spanish. Any other
//! language, or a guess the detector does not trust, is stemmed in both, so
//! no note loses recall. Queries are stemmed in both languages, because a
//! single word gives the detector nothing to work with.
//!
//! Both sides fold accents and lowercase first (like the index tokenizer),
//! so a stem computed for a query equals the stem stored for the text.

use rust_stemmers::{Algorithm, Stemmer};
use whatlang::Lang;

use super::diacritics::remove_diacritics;

/// Folded, lowercase word tokens, split the way the FTS tokenizer splits.
fn tokens(text: &str) -> Vec<String> {
    remove_diacritics(text)
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Stems of `text`, space-joined, in the detected language (English or
/// Spanish) or in both when the language is another one or in doubt.
///
/// Must use the same normalization as [`stem_term`], or a query stem misses
/// the indexed one. A section row holds the stems of its own text only: card
/// words reach the `stemmed` column through the note's card row.
pub(crate) fn stem_text(text: &str) -> String {
    let english = Stemmer::create(Algorithm::English);
    let spanish = Stemmer::create(Algorithm::Spanish);
    let lang = whatlang::detect(text)
        .filter(|info| info.is_reliable())
        .map(|info| info.lang());
    let mut out: Vec<String> = Vec::new();
    for word in tokens(text) {
        match lang {
            Some(Lang::Eng) => out.push(english.stem(&word).into_owned()),
            Some(Lang::Spa) => out.push(spanish.stem(&word).into_owned()),
            _ => {
                let en = english.stem(&word).into_owned();
                let es = spanish.stem(&word).into_owned();
                if en == es {
                    out.push(en);
                } else {
                    out.push(en);
                    out.push(es);
                }
            }
        }
    }
    out.join(" ")
}

/// The English and the Spanish stem of a query term (a phrase is stemmed word
/// by word). Lowercase and accent-folded. Empty when the term has no words.
///
/// Must use the same normalization as [`stem_text`], which stems the indexed
/// text. A section row holds its own stems only, so a card word matches
/// through the card row's stems.
pub(crate) fn stem_term(term: &str) -> [String; 2] {
    let english = Stemmer::create(Algorithm::English);
    let spanish = Stemmer::create(Algorithm::Spanish);
    let words = tokens(term);
    let join = |s: &Stemmer| {
        words
            .iter()
            .map(|w| s.stem(w).into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };
    [join(&english), join(&spanish)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_section_is_stemmed_in_spanish() {
        assert!(stem_text("las canciones cantadas").contains("cancion"));
    }

    #[test]
    fn english_section_is_stemmed_in_english() {
        let s = stem_text("we throttled the consumer while the queue was throttling requests");
        assert!(s.contains("throttl"));
        assert!(!s.contains("throttled"));
    }

    #[test]
    fn unsure_text_is_stemmed_in_both_languages() {
        // A single word is below the detector's confidence.
        let s = stem_text("canciones");
        assert!(s.contains("cancion"));
        let s = stem_text("throttling");
        assert!(s.contains("throttl"));
    }

    #[test]
    fn term_stems_are_folded_and_lowercase() {
        let [en, es] = stem_term("Canción");
        assert_eq!(es, "cancion");
        assert!(!en.is_empty());
        assert_eq!(stem_term("Throttling")[0], "throttl");
    }

    #[test]
    fn phrase_is_stemmed_word_by_word() {
        assert_eq!(stem_term("running dogs")[0], "run dog");
    }

    #[test]
    fn no_words_gives_empty_stems() {
        assert_eq!(stem_term("***"), [String::new(), String::new()]);
    }
}
