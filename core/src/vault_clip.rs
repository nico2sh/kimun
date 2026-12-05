//! Web clips on [`NoteVault`]: saving a plain clip or the text of a file,
//! and finding the note a clip came from. A plain clip needs no wiki
//! declaration. The wiki source save is in `vault_wiki.rs`.

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::{FrontmatterFormat, PropertyValue};
use crate::wiki::{clip_title, source_slug, url_host, with_heading, SOURCE_URL};
use crate::{with_source_properties, NoteVault, SaveClipRequest};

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

    /// Saves `text`, read from the file `file_name` outside the vault, as a
    /// new note in `folder`. The name is a slug of `title` (else of the file
    /// name). When that name is taken, a free one is picked. The note records
    /// `source` (the file name, never its folder) and `source_date` (the
    /// local day), merged into the file's own frontmatter when it has one.
    /// It returns the path used. It needs no wiki declaration.
    pub async fn save_file_note(
        &self,
        folder: &VaultPath,
        file_name: &str,
        title: &str,
        text: &str,
    ) -> Result<VaultPath, VaultError> {
        self.save_file_note_on(
            chrono::Local::now().date_naive(),
            folder,
            file_name,
            title,
            text,
        )
        .await
    }

    /// [`Self::save_file_note`] with `today` as `source_date`.
    pub(crate) async fn save_file_note_on(
        &self,
        today: chrono::NaiveDate,
        folder: &VaultPath,
        file_name: &str,
        title: &str,
        text: &str,
    ) -> Result<VaultPath, VaultError> {
        let slug = source_slug(title, file_name);
        let path = folder.append(&VaultPath::note_path_from(slug));
        let text = with_source_properties(&crate::nfs::to_lf(text), file_name, today)?;
        self.create_note_avoiding_conflicts(&path, text).await
    }

    /// The note whose `source_url` is exactly `url` (after trimming), or
    /// `None`. It finds a wiki source and a plain clip alike. When several
    /// notes match, it returns the first the index lists.
    pub async fn note_by_source_url(&self, url: &str) -> Result<Option<VaultPath>, VaultError> {
        self.note_by_text_property(SOURCE_URL, url).await
    }

    /// The note whose text property `key` is exactly `value` (both trimmed),
    /// or `None`. When several notes match, it returns the first the index
    /// lists. [`Self::note_by_source_url`] is this lookup for `source_url`;
    /// Ask uses it for `source` too, to find a note made from the same
    /// source.
    pub async fn note_by_text_property(
        &self,
        key: &str,
        value: &str,
    ) -> Result<Option<VaultPath>, VaultError> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(None);
        }
        // The query has no escape for a quote. Pick the quote the value does
        // not hold. A value with both falls back to the has-property filter.
        // The index match is looser than equality (case, accents), so the
        // equality check below decides.
        let query = if !value.contains('"') {
            format!("prop:{key}=\"{value}\"")
        } else if !value.contains('\'') {
            format!("prop:{key}='{value}'")
        } else {
            format!("prop:{key}")
        };
        for (entry, _) in self.search_notes(query).await? {
            // The index can list a note whose file is gone (deleted outside
            // Kimün). It cannot be the twin, so skip it.
            let found = match self.get_property(&entry.path, key).await {
                Ok(found) => found,
                Err(error) if error.is_not_found() => continue,
                Err(error) => return Err(error),
            };
            if let Some(Some(PropertyValue::Text(found))) = found {
                if found.trim() == value {
                    return Ok(Some(entry.path));
                }
            }
        }
        Ok(None)
    }
}
