//! Optional section embeddings (feature `embeddings`).
//!
//! A Model2Vec static model, read from a local folder, turns each indexed
//! section into one vector. `SectionVectors::nearest` ranks notes by their
//! best section's cosine to a query, and the fused search
//! (`NoteVault::search_fused_with`) joins that ranking to its text lists.
//! Nothing here touches the network and nothing is bundled: the owner points
//! the app at a model folder. See `design/adr/0072`.
//!
//! The vectors are cached in one host file, outside the vault. The cache holds
//! the model's fingerprint and one vector per section, keyed by a hash of the
//! section's path, breadcrumb and text. A different model discards the whole
//! cache; an edited note re-encodes only its own sections.

use std::collections::HashMap;
use std::hash::Hasher;

use model2vec_rs::model::StaticModel;
use twox_hash::XxHash64;

use crate::error::{FSError, VaultError};
use crate::nfs::VaultPath;
use crate::note::ContentChunk;
use crate::system::{self, SystemPath};
use crate::NoteVault;

/// The files of a Model2Vec model folder.
const TOKENIZER_FILE: &str = "tokenizer.json";
const WEIGHTS_FILE: &str = "model.safetensors";
const CONFIG_FILE: &str = "config.json";
/// Start of the cache file. Bump the digit when the layout changes.
const CACHE_MAGIC: &[u8; 8] = b"KMNEMB01";
/// Sections encoded per model call.
const BATCH: usize = 256;

/// One vector per indexed section, with the model that makes query vectors.
pub struct SectionVectors {
    model: StaticModel,
    dim: usize,
    /// The note of each vector.
    paths: Vec<VaultPath>,
    /// The unit vectors, `dim` floats each, in the order of `paths`.
    data: Vec<f32>,
    /// Sections encoded by the call that built this value; the others came
    /// from the cache.
    encoded: usize,
}

impl std::fmt::Debug for SectionVectors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SectionVectors")
            .field("dim", &self.dim)
            .field("sections", &self.paths.len())
            .finish()
    }
}

fn user_error(message: String) -> VaultError {
    VaultError::InvalidInput(message)
}

fn hash64(seed: u64, bytes: &[u8]) -> u64 {
    XxHash64::oneshot(seed, bytes)
}

/// The text a section is encoded as: its heading trail, then its body.
fn section_text(chunk: &ContentChunk) -> String {
    format!("{}\n{}", chunk.breadcrumb, chunk.text)
        .trim()
        .to_string()
}

fn section_key(path: &VaultPath, chunk: &ContentChunk) -> u64 {
    let mut h = XxHash64::with_seed(7);
    h.write(path.to_string().as_bytes());
    h.write(&[0]);
    h.write(chunk.breadcrumb.as_bytes());
    h.write(&[0]);
    h.write(chunk.text.as_bytes());
    h.finish()
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

/// Reads one file of the model folder; a missing file is a user error.
fn read_model_file(model: &SystemPath, name: &str) -> Result<Vec<u8>, VaultError> {
    let path = model.join(name);
    system::read_file(&path)
        .map_err(|e| VaultError::from(FSError::System(e)))?
        .ok_or_else(|| {
            user_error(format!(
                "The embedding model folder {} has no {name}",
                system::path_to_string(model.as_path())
            ))
        })
}

/// The cache's contents: a vector for each section key it holds.
fn parse_cache(bytes: &[u8], fingerprint: u64, dim: usize) -> HashMap<u64, Vec<f32>> {
    let mut out = HashMap::new();
    let header = CACHE_MAGIC.len() + 8 + 4 + 4;
    if bytes.len() < header || &bytes[..CACHE_MAGIC.len()] != CACHE_MAGIC {
        return out;
    }
    let mut at = CACHE_MAGIC.len();
    let print = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    at += 8;
    let cached_dim = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    at += 4;
    let count = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    at += 4;
    if print != fingerprint || cached_dim != dim {
        return out;
    }
    let entry = 8 + 4 * dim;
    if bytes.len() != at + count * entry {
        return out;
    }
    for e in bytes[at..].chunks_exact(entry) {
        let key = u64::from_le_bytes(e[..8].try_into().unwrap());
        let v = e[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        out.insert(key, v);
    }
    out
}

fn encode_cache(fingerprint: u64, dim: usize, entries: &[(u64, &[f32])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(24 + entries.len() * (8 + 4 * dim));
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&fingerprint.to_le_bytes());
    out.extend_from_slice(&(dim as u32).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (key, v) in entries {
        out.extend_from_slice(&key.to_le_bytes());
        for x in *v {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
    out
}

impl SectionVectors {
    /// Where the cache of `vault` lives: a file in the app directory named
    /// after the vault's id, never inside the vault.
    pub async fn cache_path(vault: &NoteVault) -> Result<SystemPath, VaultError> {
        let id = vault.vault_id().await?;
        let dir = system::ensure_app_dir().map_err(|e| VaultError::from(FSError::System(e)))?;
        Ok(dir.join(format!("embeddings-{id}.bin")))
    }

    /// Loads the model in the folder `model` (`tokenizer.json`,
    /// `model.safetensors`, `config.json`) and the vector of every indexed
    /// section of `vault`. Vectors in the `cache` file are reused when the
    /// model's fingerprint, a hash of its files, is the one the cache was made
    /// with; any other cache is rebuilt. Sections new to the cache are encoded
    /// and the cache is written again. A cache that cannot be written only
    /// costs the next run its encoding time, so that failure is logged.
    pub async fn load_or_build(
        cache: &SystemPath,
        model: &SystemPath,
        vault: &NoteVault,
    ) -> Result<Self, VaultError> {
        let tokenizer = read_model_file(model, TOKENIZER_FILE)?;
        let weights = read_model_file(model, WEIGHTS_FILE)?;
        let config = read_model_file(model, CONFIG_FILE)?;
        let mut digests = Vec::with_capacity(24);
        for part in [&tokenizer, &weights, &config] {
            digests.extend_from_slice(&hash64(1, part).to_le_bytes());
        }
        let fingerprint = hash64(2, &digests);
        let static_model = StaticModel::from_bytes(&tokenizer, &weights, &config, Some(true))
            .map_err(|e| {
                user_error(format!(
                    "Cannot load the embedding model in {}: {e}",
                    system::path_to_string(model.as_path())
                ))
            })?;
        let dim = static_model.dim();

        let mut cached = match system::read_file(cache) {
            Ok(Some(bytes)) => parse_cache(&bytes, fingerprint, dim),
            _ => HashMap::new(),
        };

        // Every section of the vault, in a fixed order.
        let sections = vault
            .index
            .get_notes_sections(&VaultPath::root(), true)
            .await?;
        let mut notes: Vec<_> = sections.into_iter().collect();
        notes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut rows: Vec<(VaultPath, u64, String)> = Vec::new();
        for (path, chunks) in notes {
            for chunk in &chunks {
                let text = section_text(chunk);
                if !text.is_empty() {
                    rows.push((path.clone(), section_key(&path, chunk), text));
                }
            }
        }

        let missing: Vec<usize> = (0..rows.len())
            .filter(|i| !cached.contains_key(&rows[*i].1))
            .collect();
        let cache_was_whole = missing.is_empty() && cached.len() == rows.len();
        for batch in missing.chunks(BATCH) {
            let texts: Vec<String> = batch.iter().map(|i| rows[*i].2.clone()).collect();
            for (i, v) in batch.iter().zip(static_model.encode(&texts)) {
                cached.insert(rows[*i].1, unit(v));
            }
        }

        let mut paths = Vec::with_capacity(rows.len());
        let mut data = Vec::with_capacity(rows.len() * dim);
        let mut entries = Vec::with_capacity(rows.len());
        for (path, key, _) in &rows {
            let v = &cached[key];
            paths.push(path.clone());
            data.extend_from_slice(v);
            entries.push((*key, v.as_slice()));
        }
        if !cache_was_whole {
            let bytes = encode_cache(fingerprint, dim, &entries);
            if let Err(e) = system::replace_atomically(cache.as_path(), &bytes) {
                log::warn!("cannot write the embeddings cache: {e}");
            }
        }
        Ok(Self {
            model: static_model,
            dim,
            paths,
            data,
            encoded: missing.len(),
        })
    }

    /// How many sections the building call encoded; the rest were cached.
    pub fn encoded_count(&self) -> usize {
        self.encoded
    }

    /// How many sections have a vector.
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Whether no section has a vector.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// The notes nearest to `query`, best first, at most `k`. A note ranks by
    /// its best section's cosine; notes at zero or below are left out. Empty
    /// for a query the model has no words for.
    pub fn nearest(&self, query: &str, k: usize) -> Vec<VaultPath> {
        if self.dim == 0 || k == 0 || query.trim().is_empty() {
            return Vec::new();
        }
        let q = unit(self.model.encode_single(query));
        let mut best: HashMap<&VaultPath, f32> = HashMap::new();
        for (path, v) in self.paths.iter().zip(self.data.chunks_exact(self.dim)) {
            let score: f32 = q.iter().zip(v).map(|(a, b)| a * b).sum();
            if score > 0.0 {
                let slot = best.entry(path).or_insert(f32::MIN);
                *slot = slot.max(score);
            }
        }
        let mut ranked: Vec<_> = best.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked.into_iter().take(k).map(|(p, _)| p.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VaultConfig, VaultPath};
    use tempfile::TempDir;

    /// Vocabulary and 8-dimension vectors: cat and kitten point one way, car
    /// and engine another. `[UNK]` is the zero vector.
    const WORDS: [(&str, [f32; 8]); 5] = [
        ("[UNK]", [0.0; 8]),
        ("cat", [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("kitten", [0.9, 0.3, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("car", [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("engine", [0.0, 0.0, 0.9, 0.3, 0.0, 0.0, 0.0, 0.0]),
    ];

    fn write(dir: &SystemPath, name: &str, bytes: &[u8]) {
        system::replace_atomically(dir.join(name).as_path(), bytes).unwrap();
    }

    /// A model folder in the format the crate loads: a word-level tokenizer,
    /// a safetensors file with one `embeddings` tensor, and a config.
    fn write_model(dir: &SystemPath, scale: f32) {
        let vocab: serde_json::Map<String, serde_json::Value> = WORDS
            .iter()
            .enumerate()
            .map(|(i, (w, _))| (w.to_string(), i.into()))
            .collect();
        let tokenizer = serde_json::json!({
            "version": "1.0", "truncation": null, "padding": null,
            "added_tokens": [], "normalizer": null,
            "pre_tokenizer": {"type": "Whitespace"},
            "post_processor": null, "decoder": null,
            "model": {"type": "WordLevel", "vocab": vocab, "unk_token": "[UNK]"}
        });
        write(dir, TOKENIZER_FILE, tokenizer.to_string().as_bytes());
        let data: Vec<u8> = WORDS
            .iter()
            .flat_map(|(_, v)| v.iter().flat_map(|x| (x * scale).to_le_bytes()))
            .collect();
        let header = serde_json::json!({
            "embeddings": {"dtype": "F32", "shape": [WORDS.len(), 8],
                           "data_offsets": [0, data.len()]}
        })
        .to_string();
        let pad = (8 - header.len() % 8) % 8;
        let header = format!("{header}{}", " ".repeat(pad));
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend_from_slice(header.as_bytes());
        file.extend_from_slice(&data);
        write(dir, WEIGHTS_FILE, &file);
        write(dir, CONFIG_FILE, br#"{"normalize": true}"#);
    }

    async fn vault_with_notes(dir: &TempDir) -> NoteVault {
        let vault = NoteVault::new(VaultConfig::for_test(system::sys(dir.path())))
            .await
            .unwrap();
        for (path, body) in [
            ("pets.md", "# Pets\nkitten\n"),
            ("cars.md", "# Cars\nengine\n"),
        ] {
            vault
                .create_note(&VaultPath::new(path), body)
                .await
                .unwrap();
        }
        vault
    }

    struct Fixture {
        _dirs: (TempDir, TempDir),
        vault: NoteVault,
        model: SystemPath,
        cache: SystemPath,
    }

    async fn fixture() -> Fixture {
        let vault_dir = TempDir::new().unwrap();
        let host_dir = TempDir::new().unwrap();
        let vault = vault_with_notes(&vault_dir).await;
        let host = system::sys(host_dir.path());
        let model = host.join("model");
        write_model(&model, 1.0);
        let cache = host.join("embeddings.bin");
        Fixture {
            _dirs: (vault_dir, host_dir),
            vault,
            model,
            cache,
        }
    }

    #[tokio::test]
    async fn nearest_returns_semantically_close_section() {
        let f = fixture().await;
        let v = SectionVectors::load_or_build(&f.cache, &f.model, &f.vault)
            .await
            .unwrap();
        assert_eq!(v.nearest("cat", 5), vec![VaultPath::new("/pets.md")]);
        assert_eq!(v.nearest("car", 5), vec![VaultPath::new("/cars.md")]);
        assert!(v.nearest("zebra", 5).is_empty());
    }

    #[tokio::test]
    async fn model_change_rebuilds_cache() {
        let f = fixture().await;
        let first = SectionVectors::load_or_build(&f.cache, &f.model, &f.vault)
            .await
            .unwrap();
        assert_eq!(first.encoded_count(), 2);
        let again = SectionVectors::load_or_build(&f.cache, &f.model, &f.vault)
            .await
            .unwrap();
        assert_eq!(again.encoded_count(), 0, "same model reuses the cache");
        write_model(&f.model, 2.0);
        let changed = SectionVectors::load_or_build(&f.cache, &f.model, &f.vault)
            .await
            .unwrap();
        assert_eq!(changed.encoded_count(), 2, "a new model rebuilds");
    }

    #[tokio::test]
    async fn fused_search_adds_embedding_list() {
        let f = fixture().await;
        let v = SectionVectors::load_or_build(&f.cache, &f.model, &f.vault)
            .await
            .unwrap();
        // "cat" appears in no note, so text search finds nothing.
        let queries = vec!["cat".to_string()];
        let plain = f.vault.search_fused(&queries, 10).await.unwrap();
        assert!(plain.hits.is_empty());
        let with = f
            .vault
            .search_fused_with(&queries, 10, Some(&v))
            .await
            .unwrap();
        assert_eq!(with.hits.len(), 1);
        assert_eq!(with.hits[0].entry.path, VaultPath::new("/pets.md"));
        assert_eq!(
            with.hits[0].matched_by,
            vec![crate::MatchedBy::Embedding(0)]
        );
        let none = f.vault.search_fused_with(&queries, 10, None).await.unwrap();
        assert!(none.hits.is_empty());
    }

    #[tokio::test]
    async fn missing_model_file_is_a_user_error() {
        let f = fixture().await;
        let empty = f.cache.parent().unwrap().join("nothing");
        let err = SectionVectors::load_or_build(&f.cache, &empty, &f.vault)
            .await
            .unwrap_err();
        assert!(err.user_message().is_some(), "{err}");
    }
}
