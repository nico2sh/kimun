// Gated with the inner attribute, as the other vault tests are.
#![cfg(test)]

//! Pins what search returns today, so the typed filter list (ADR 0084)
//! changes no result except the ones it names.

use crate::nfs::VaultPath;
use crate::*;

async fn make_vault(dir: &std::path::Path) -> NoteVault {
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir)))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    for (path, text) in NOTES {
        vault
            .create_note(&VaultPath::note_path_from(path), text)
            .await
            .unwrap();
    }
    vault
}

const NOTES: [(&str, &str); 4] = [
    (
        "work/plan",
        "---\ntags: [urgent, sub/one]\nstatus: done\ndue: 2026-01-05\n---\n# Plan\n\n## Tasks\n\nmeeting about the foodie project [[spec]]\n\n#draft\n",
    ),
    ("work/spec", "# Spec\n\nfoo details, see [[plan]]\n"),
    ("journal/day", "# Day\n\nmeeting notes #urgent\n\nfool's errand\n"),
    ("ideas", "---\nstatus: open\n---\n# Ideas\n\nnothing to see\n"),
];

struct Pin {
    query: &'static str,
    paths: &'static [&'static str],
    written: &'static str,
}

/// Today's results, recorded from the code before the typed filter list.
/// `paths` is in the order search returns them. `written` is the query
/// after a parse and a write back.
const PINS: &[Pin] = &[
    Pin {
        query: "meeting",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "meeting",
    },
    Pin {
        query: "foo*",
        paths: &["/work/spec.md", "/journal/day.md", "/work/plan.md"],
        written: "foo*",
    },
    Pin {
        // Task 4: a quoted `*` is literal. Was a prefix search, written
        // `foo*`, that found all three notes.
        query: "\"foo*\"",
        paths: &["/work/spec.md"],
        written: "\"foo*\"",
    },
    Pin {
        // Task 4: was empty, written `meeting -foo*`.
        query: "-\"foo*\" meeting",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "meeting -\"foo*\"",
    },
    Pin {
        query: "*",
        paths: &[],
        written: "*",
    },
    Pin {
        query: "\"*\"",
        paths: &[],
        written: "*",
    },
    Pin {
        query: "-foo meeting",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "meeting -foo",
    },
    Pin {
        query: "@tasks",
        paths: &["/work/plan.md"],
        written: "@tasks",
    },
    Pin {
        query: "@tas*",
        paths: &["/work/plan.md"],
        written: "@tas*",
    },
    Pin {
        // Task 4: the heading `Tasks` is not the word `tas`. Was
        // `/work/plan.md`, written `@tas*`.
        query: "@\"tas*\"",
        paths: &[],
        written: "@\"tas*\"",
    },
    Pin {
        query: "=plan",
        paths: &["/work/plan.md"],
        written: "=plan",
    },
    Pin {
        query: "=pl*",
        paths: &["/work/plan.md"],
        written: "=pl*",
    },
    Pin {
        query: "-=plan",
        paths: &["/journal/day.md", "/ideas.md", "/work/spec.md"],
        written: "-=plan",
    },
    Pin {
        query: "/work",
        paths: &["/work/plan.md", "/work/spec.md"],
        written: "/work",
    },
    Pin {
        query: "/work/",
        paths: &["/work/plan.md", "/work/spec.md"],
        written: "/work/",
    },
    Pin {
        // Task 5: a directory matches in any case. Was empty.
        query: "/Work/",
        paths: &["/work/plan.md", "/work/spec.md"],
        written: "/Work/",
    },
    Pin {
        query: "/Work",
        paths: &["/work/plan.md", "/work/spec.md"],
        written: "/Work",
    },
    Pin {
        query: "/wo*",
        paths: &["/work/plan.md", "/work/spec.md"],
        written: "/wo*",
    },
    Pin {
        query: "-/work",
        paths: &["/journal/day.md", "/ideas.md"],
        written: "-/work",
    },
    Pin {
        query: "#urgent",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "#urgent",
    },
    Pin {
        query: "-#urgent",
        paths: &["/ideas.md", "/work/spec.md"],
        written: "-#urgent",
    },
    Pin {
        query: "#sub/*",
        paths: &["/work/plan.md"],
        written: "#sub/*",
    },
    Pin {
        query: "#\"sub/*\"",
        paths: &[],
        written: "#\"sub/*\"",
    },
    Pin {
        query: "#urgent #urgent",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "#urgent",
    },
    Pin {
        query: "#x a #x",
        paths: &[],
        written: "a #x",
    },
    Pin {
        query: "<spec",
        paths: &["/work/plan.md"],
        written: "<spec",
    },
    Pin {
        query: "-<spec",
        paths: &["/journal/day.md", "/ideas.md", "/work/spec.md"],
        written: "-<spec",
    },
    Pin {
        query: "<work/spec",
        paths: &["/work/plan.md"],
        written: "<work/spec",
    },
    Pin {
        query: "<sp*",
        paths: &["/work/plan.md"],
        written: "<sp*",
    },
    Pin {
        query: ">plan",
        paths: &["/work/spec.md"],
        written: ">plan",
    },
    Pin {
        query: "->plan",
        paths: &["/journal/day.md", "/ideas.md", "/work/plan.md"],
        written: "->plan",
    },
    Pin {
        query: "%status=done",
        paths: &["/work/plan.md"],
        written: "%status=done",
    },
    Pin {
        query: "%status",
        paths: &["/ideas.md", "/work/plan.md"],
        written: "%status",
    },
    Pin {
        query: "-%status",
        paths: &["/journal/day.md", "/work/spec.md"],
        written: "-%status",
    },
    Pin {
        query: "%due>2026-01-01",
        paths: &["/work/plan.md"],
        written: "%due>2026-01-01",
    },
    Pin {
        query: "^title meeting",
        paths: &["/journal/day.md", "/work/plan.md"],
        written: "meeting ^title",
    },
    Pin {
        query: "-^file",
        paths: &[],
        written: "-^file",
    },
    Pin {
        query: "^%due",
        paths: &[],
        written: "^%due",
    },
    Pin {
        query: "a a",
        paths: &[],
        written: "a a",
    },
    Pin {
        query: "a \"open",
        paths: &[],
        written: "a \"open",
    },
    Pin {
        query: "#",
        paths: &[],
        written: "#",
    },
    Pin {
        query: "lk:",
        paths: &[],
        written: "lk:",
    },
    Pin {
        query: "meeting #urgent -#draft @tasks =plan /work <spec >plan %status ^title",
        paths: &[],
        written: "meeting @tasks =plan /work #urgent <spec >plan -#draft %status ^title",
    },
    // Every kind together, with a result: a kind that stops narrowing the
    // search shows here.
    Pin {
        query: "meeting #urgent -=spec @tasks =plan /work <spec ->plan %status ^title",
        paths: &["/work/plan.md"],
        written: "meeting @tasks =plan /work #urgent <spec -=spec ->plan %status ^title",
    },
];

#[tokio::test]
async fn search_results_and_written_queries_stay_pinned() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    for row in PINS {
        let paths: Vec<String> = vault
            .search_notes(row.query)
            .await
            .unwrap()
            .into_iter()
            .map(|(e, _)| e.path.to_string())
            .collect();
        assert_eq!(paths, row.paths, "{}", row.query);
        let written = SearchTerms::from_query_string(row.query).to_query_string();
        assert_eq!(written, row.written, "{}", row.query);
    }
}
