//! Small text helpers shared by the terminal app, the CLI and the Ask layer.

/// `n` followed by `one` when `n` is 1, else by `many`: `1 page`, `3 pages`.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::plural;

    #[test]
    fn plural_picks_the_form_by_count() {
        assert_eq!(plural(1, "page", "pages"), "1 page");
        assert_eq!(plural(0, "page", "pages"), "0 pages");
        assert_eq!(plural(3, "page", "pages"), "3 pages");
    }
}
