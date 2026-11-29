//! Web clips on [`NoteVault`]: saving a plain clip, and finding the note a
//! clip came from. A plain clip needs no wiki declaration. The wiki source
//! save is in `vault_wiki.rs`.

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::{FrontmatterFormat, PropertyValue};
use crate::wiki::{clip_title, source_slug, url_host, with_heading, SOURCE_URL};
use crate::{NoteVault, SaveClipRequest};

impl NoteVault {
    /// Saves `request` as a new note in `folder`. The name is a slug of the
    /// title, with no date. When that name is taken, a free one is picked.
    /// The note has one property, `source_url`, and a heading from the title
    /// unless the text starts with one. It returns the path used. It needs no
    /// wiki declaration. This makes no network call. It only saves the text
    /// it gets.
    pub async fn save_clip_note(
        &self,
        folder: &VaultPath,
        request: &SaveClipRequest,
    ) -> Result<VaultPath, VaultError> {
        let title = clip_title(request.title.as_deref(), &request.url, "clip");
        let fallback = url_host(&request.url).unwrap_or_else(|| request.url.clone());
        let slug = source_slug(&title, &fallback);
        let path = folder.append(&VaultPath::note_path_from(slug));

        let body = with_heading(&request.markdown, &title);
        let frontmatter = NoteProperties::new("", FrontmatterFormat::Yaml)
            .set(SOURCE_URL, &PropertyValue::Text(request.url.clone()))
            .map_err(|e| Self::frontmatter_error(&path, SOURCE_URL, e))?;
        self.create_note_avoiding_conflicts(&path, format!("{frontmatter}{body}"))
            .await
    }

    /// The note whose `source_url` is exactly `url` (after trimming), or
    /// `None`. It finds a wiki source and a plain clip alike. When several
    /// notes match, it returns the first the index lists.
    pub async fn note_by_source_url(&self, url: &str) -> Result<Option<VaultPath>, VaultError> {
        let url = url.trim();
        if url.is_empty() {
            return Ok(None);
        }
        // The query has no escape for a quote. Pick the quote the value does
        // not hold. A value with both falls back to the has-property filter.
        // The index match is looser than equality (case, accents), so the
        // equality check below decides.
        let query = if !url.contains('"') {
            format!("prop:{SOURCE_URL}=\"{url}\"")
        } else if !url.contains('\'') {
            format!("prop:{SOURCE_URL}='{url}'")
        } else {
            format!("prop:{SOURCE_URL}")
        };
        for (entry, _) in self.search_notes(query).await? {
            // The index can list a note whose file is gone (deleted outside
            // Kimün). It cannot be the clip's twin, so skip it.
            let value = match self.get_property(&entry.path, SOURCE_URL).await {
                Ok(value) => value,
                Err(error) if error.is_not_found() => continue,
                Err(error) => return Err(error),
            };
            if let Some(Some(PropertyValue::Text(found))) = value {
                if found.trim() == url {
                    return Ok(Some(entry.path));
                }
            }
        }
        Ok(None)
    }
}
