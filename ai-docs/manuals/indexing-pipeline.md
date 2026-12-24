---
summary: Prescriptive contracts for chunkers, index serialization, embedder construction, and search scoring.
---

# Indexing Pipeline

## Serialization Contract

`Chunk`, `ChunkMetadata`, and `IndexData` are the shared serialization contract between the writer and every reader of the on-disk index (bincode).

- Any schema change to these types requires bumping `store::INDEX_VERSION` (currently `9`).
- `version` must remain the first serialized bincode field of `IndexData` so readers can reject stale indexes before decoding the rest.
- `store::current_backend()` returns `BackendTag::FastEmbedQwen3` unconditionally; a stored index with any other backend tag is treated as stale and re-indexed. The legacy `Wgpu`/`OrtCpu` variants are retained only for that mismatch detection.

## Chunker Invariants

- Chunkers always emit `embedding: None` and `origin: ChunkOrigin::Project`. Embedding and dependency tagging happen downstream; a chunker must never set either field itself.
- `derive_module_path` requires repo-relative paths; do not pass absolute paths.

## Extension Checklists

Adding a language chunker:

1. Implement the `Chunker` trait for the new language.
2. Wire the new variant into the `Language` enum.
3. Add dispatch for it in `src/chunker/mod.rs`.

Adding a new Rust AST item kind:

1. Update both passes in `src/chunker/rust.rs` (the item-discovery pass and the chunk-emission pass) so the kind is both found and chunked.

## Embedder Contract

- `service::build_embedder` is the sole embedder construction point. Never construct an embedder inline elsewhere.
- Single backend, no cargo feature flags: fastembed 8.0.0 `Qwen3TextEmbedding` for `Qwen/Qwen3-Embedding-0.6B` (candle F32, `max_length` 1024, dim 1024), Metal preferred with CPU fallback. `Embedder::load` takes only the model name; fastembed owns download and inference.
- Cache resolution (in `Embedder::load` via `configure_cache_dir`): an explicit `HF_HOME` or `FASTEMBED_CACHE_DIR` is respected as-is; otherwise `FASTEMBED_CACHE_DIR` defaults to `~/.cache/huggingface/hub`. Do not reintroduce a `cache_dir` argument or a per-backend cache layout.
- `embed_batch` returns `Ok(vec![])` for empty input and validates every vector (count, dim, finiteness, unit norm) before it reaches the index. Callers must not re-normalize.
- Adding a model requires a `KNOWN_MODELS` entry in `src/embedder.rs` and verification that its dim matches the stored index, since `hnsw_rs` `DistCosine` panics on dimension mismatch.

## Search Scoring Contract

- Symbol-name boosts (`+0.3` for an exact match, `+0.1` for a prefix match) intentionally allow scores above `1.0`. Do not clamp scores to `1.0`.
- The dependency origin penalty (`-0.1`, applied after boosting) is a soft preference, not a filter; dependency chunks remain in results, ranked lower.

## Dependency Residue (Phase-3 Note)

`src/deps.rs` was removed in `4a494f3`. `ChunkOrigin::Dependency` remains in the schema as residue until `260409-epic-multi-language-sources` Phase 3 introduces `.debrief/deps/<key>.bin`.
