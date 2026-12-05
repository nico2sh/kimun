//! The tool definitions offered to the model, with their JSON schemas.

use serde_json::json;

use super::*;
use crate::agent::catalogue::CATALOGUE_TOOL;
use crate::agent::llm::ToolSpec;

/// The tools offered to the model. `propose_action` comes only with
/// `allow_actions` and `write_card` only with `write_cards` (the switch in
/// `.kimun/retrieval.toml`, read once per turn by the caller). The kinds
/// that need a wiki ([`Proposal::WIKI_ONLY_KINDS`]) come only with `wiki`,
/// and `ingest_note` only with `ingest_note` too: a question in a vault with
/// a wiki. The caller drops [`CATALOGUE_TOOL`] when the vault has no wiki.
pub fn tool_specs(
    allow_actions: bool,
    write_cards: bool,
    ingest_note: bool,
    wiki: bool,
) -> Vec<ToolSpec> {
    let mut specs = read_tool_specs();
    specs.push(catalogue_spec());
    if allow_actions {
        specs.push(propose_action_spec(ingest_note, wiki));
    }
    if write_cards {
        specs.push(write_card_spec());
    }
    specs
}

fn read_tool_specs() -> Vec<ToolSpec> {
    let queries_description = format!(
        "{SUGGESTED_MIN_QUERIES} to {MAX_QUERIES} queries for the same thing (1 to {MAX_QUERIES} allowed)."
    );
    vec![
        ToolSpec {
            name: SEARCH_TOOL,
            description: format!(
                "Search the notes. Give {SUGGESTED_MIN_QUERIES} to {MAX_QUERIES} queries \
                 (1 to {MAX_QUERIES} allowed): the question in its \
                 own words, plus other words for the same thing (synonyms, \
                 names, a narrower or a broader term). Each query is a Kimün \
                 search: words, \"exact phrases\", #tags, /folder, @heading and \
                 %property filters. The results are fused, best first: one line \
                 for each note with its [n], path, title, dates, the queries \
                 that found it (matched_by: q1 is the first query) and \
                 one of \"card: <summary>\", \"no card, snippet: <start of its \
                 text>\", or \"snippet: <start of its text>\" for a note that \
                 takes no card. weak: true means the top notes match few of \
                 the queries or score alike: search again \
                 with other words before you answer."
            ),
            schema: json!({
                "type": "object",
                "properties": {
                    "queries": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MAX_QUERIES, "description": queries_description},
                    "limit": {"type": "integer", "description": "How many notes to return, 1 to 40. Default 10."}
                },
                "required": ["queries"]
            }),
        },
        ToolSpec {
            name: READ_TOOL,
            description: "Read a note by its path, whole or one section of it. A long \
                          note starts with its list of sections: read one of them with \
                          section. Each passage comes with its [n]. This text drops \
                          the properties and the link markup of the note, so it is \
                          never enough to rewrite the note. With raw: true (and no \
                          section), read returns the whole file as written, \
                          properties and links included, with no [n]; an overwrite \
                          needs this raw read first. A note too long for that cannot \
                          be overwritten. The first line of every read is hash: \
                          followed by 16 hex digits, the hash of the whole text of the \
                          note: pass it as expected_hash to overwrite_note or \
                          delete_note. A wiki page that the user edited by hand has the \
                          line hand_edited: true next: never overwrite or delete it."
                .to_string(),
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path of the note, as shown in search results."},
                    "section": {"type": "string", "description": "Optional. A section heading, or the heading path as shown after —. Omit to read the whole note."},
                    "raw": {"type": "boolean", "description": "Optional. true returns the whole file as written, for an overwrite. Never with section."}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: JOURNAL_TOOL,
            description: "Read the journal entries of a date range, oldest first. Dates \
                          are inclusive, YYYY-MM-DD; work them out from today's date. An \
                          optional query keeps only the entries that match it. Each entry \
                          comes with its [n]. For other dated notes (a due date, a meeting \
                          date) search with a %property filter; list_date_keys names the \
                          date properties."
                .to_string(),
            schema: json!({
                "type": "object",
                "properties": {
                    "from": {"type": "string", "description": "First day, YYYY-MM-DD."},
                    "to": {"type": "string", "description": "Last day, YYYY-MM-DD."},
                    "query": {"type": "string", "description": "Optional search to narrow the entries."}
                },
                "required": ["from", "to"]
            }),
        },
        ToolSpec {
            name: RELATED_TOOL,
            description: "For a note, list the notes it links to, the notes that link to \
                          it, and the notes that share its tags."
                .to_string(),
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path of the note, as shown in search results."},
                    "limit": {"type": "integer", "description": "Most notes in each list. Default 20."}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: DATE_KEYS_TOOL,
            description: "List the date keys the notes have: \"journal\" and any date \
                          property such as \"due\"."
                .to_string(),
            schema: json!({"type": "object", "properties": {}}),
        },
    ]
}

fn catalogue_spec() -> ToolSpec {
    ToolSpec {
        name: CATALOGUE_TOOL,
        description: "List the wiki pages with their titles and descriptions. A small wiki \
                      comes as one list. A large wiki comes as an overview of its groups \
                      (folders): call it again with group set to a folder to list that \
                      folder's pages. A long list ends with the offset to use for the \
                      next call. The list comes from the user's notes but has no [n] \
                      numbers, so it needs no [n] citation and no \"Not from your notes:\" \
                      label. To cite what a page says, read it with read and cite its \
                      [n]. Otherwise name the pages by path, without [n]. The list \
                      leaves out the index.md files and the log, which are not pages."
            .to_string(),
        schema: json!({
            "type": "object",
            "properties": {
                "group": {"type": "string", "description": "A group folder from the overview. Omit for the whole wiki or the overview."},
                "offset": {"type": "integer", "description": "How many entries to skip, from the line ending the previous result."}
            }
        }),
    }
}

/// What the `propose_action` description says about `ingest_note`, when
/// the kind is offered.
const INGEST_NOTE_DESCRIPTION: &str = " ingest_note takes path (a note of the user's): use it \
     when the user asks to add a note to the wiki, to ingest a note, or to put a note in the \
     wiki. The app copies the note into the sources folder as a source, leaves the note itself \
     unchanged, and then asks you for the wiki changes in a new turn. Propose it alone: one \
     ingest_note per answer, with no other change.";

/// What the `propose_action` description says about the kinds that need a
/// wiki ([`Proposal::WIKI_ONLY_KINDS`] but `ingest_note`), in a vault with
/// one.
const WIKI_KINDS_DESCRIPTION: &str = " cite_source takes path and source (it adds the source \
     note to the sources of the wiki page); add_log_entry takes text (one entry under today's \
     heading of the wiki log); regroup takes folders (each with folder, description and pages) \
     and an optional parent (with group_page and description): each new folder sits directly \
     inside the wiki folder, differs from the folder that splits, and must not take the name of \
     a page it receives, and parent is only for the split of a subfolder, so leave parent out \
     for a flat wiki; stamp_sources takes nothing.";

/// The `propose_action` tool. `wiki` says whether the vault has a wiki: the
/// kinds of [`Proposal::WIKI_ONLY_KINDS`], their fields and their words are
/// offered only then. `ingest_note` adds that kind (it needs `wiki` too).
fn propose_action_spec(ingest_note: bool, wiki: bool) -> ToolSpec {
    let kinds: Vec<&str> = Proposal::KINDS
        .into_iter()
        .filter(|kind| wiki || !Proposal::kind_needs_wiki(kind))
        .filter(|kind| ingest_note || *kind != "ingest_note")
        .collect();
    let zone = if wiki {
        ", and an optional zone (wiki for a wiki page, general for any other note)"
    } else {
        ""
    };
    let mut description = format!(
        "Propose one change to the notes. Nothing changes until the user confirms. Call it \
         once per change. Give only the fields the kind needs: create_note and append_note \
         take path and text{zone}; create_note also takes an optional source: when you create \
         a note from a URL, a file or text the user gave you, pass source (the URL, the path \
         of the note, or pasted for text pasted in the message), and Kimün records it with \
         today's date in the note's properties; before such a create, search for the title \
         or the address of the source, because a note from it may exist: then propose \
         append_note or revise_note on that note instead; rename_note takes from and to; set_property \
         takes path, key and value; remove_property takes path and key; revise_note takes \
         path, old and new (old is replaced once by new); add_to_list takes path, key and \
         item (it adds one item to a list property and does not replace the list); \
         revise_note is the default for any small change; overwrite_note takes path, text \
         and expected_hash (it replaces the whole note, properties included: read the note \
         with raw: true first in this answer, keep its properties block, and copy the hash \
         line of that read); delete_note takes path and expected_hash (only when the user \
         asked to delete that note; the user must tick it on its own); journal_append takes \
         text and an optional date (YYYY-MM-DD, today when left out) and adds the text to \
         that day's journal entry."
    );
    if wiki {
        description.push_str(WIKI_KINDS_DESCRIPTION);
    }
    if ingest_note {
        description.push_str(INGEST_NOTE_DESCRIPTION);
    }
    let mut properties = json!({
        "kind": {"type": "string", "enum": kinds},
        "path": {"type": "string", "description": "Path of the note to change or create."},
        "text": {"type": "string", "description": "The note body (create_note), the whole new text of the note (overwrite_note), or the text to add at the end (append_note, journal_append). If the body starts with YAML frontmatter between --- lines, put quotes around every value that has a colon, for example description: \"A note: with a colon\"."},
        "expected_hash": {"type": "string", "description": "The 16 hex digits after hash: in the read of the note (overwrite_note, delete_note). If the note changed since that read, the change is refused."},
        "date": {"type": "string", "description": "Day of the journal entry, YYYY-MM-DD (journal_append). Leave it out for today."},
        "source": {"type": "string", "description": "Where the text of a new note came from (create_note): the URL, the path of the note, or pasted. Leave it out for a note you write from the conversation."},
        "from": {"type": "string", "description": "Current path of the note (rename_note)."},
        "to": {"type": "string", "description": "New path of the note (rename_note)."},
        "key": {"type": "string", "description": "Property name (set_property, remove_property, add_to_list)."},
        "value": {"type": "string", "description": "Property value (set_property)."},
        "item": {"type": "string", "description": "One item to add to a list property (add_to_list), for example a tag. Send it without quote marks."},
        "old": {"type": "string", "description": "The exact text to replace. It must appear once in the page, copied as it is in the page (revise_note)."},
        "new": {"type": "string", "description": "The replacement text. An empty string deletes the old text. Write each link as [[name]] (revise_note)."}
    });
    if wiki {
        let wiki_properties = json!({
            "path": {"type": "string", "description": "Path of the note to change or create. For cite_source, the wiki page that cites the source. For ingest_note, the note to add to the wiki."},
            "text": {"type": "string", "description": "The note body (create_note), the whole new text of the note (overwrite_note), the text to add at the end (append_note, journal_append), or the log entry without a leading bullet (add_log_entry). If the body starts with YAML frontmatter between --- lines, put quotes around every value that has a colon, for example description: \"A note: with a colon\"."},
            "zone": {"type": "string", "enum": ["wiki", "general"], "description": "Where the note belongs (create_note, append_note): wiki for a wiki page, general for the user's own notes. A wiki note goes into the wiki folder."},
            "source": {"type": "string", "description": "For cite_source, the path of the source note in the sources folder. For create_note, where the text of a new note outside the wiki came from: the URL, the path of the note, or pasted. A wiki page lists its sources with cite_source instead."},
            "item": {"type": "string", "description": "One item to add to a list property (add_to_list), for example a tag. Send it without quote marks. Never use it for sources: call cite_source."},
            "new": {"type": "string", "description": "The replacement text. An empty string deletes the old text. On a wiki page, write each link as a Markdown link with a path relative to the page. On any other note, write each link as [[name]] (revise_note)."},
            "folders": {
                "type": "array",
                "description": "The new groups (regroup). Each folder gets a description and the pages that move into it.",
                "items": {
                    "type": "object",
                    "properties": {
                        "folder": {"type": "string", "description": "Path of the new folder. It sits directly inside the wiki folder, differs from the folder that splits, and must not take the name of a page it receives."},
                        "description": {"type": "string", "description": "One sentence on what the group holds."},
                        "pages": {"type": "array", "items": {"type": "string"}, "description": "Paths of the pages that move into the folder."}
                    },
                    "required": ["folder", "description", "pages"]
                }
            },
            "parent": {
                "type": "object",
                "description": "Only for the split of a subfolder (regroup). The old group page of the folder that splits moves to the top of the wiki folder and links the new group pages. List every page of that folder in the new folders, or the regroup is refused. Leave parent out for a flat wiki.",
                "properties": {
                    "group_page": {"type": "string", "description": "Path of the old group page <wiki>/<folder>/<folder> of the folder that splits, for example wiki/bees/bees."},
                    "description": {"type": "string", "description": "The new description of that group page after it moves to the top of the wiki folder: one sentence on what the new groups hold."}
                },
                "required": ["group_page", "description"]
            }
        });
        if let (Some(all), Some(extra)) = (properties.as_object_mut(), wiki_properties.as_object())
        {
            for (name, schema) in extra {
                all.insert(name.clone(), schema.clone());
            }
        }
    }
    ToolSpec {
        name: PROPOSE_TOOL,
        description,
        schema: json!({
            "type": "object",
            "properties": properties,
            "required": ["kind"]
        }),
    }
}

fn write_card_spec() -> ToolSpec {
    ToolSpec {
        name: WRITE_CARD_TOOL,
        description: "Save a card for a note you read in this turn, so later searches \
                      find it by meaning. Only for a note you read with read; a wiki page \
                      has its card in its frontmatter and gets none. The summary has at \
                      most 60 words. Give 8 to 20 keywords and 3 to 6 questions the note \
                      answers, in words the note itself may not use (a note under 50 \
                      words needs at least one of each)."
            .to_string(),
        schema: json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Path of the note, as you read it."},
                "card": {
                    "type": "object",
                    "properties": {
                        "summary": {"type": "string"},
                        "keywords": {"type": "array", "items": {"type": "string"}},
                        "questions": {"type": "array", "items": {"type": "string"}},
                        "entities": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": {"type": "string"},
                                    "type": {"type": "string", "enum": ["person", "project", "organization", "technology", "place", "other"]}
                                },
                                "required": ["name", "type"]
                            }
                        },
                        "note_type": {"type": "string", "enum": ["meeting", "decision", "idea", "reference", "howto", "reflection", "log", "plan", "todo", "research", "other"]},
                        "dates": {"type": "array", "items": {"type": "string"}, "description": "Dates the note is about, YYYY-MM-DD."},
                        "language": {"type": "string", "description": "Language code of the note, such as en."}
                    },
                    "required": ["summary", "keywords", "questions", "entities", "note_type", "dates", "language"]
                }
            },
            "required": ["path", "card"]
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(specs: &[ToolSpec]) -> Vec<&'static str> {
        specs.iter().map(|s| s.name).collect()
    }

    #[test]
    fn write_card_tool_absent_when_switched_off() {
        let off = names(&tool_specs(true, false, false, true));
        assert!(!off.contains(&WRITE_CARD_TOOL), "{off:?}");
        assert!(off.contains(&PROPOSE_TOOL));
        let on = names(&tool_specs(false, true, false, true));
        assert!(on.contains(&WRITE_CARD_TOOL), "{on:?}");
        assert!(!on.contains(&PROPOSE_TOOL));
        for name in [
            SEARCH_TOOL,
            READ_TOOL,
            JOURNAL_TOOL,
            RELATED_TOOL,
            DATE_KEYS_TOOL,
            CATALOGUE_TOOL,
        ] {
            assert!(on.contains(&name), "{name} missing: {on:?}");
        }
    }

    #[test]
    fn ingest_note_is_offered_only_when_asked() {
        let propose = |ingest_note| {
            tool_specs(true, false, ingest_note, true)
                .into_iter()
                .find(|s| s.name == PROPOSE_TOOL)
                .unwrap()
        };
        let kinds = |spec: &ToolSpec| -> Vec<String> {
            spec.schema["properties"]["kind"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| k.as_str().unwrap().to_string())
                .collect()
        };
        let on = propose(true);
        assert_eq!(kinds(&on).len(), Proposal::KINDS.len());
        assert!(on.description.contains("ingest_note"));
        let off = propose(false);
        assert_eq!(kinds(&off).len(), Proposal::KINDS.len() - 1);
        assert!(!kinds(&off).contains(&"ingest_note".to_string()));
        assert!(!off.description.contains("ingest_note"));
    }

    #[test]
    fn without_a_wiki_no_wiki_kind_field_or_word_is_offered() {
        let spec = tool_specs(true, false, false, false)
            .into_iter()
            .find(|s| s.name == PROPOSE_TOOL)
            .unwrap();
        let text = format!("{} {}", spec.description, spec.schema);
        for kind in Proposal::WIKI_ONLY_KINDS {
            assert!(!text.contains(kind), "{kind}: {text}");
        }
        for field in ["zone", "folders", "parent"] {
            assert!(spec.schema["properties"].get(field).is_none(), "{field}");
        }
        assert!(!text.to_lowercase().contains("wiki"), "{text}");
        // The source of a new note is asked for in every vault.
        assert!(spec.schema["properties"].get("source").is_some());
        assert!(spec.description.contains("pass source"));
    }

    #[test]
    fn the_search_tool_and_the_prompt_state_the_same_counts() {
        let spec = tool_specs(false, false, false, false)
            .into_iter()
            .find(|s| s.name == SEARCH_TOOL)
            .unwrap();
        assert!(
            spec.description
                .contains("4 to 10 queries (1 to 10 allowed)"),
            "{}",
            spec.description
        );
        assert_eq!(
            spec.schema["properties"]["queries"]["description"],
            "4 to 10 queries for the same thing (1 to 10 allowed)."
        );
        assert!(crate::agent::prompt::how_to_work(8).contains("4 to 10 variants"));
    }
}
