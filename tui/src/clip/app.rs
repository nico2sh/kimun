//! The clip entry point for the apps: one call that checks for a saved clip,
//! fetches the page, and saves it as a plain note or as a wiki source.

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, SaveClipRequest, SaveSourceRequest};

use super::{ClipFailure, ClipOutcome, FetchPolicy, fetch_article, host_of, media_type};
use kimun_core::error::VaultError;

/// Where a clip goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipDestination {
    /// A wiki source in the sources folder. The vault needs a wiki declaration.
    Source,
    /// A plain note in `folder`. The folder is an absolute vault path.
    Note { folder: VaultPath },
}

/// What a clip call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipResult {
    /// The page was fetched and saved.
    Saved(ClipOutcome),
    /// A note with this address exists. Nothing was fetched.
    AlreadyClipped(VaultPath),
}

/// Clip `url` for an app. The address is trimmed. A wiki source needs a
/// declaration, and the check runs before any request. When a note with the
/// same `source_url` exists, it returns that note and makes no request.
pub async fn clip_for_app(
    vault: &NoteVault,
    url: &str,
    policy: &FetchPolicy,
    destination: &ClipDestination,
) -> Result<ClipResult, ClipFailure> {
    let url = url.trim();
    if matches!(destination, ClipDestination::Source) && vault.wiki_declaration().await?.is_none() {
        return Err(VaultError::WikiNotDeclared.into());
    }
    if let Some(existing) = vault.note_by_source_url(url).await? {
        return Ok(ClipResult::AlreadyClipped(existing));
    }
    let (article, content_type) = fetch_article(url, policy).await?;
    let title = article.title.clone().or_else(|| host_of(url));
    let words = article.markdown.split_whitespace().count();
    let path = match destination {
        ClipDestination::Source => {
            vault
                .save_source(&SaveSourceRequest {
                    url: url.to_string(),
                    title: article.title,
                    content_type: media_type(content_type.as_deref()),
                    markdown: article.markdown,
                })
                .await?
        }
        ClipDestination::Note { folder } => {
            vault
                .save_clip_note(
                    folder,
                    &SaveClipRequest {
                        url: url.to_string(),
                        title: article.title,
                        markdown: article.markdown,
                    },
                )
                .await?
        }
    };
    Ok(ClipResult::Saved(ClipOutcome {
        path,
        title: title.unwrap_or_default(),
        words,
    }))
}

#[cfg(test)]
mod tests {

    /// A person-edited test vault config with its index inside the folder (these
    /// modules cannot name `crate::test_support`).
    fn test_config(root: kimun_core::SystemPath) -> kimun_core::VaultConfig {
        let index = kimun_core::IndexFile::at(root.join("kimun.sqlite"));
        kimun_core::VaultConfig::new(root, index, kimun_core::EditOrigin::Person)
    }
    use super::*;
    use crate::clip::ClipError;
    use crate::clip::test_server::{ok_page, serve};
    use kimun_core::system::SystemPath;
    use tempfile::TempDir;

    async fn vault(declared: bool) -> (NoteVault, TempDir) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(test_config(SystemPath::try_absolute(dir.path()).unwrap()))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        if declared {
            vault
                .wiki_init(kimun_core::WikiInitOptions::default())
                .await
                .unwrap();
        }
        (vault, dir)
    }

    fn article() -> String {
        let para = "This is a long paragraph about the topic, with enough words to look like \
                    real content, and a few commas, here and there. ";
        format!(
            "<html><head><title>My Post</title></head><body><article><h1>Big Heading</h1>\
             <p>{p}</p><p>{p}</p></article></body></html>",
            p = para.repeat(3)
        )
    }

    fn folder() -> ClipDestination {
        ClipDestination::Note {
            folder: VaultPath::new("/projects"),
        }
    }

    fn saved(r: ClipResult) -> ClipOutcome {
        match r {
            ClipResult::Saved(o) => o,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn plain_destination_saves_a_plain_note_with_only_source_url() {
        let (vault, _dir) = vault(false).await;
        let server = serve(false, |_| vec![ok_page(&article())]);
        let url = format!("{}/post", server.base);
        let r = clip_for_app(&vault, &url, &FetchPolicy::for_tests(), &folder())
            .await
            .unwrap();
        let o = saved(r);
        assert!(
            o.path.to_bare_string().starts_with("/projects/"),
            "{:?}",
            o.path
        );
        assert_eq!(o.title, "My Post");
        let text = vault.get_note_text(&o.path).await.unwrap();
        assert!(text.contains(&format!("source_url: {url}")), "{text}");
        assert!(!text.contains("ingested_at"), "{text}");
        assert!(!text.contains("content_type"), "{text}");
        assert!(!text.contains("content_hash"), "{text}");
        assert!(text.contains("Big Heading"), "{text}");
    }

    #[tokio::test]
    async fn source_destination_saves_a_source_with_ingest_properties() {
        let (vault, _dir) = vault(true).await;
        let server = serve(false, |_| vec![ok_page(&article())]);
        let url = format!("{}/post", server.base);
        let r = clip_for_app(
            &vault,
            &url,
            &FetchPolicy::for_tests(),
            &ClipDestination::Source,
        )
        .await
        .unwrap();
        let o = saved(r);
        assert!(
            o.path.to_bare_string().starts_with("/wiki/sources/"),
            "{:?}",
            o.path
        );
        let text = vault.get_note_text(&o.path).await.unwrap();
        for key in ["source_url", "ingested_at", "content_type", "content_hash"] {
            assert!(text.contains(key), "{key}: {text}");
        }
    }

    #[tokio::test]
    async fn source_destination_without_a_declaration_fails_before_any_request() {
        let (vault, _dir) = vault(false).await;
        let server = serve(false, |_| vec![ok_page(&article())]);
        let url = format!("{}/post", server.base);
        let err = clip_for_app(
            &vault,
            &url,
            &FetchPolicy::for_tests(),
            &ClipDestination::Source,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, ClipFailure::Vault(VaultError::WikiNotDeclared)),
            "{err:?}"
        );
        assert_eq!(server.accepted(), 0);
    }

    #[tokio::test]
    async fn a_second_clip_of_the_same_address_returns_already_clipped_and_makes_no_request() {
        for destination in [folder(), ClipDestination::Source] {
            let (vault, _dir) = vault(true).await;
            let server = serve(false, |_| vec![ok_page(&article())]);
            let url = format!("{}/post", server.base);
            let policy = FetchPolicy::for_tests();
            let first = saved(
                clip_for_app(&vault, &url, &policy, &destination)
                    .await
                    .unwrap(),
            );
            let second = clip_for_app(&vault, &url, &policy, &destination)
                .await
                .unwrap();
            assert_eq!(second, ClipResult::AlreadyClipped(first.path));
            assert_eq!(server.accepted(), 1);
        }
    }

    #[tokio::test]
    async fn address_is_trimmed_before_the_lookup() {
        let (vault, _dir) = vault(false).await;
        let server = serve(false, |_| vec![ok_page(&article())]);
        let url = format!("{}/post", server.base);
        let policy = FetchPolicy::for_tests();
        let first = saved(
            clip_for_app(&vault, &format!("  {url}\n"), &policy, &folder())
                .await
                .unwrap(),
        );
        let text = vault.get_note_text(&first.path).await.unwrap();
        assert!(text.contains(&format!("source_url: {url}\n")), "{text}");
        let second = clip_for_app(&vault, &format!(" {url} "), &policy, &folder())
            .await
            .unwrap();
        assert_eq!(second, ClipResult::AlreadyClipped(first.path));
        assert_eq!(server.accepted(), 1);
    }

    #[tokio::test]
    async fn a_bad_address_fails_with_the_clip_error_and_saves_nothing() {
        let (vault, _dir) = vault(false).await;
        let err = clip_for_app(&vault, "not a url", &FetchPolicy::strict(), &folder())
            .await
            .unwrap_err();
        assert!(
            matches!(err, ClipFailure::Clip(ClipError::BadUrl(_))),
            "{err:?}"
        );
        assert_eq!(vault.note_by_source_url("not a url").await.unwrap(), None);
        assert!(
            vault
                .search_notes("prop:source_url".to_string())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn clip_url_still_makes_a_second_note_for_a_saved_address() {
        let (vault, _dir) = vault(true).await;
        let server = serve(false, |_| vec![ok_page(&article())]);
        let url = format!("{}/post", server.base);
        let policy = FetchPolicy::for_tests();
        let a = crate::clip::clip_url(&vault, &url, &policy).await.unwrap();
        let b = crate::clip::clip_url(&vault, &url, &policy).await.unwrap();
        assert_ne!(a.path, b.path);
        assert_eq!(server.accepted(), 2);
    }
}
