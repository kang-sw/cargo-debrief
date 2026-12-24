---
domain: embedder
description: "Text embedding inference: ModelRegistry, single fastembed Qwen3 backend (candle/Metal with CPU fallback), cache resolution, and the embed_batch NaN guard"
sources:
  - src/
related:
  service: "build_embedder is the sole Embedder construction point; called before every index or search"
  search: "Embedding dimension from Embedder must match vectors stored in the index at search time"
---

# Embedder — Mental Model

## Entry Points

- `src/embedder.rs` — `ModelRegistry`, `ModelSpec`, `Embedder`

## Module Contracts

- `ModelRegistry::lookup` returns `None` for any name not in the hardcoded
  `KNOWN_MODELS` slice. There is no runtime registration; adding a model
  requires editing the slice in source. The slice currently has one entry:
  `qwen3-embedding-0.6b` → HF repo `Qwen/Qwen3-Embedding-0.6B`,
  `max_length` 1024, `embedding_dim` 1024.
- **One backend, no feature flags.** `Embedder` wraps fastembed 8.0.0's
  `Qwen3TextEmbedding` (candle backend, `default-features = false`,
  features `["qwen3", "metal"]`). There are no `wgpu`/`ort-cpu` features,
  no `#[cfg]`-gated `Embedder` definitions, and no build-time device
  choice. `Embedder::load` takes only a model name — no `cache_dir`.
- **Device selection is runtime:** `Device::new_metal(0)` first; on error,
  fall back to `Device::Cpu` with a `warn!` (CPU F32 is ~23× slower at
  512-token inputs). First load runs inside `tokio::task::spawn_blocking`
  (cold download ~1 min; warm Metal load ~0.46 s). `Qwen3TextEmbedding::embed`
  takes `&self`, so `Embedder` holds the model directly — no `Mutex`.
- **Cache resolution** (`configure_cache_dir`, called before the first
  `from_hf`): if `HF_HOME` or `FASTEMBED_CACHE_DIR` is set, respect it
  as-is; otherwise set `FASTEMBED_CACHE_DIR` to
  `~/.cache/huggingface/hub` (via `unsafe std::env::set_var`, edition
  2024). If there is no home dir, leave the env unset and fastembed
  falls back to a relative `.fastembed_cache` under the CWD. Note
  fastembed's upstream quirk: when `HF_HOME` is set it is used as the
  cache root *directly* (the `models--…` directory sits under it, no
  `hub/` subdir is joined).
- **Downloads are owned by fastembed** (`from_hf` pulls the model from
  HuggingFace on first use). There is no download helper, no direct
  `tokenizers` or `reqwest` dependency (tokenizers remains transitive
  via fastembed), and no model-file layout to keep in sync.
  `from_hf` exposes no revision parameter, so the resolved snapshot hash
  is recorded in the refactor ticket's Phase 2 result instead of being
  pinned in code.
- `embed_batch` validates every result before returning: count matches
  input, each vector is `embedding_dim` long, all values finite, and the
  norm is 1.0 within 1e-3. Any violation `bail!`s — this is
  backend-independent insurance against silent score saturation from a
  NaN-producing backend. `embed` pops the single result from `embed_batch`.
- **Documents are embedded bare; queries get an instruction prefix.**
  `search.rs` formats `QUERY_INSTRUCTION` (`Instruct: Given a web search
  query, retrieve relevant passages that answer the query\nQuery: {query}`)
  inline at the only `embedder.embed` call site. Do not add prefixes
  inside `embed_batch` — documents must stay bare.
- Texts exceeding `max_length` (1024 tokens) are truncated by fastembed;
  no error is raised. `embed_batch(&[])` returns `Ok(vec![])`.

## Coupling

- `service.rs` imports `ModelRegistry` directly to validate model names
  in `set_embedding_model`. Any new model added to `KNOWN_MODELS` is
  immediately accepted by the service without additional changes.
- `search.rs` consumes `Embedder` by reference in `SearchIndex::search`.
  The embedding dimension embedded in the `Chunk` must match the
  dimension the `Embedder` produces; a mismatch causes an HNSW cosine
  distance computation on mismatched-length slices (runtime panic in
  hnsw_rs, not a graceful error). The `INDEX_VERSION` bump and
  `BackendTag` mismatch check in `store.rs` enforce a rebuild when the
  backend changes.
- `store.rs` `current_backend()` returns `BackendTag::FastEmbedQwen3`
  (ungated). Legacy `Wgpu`/`OrtCpu` variants are retained only so a
  stale index written by an old backend reports a mismatch instead of
  decoding silently.

## Extension Points & Change Recipes

**Adding a new model:**

1. Add an entry to `KNOWN_MODELS` in `src/embedder.rs` (`hf_repo`,
   `max_length`, `embedding_dim`).
2. Bump `INDEX_VERSION` in `src/store.rs` and add a `BackendTag` variant
   — never mix embeddings from different backends in one index.
3. Re-run the ripgrep eval (`ai-docs/ref/search-quality-eval.md`) before
   merging; query-instruction handling in `search.rs` may need revisiting
   for a new model family.

## Common Mistakes

- **Embedding chunks with one backend and searching with another of a
  different dimension** — silent dimension mismatch at HNSW search time
  (runtime panic), not at index build time.
- **Assuming scores are comparable across models** — Qwen3 top-1 scores
  run lower than nomic's (mean 0.630 vs 0.666) while ranking equally
  well (15/24 relevance both). Compare relevance judgments, not raw
  score magnitude.
- **Adding a query prefix inside `embed_batch`** — breaks the
  bare-document / instructed-query asymmetry the prompt decision rests on.
- **Expecting a `.fastembed_cache` under the project root** — by default
  weights live in `~/.cache/huggingface/hub`; a relative cache appears
  only when no home dir is available.
