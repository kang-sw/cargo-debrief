use anyhow::{Context, Result, bail};
use candle_core::{DType, Device};
use fastembed::Qwen3TextEmbedding;
use tracing::warn;

/// Known model identifiers and their HuggingFace repository locations.
pub struct ModelRegistry;

impl ModelRegistry {
    /// Name of the default model used when config has no `embedding_model`.
    pub const DEFAULT_MODEL: &'static str = "qwen3-embedding-0.6b";

    /// Resolve a user-supplied model name to a `ModelSpec`.
    /// Returns `None` for unknown names.
    pub fn lookup(name: &str) -> Option<ModelSpec> {
        KNOWN_MODELS.iter().find(|m| m.name == name).copied()
    }
}

/// Known model identity and embedding parameters. fastembed owns the
/// actual download and caching; this only records the repo and
/// embedding parameters.
#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    /// Short user-facing name (e.g. "qwen3-embedding-0.6b").
    pub name: &'static str,
    /// HuggingFace repo ID (e.g. "Qwen/Qwen3-Embedding-0.6B").
    pub hf_repo: &'static str,
    /// Sequence length cap for tokenization.
    pub max_length: usize,
    /// Output embedding dimension.
    pub embedding_dim: usize,
}

static KNOWN_MODELS: &[ModelSpec] = &[ModelSpec {
    name: "qwen3-embedding-0.6b",
    hf_repo: "Qwen/Qwen3-Embedding-0.6B",
    max_length: 1024,
    embedding_dim: 1024,
}];

/// Loaded embedder ready for inference.
pub struct Embedder {
    model: Qwen3TextEmbedding,
    embedding_dim: usize,
}

impl Embedder {
    /// Load or download the named model. Resolution of the cache location
    /// follows `configure_cache_dir`: an explicit `HF_HOME` or
    /// `FASTEMBED_CACHE_DIR` is respected as-is; otherwise the default
    /// HuggingFace cache (`~/.cache/huggingface/hub`) is used so weights
    /// are shared CWD-independently between the CLI and the daemon.
    pub async fn load(model_name: &str) -> Result<Self> {
        let spec = ModelRegistry::lookup(model_name)
            .with_context(|| format!("unknown model: {model_name}"))?;

        configure_cache_dir();

        // Cold load downloads ~600MB and takes about a minute; keep it
        // off the async executor.
        let model = tokio::task::spawn_blocking(move || {
            let device = match Device::new_metal(0) {
                Ok(device) => device,
                Err(error) => {
                    warn!(
                        error = %error,
                        "Metal device unavailable; falling back to CPU \
                         (CPU F32 is ~23x slower than Metal at 512 tokens)"
                    );
                    Device::Cpu
                }
            };
            Qwen3TextEmbedding::from_hf(spec.hf_repo, &device, DType::F32, spec.max_length)
        })
        .await
        .context("embedder load task failed to complete")?
        .map_err(|error| anyhow::anyhow!("failed to load model {model_name}: {error}"))?;

        Ok(Self {
            model,
            embedding_dim: spec.embedding_dim,
        })
    }

    /// Embed a batch of texts. Returns one `Vec<f32>` per input text.
    /// Empty input returns `Ok(vec![])`. Texts exceeding the model's
    /// `max_length` tokens are truncated by fastembed. Every returned
    /// vector is validated (count, dim, finiteness, unit norm) before
    /// it reaches the index — a silent NaN here previously saturated
    /// all search scores to 1.0.
    pub fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        let embeddings = self
            .model
            .embed(texts)
            .map_err(|error| anyhow::anyhow!("embedding failed: {error}"))?;

        validate_embeddings(&embeddings, texts.len(), self.embedding_dim)?;

        Ok(embeddings)
    }

    /// Convenience wrapper around `embed_batch` for a single text.
    pub fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut batch = self.embed_batch(&[text])?;
        batch
            .pop()
            .context("embed_batch returned empty result for single text")
    }
}

/// Validate raw embedding output before it reaches the index: one
/// vector per input text, each of the expected dim, finite, and unit
/// norm (tolerance 1e-3). Pure so the rejection paths are unit-testable
/// without loading the model.
fn validate_embeddings(
    embeddings: &[Vec<f32>],
    expected_count: usize,
    expected_dim: usize,
) -> Result<()> {
    if embeddings.len() != expected_count {
        bail!(
            "embed_batch returned {} vectors for {} input texts",
            embeddings.len(),
            expected_count
        );
    }
    for (index, embedding) in embeddings.iter().enumerate() {
        if embedding.len() != expected_dim {
            bail!(
                "embedding {index} has dim {}, expected {}",
                embedding.len(),
                expected_dim
            );
        }
        if !embedding.iter().all(|value| value.is_finite()) {
            bail!("embedding {index} contains a non-finite value");
        }
        let norm: f32 = embedding
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        if (norm - 1.0).abs() > 1e-3 {
            bail!("embedding {index} has norm {norm}, expected unit norm");
        }
    }
    Ok(())
}

/// Point fastembed at the conventional HuggingFace cache when the user
/// has not configured one. fastembed's `pull_from_hf` prefers `HF_HOME`
/// (used as the cache root directly), then `FASTEMBED_CACHE_DIR`, then
/// a relative `.fastembed_cache` in the CWD; the last option would
/// split weights between the CLI's and the daemon's working
/// directories, so materialize the default cache dir here instead.
static CACHE_DIR_CONFIGURED: std::sync::Once = std::sync::Once::new();

fn configure_cache_dir() {
    CACHE_DIR_CONFIGURED.call_once(|| {
        if explicit_cache_env_is_set(
            std::env::var_os("HF_HOME").as_deref(),
            std::env::var_os("FASTEMBED_CACHE_DIR").as_deref(),
        ) {
            return;
        }
        if let Some(home_dir) = dirs::home_dir() {
            let default_cache = home_dir.join(".cache").join("huggingface").join("hub");
            // SAFETY: this mutation runs at most once (guarded by
            // `CACHE_DIR_CONFIGURED`), before any `from_hf` via this
            // function, and no crate code reads these env vars.
            unsafe {
                std::env::set_var("FASTEMBED_CACHE_DIR", default_cache);
            }
        }
    });
}

/// Whether either cache env var is set to a non-empty value. Empty
/// strings fall through to the next precedence level instead of
/// being passed to fastembed as an empty path.
fn explicit_cache_env_is_set(
    hf_home: Option<&std::ffi::OsStr>,
    fastembed_cache_dir: Option<&std::ffi::OsStr>,
) -> bool {
    [hf_home, fastembed_cache_dir]
        .into_iter()
        .flatten()
        .any(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_registry_lookup_known() {
        let spec = ModelRegistry::lookup("qwen3-embedding-0.6b");
        assert!(spec.is_some(), "qwen3-embedding-0.6b should be in registry");
        let spec = spec.unwrap();
        assert_eq!(spec.name, "qwen3-embedding-0.6b");
        assert_eq!(spec.hf_repo, "Qwen/Qwen3-Embedding-0.6B");
        assert_eq!(spec.max_length, 1024);
        assert_eq!(spec.embedding_dim, 1024);
    }

    #[test]
    fn explicit_cache_env_is_set_requires_non_empty_value() {
        use std::ffi::OsStr;
        assert!(explicit_cache_env_is_set(Some(OsStr::new("/homes")), None));
        assert!(explicit_cache_env_is_set(None, Some(OsStr::new("/cache"))));
        assert!(!explicit_cache_env_is_set(None, None));
        assert!(!explicit_cache_env_is_set(Some(OsStr::new("")), None));
        assert!(!explicit_cache_env_is_set(
            Some(OsStr::new("")),
            Some(OsStr::new(""))
        ));
        assert!(explicit_cache_env_is_set(
            Some(OsStr::new("")),
            Some(OsStr::new("/cache"))
        ));
    }

    #[test]
    fn model_registry_lookup_unknown() {
        assert!(ModelRegistry::lookup("not-a-model").is_none());
        assert!(ModelRegistry::lookup("retired-model-v1").is_none());
        // The pre-refactor default, stored in existing user configs:
        // must fail lookup loudly rather than silently reuse a Qwen3 index.
        assert!(ModelRegistry::lookup("nomic-embed-text-v1.5").is_none());
    }

    #[test]
    fn validate_embeddings_accepts_unit_norm_vectors() {
        let embeddings = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
        assert!(validate_embeddings(&embeddings, 2, 2).is_ok());
    }

    #[test]
    fn validate_embeddings_rejects_wrong_count() {
        let embeddings = vec![vec![1.0, 0.0]];
        assert!(validate_embeddings(&embeddings, 2, 2).is_err());
    }

    #[test]
    fn validate_embeddings_rejects_wrong_dim() {
        let embeddings = vec![vec![1.0, 0.0, 0.0]];
        assert!(validate_embeddings(&embeddings, 1, 2).is_err());
    }

    #[test]
    fn validate_embeddings_rejects_non_finite_value() {
        let embeddings = vec![vec![f32::NAN, 0.0]];
        assert!(validate_embeddings(&embeddings, 1, 2).is_err());
    }

    #[test]
    fn validate_embeddings_rejects_non_unit_norm() {
        let embeddings = vec![vec![2.0, 0.0]];
        assert!(validate_embeddings(&embeddings, 1, 2).is_err());
    }

    // Model-dependent tests (normalization, truncation) live in
    // tests/integration_network.rs as #[ignore]d tests, run with
    // `cargo test -- --ignored`.
}
