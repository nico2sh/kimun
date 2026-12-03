//! The numbered list of what the model was shown in one turn, so that an
//! `[n]` in the answer points at one note passage. Ported from `Sources` in
//! `server/src/agent.rs`: a passage keeps the number it got first, and
//! numbers are never reassigned.

use kimun_core::nfs::VaultPath;

/// One passage the model was shown with its `[n]`.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSource {
    /// The number the model cites, from 1.
    pub n: usize,
    pub path: VaultPath,
    pub title: String,
    /// The heading path of a section, parts joined with ` › `, or `None` for
    /// a whole note or a search hit.
    pub section: Option<String>,
    /// The text the model was shown for it.
    pub excerpt: String,
}

/// Every passage of a turn, numbered 1..n in the order first shown.
#[derive(Debug, Default)]
pub struct Sources {
    list: Vec<AgentSource>,
}

impl Sources {
    /// The listed passage with this path, section and excerpt.
    fn find(&self, path: &VaultPath, section: Option<&str>, excerpt: &str) -> Option<usize> {
        self.list
            .iter()
            .find(|s| {
                s.path.is_like(path) && s.section.as_deref() == section && s.excerpt == excerpt
            })
            .map(|s| s.n)
    }

    /// The number the passage has or would get, without listing it.
    pub fn peek(&self, path: &VaultPath, section: Option<&str>, excerpt: &str) -> usize {
        self.find(path, section, excerpt)
            .unwrap_or(self.list.len() + 1)
    }

    /// Lists the passage, unless the same path, section and excerpt is
    /// listed already, and returns it with its number.
    pub fn add(
        &mut self,
        path: &VaultPath,
        title: &str,
        section: Option<&str>,
        excerpt: &str,
    ) -> AgentSource {
        if let Some(n) = self.find(path, section, excerpt) {
            return self.list[n - 1].clone();
        }
        let source = AgentSource {
            n: self.list.len() + 1,
            path: path.clone(),
            title: title.to_string(),
            section: section.map(str::to_string),
            excerpt: excerpt.to_string(),
        };
        self.list.push(source.clone());
        source
    }

    /// Every passage, in number order.
    pub fn list(&self) -> &[AgentSource] {
        &self.list
    }

    pub fn into_vec(self) -> Vec<AgentSource> {
        self.list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_keeps_its_first_number() {
        let mut s = Sources::default();
        let a = VaultPath::new("a.md");
        assert_eq!(s.add(&a, "A", None, "x").n, 1);
        assert_eq!(s.add(&a, "A", Some("H"), "y").n, 2);
        assert_eq!(s.peek(&VaultPath::new("/A.md"), None, "x"), 1);
        assert_eq!(s.add(&VaultPath::new("/a.md"), "A", None, "x").n, 1);
        assert_eq!(s.peek(&a, None, "z"), 3);
        assert_eq!(s.list().len(), 2);
    }
}
