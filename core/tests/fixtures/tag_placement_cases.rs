// The tag placement cases (ADR 0082): a note text and the tag names that
// count in it, sorted. The index walk is the reference. A comment names a
// visible change and the path it changes for. Included by the core tests
// and the TUI parity tests with `include!`.
&[
    ("<div>\n#htmlblock\n</div>\n", &[]),                 // editor
    ("a <span title=\"x\">#inlinehtml</span> b", &["inlinehtml"]),
    ("a <a href=\"#frag\">x</a>", &[]),                   // editor
    ("[#reflink][r]\n\n[r]: http://x\n", &[]),            // zones
    ("[r]: #anchor\n", &[]),                              // editor, zones
    ("[#spaced](my note.md)", &[]),                       // editor
    ("[t](http://x.com/#dest)", &[]),
    ("[[#wiki]]", &[]),
    ("![[pic.png#emb]]", &[]),
    ("[^1]: #footdef", &["footdef"]),                     // walk
    ("[^1]: `#code`", &[]),
    ("[^1]: <https://x.com/#auto>", &[]),
    ("[^1]: [#lt](a.md)", &[]),
    ("[^1]: [[#wk]]", &[]),
    ("[^1]: ![#img](p.png)", &[]),
    ("[^1]: http://x \"about #t\"", &["t"]),
    ("[^1]:     #spaced", &["spaced"]),
    ("see [^#fn] x", &[]),                                // walk, zones
    ("# #inheading", &["inheading"]),
    ("<https://x.com/#autolink>", &[]),                   // zones
    ("https://x.com/#bareurl", &["bareurl"]),
    ("---\ntitle: #fm\n---\nbody", &[]),                  // editor
    ("```\n#fenced\n```", &[]),
    ("para\n\n    #indented\n", &[]),
    ("`#inline`", &[]),
    ("| a | #cell |\n|---|---|\n| #c2 | b |", &["c2", "cell"]),
    ("~~#strike~~ *#em*", &["em", "strike"]),
    ("> #quote", &["quote"]),
    ("- #item", &["item"]),
    ("text &#tag; x", &[]),
    ("a\\#escaped b", &[]),                               // walk, editor, zones
    ("a\\\\#literal b", &["literal"]),
    ("[x](<my #dest.md>)", &[]),
    ("**#tag_with_underscore** #a_b_c", &["a_b_c", "tag_with_underscore"]),
]
