---
title: "Investigate search score saturation — all results return score 1.0"
completed: 2026-12-20
related:
  261220-refactor-fastembed-qwen3-embedder: superseding fix — root cause resolved via backend replacement (fastembed Qwen3), not Options A–D
---

# Investigate search score saturation — all results return score 1.0

**Resolved (2026-12-20):** the fix landed as a backend replacement in
`261220-refactor-fastembed-qwen3-embedder` (Phases 1–3): the burn
Wgpu backend that produced NaN embeddings at ≥512 tokens is deleted,
replaced by fastembed `Qwen/Qwen3-Embedding-0.6B` with an `embed_batch`
NaN guard. Verification: rebuilt index scanned clean (329/329 finite,
unit-norm) and search scores are varied (top hit 0.9812, not 1.0000).
Options A–D were not pursued — the root cause was the backend, not
normalization or chunking. The Investigation section below remains
the evidence record.

## Background

Smoke test (2026-04-12) on C++ repos (asio, fmtlib, nlohmann-json — 6412 chunks) showed all search results returning score 1.0 regardless of query relevance. It is unclear whether this is a `SearchIndex` normalization bug or expected behavior when all indexed content is in a tight embedding cluster (C++ code).

**Update (2026-12-19):** root cause identified — not a normalization bug and not content-dependent. See Investigation below. Symptom also reproduces on Rust-only indexes (this repo, 334 chunks), so it is not specific to C++ content.

## Investigation (2026-12-19) — root cause identified

### Symptom

Every `search` result returns score exactly `1.0000` with arbitrary ranking (e.g. `"GitRepoState"` returns `src/chunker/cpp.rs` chunks; the real definition in `src/store.rs` never appears). Reproduces in-process (`CARGO_DEBRIEF_NO_DAEMON=1`) and via the daemon. `overview` is unaffected (never touches embeddings).

### Root-cause chain (all steps empirically verified)

1. **The burn 0.21.0-pre.3 Wgpu backend produces NaN or corrupted embeddings for sequences at ~512 tokens.** The boundary is sharp (511 clean, 512 NaN) and batch-shape dependent:

   | shape | seq=512 result |
   |---|---|
   | batch=1 | all NaN (511 fine) |
   | batch=2, padded | NaN |
   | batch=2, unpadded | clean |
   | batch=32 | finite but semantically corrupted (~0.125 vs everything) |
   | batch=64 (daemon batch size) | 57–64/64 NaN |
   | seq ≤ ~448, any batch size tested | clean (in-batch == alone, cos=1.0) |

   Exact-512 (a power of two) boundary suggests a WGPU workgroup/shared-memory limit in a pre-release backend kernel.

2. **61/334 chunks of this repo are ≥512 tokens**; the tokenizer (`max_length: 512`, `TruncationStrategy::LongestFirst`) truncates them to exactly 512. Every daemon index batch (size 64) contains at least one such chunk.

3. **The daemon wrote 313/334 NaN embeddings to `.git/debrief/index.bin`** (verified by loading the index via `store::load_index` and scanning for NaN).

4. **NaN embeddings saturate the score:** anndists 0.1.5 `DistCosine::eval` computes `if res.1 > zero && res.2 > zero { 1 - cos } else { 0 }`. NaN fails the norm comparisons (`NaN > 0` is false), so it falls to the `else` branch → `distance = 0` → `search.rs` computes `raw_similarity = (1.0 - 0.0).clamp(0,1) = 1.0` for every result → all scores exactly 1.0000, ranking arbitrary.

### Ruled out

- **Embedder health for short texts:** diverse, L2-normalized 768-d vectors (cos 0.33–0.42 between unrelated texts, norms 1.0). Healthy below the 512-token boundary.
- **hnsw_rs / SearchIndex:** argument order matches the 0.3.4 signature (`max_nb_connection, max_elements, max_layer, ef_construction, f`); hnsw top-5 matches brute-force cosine top-5 exactly on the same embeddings; synthetic-vector unit tests in `src/search.rs` pass.
- **Store/serialization:** bincode round-trip is lossless; the NaNs are present in the embeddings themselves, not introduced by save/load.
- **Daemon vs in-process:** both affected; the daemon (batch=64) produces outright NaNs, the in-process path (batch=32 in tests) produces finite-but-corrupted embeddings.

### Verified fix boundary

Capping sequence length below ~512 is clean at batch=64 with realistic mixed content: ~384 and ~448 token texts → 0/64 NaN, in-batch == alone (cos=1.0). ~500+ tokens → 57/64 NaN.

## Options (not yet decided — no fix applied)

- **A. Cap `max_length` at 448** (`ModelSpec.max_length`, `src/embedder.rs:76`). One-constant change, keeps GPU acceleration, verified clean at batch=64. Cost: chunks >448 tokens truncated at the tail (head/signature preserved). Requires re-index.
- **B. Switch default backend to ort-cpu** (ONNX Runtime). Reference implementation, likely clean at 512. Cost: slower CPU embedding, ONNX model download, changes the GPU performance story. Needs verification.
- **C. NaN guard + retry.** Detect NaN/degenerate embeddings after `embed_batch` and re-embed affected chunks at a safe length. Robust against backend bugs regardless of length; more code and a second embedding pass.
- **D. Investigate/upgrade burn.** 0.21.0-pre.3 is a pre-release; the seq=512 Wgpu kernel bug may be fixed upstream. Fixes the root cause properly; biggest effort (upgrade + re-verify).
- **E. Replace `burn` with `fastembed`.** A contributor offered this as a replacement for `burn`; see the prototype comparison at https://github.com/kang-sw/cargo-debrief/compare/master...dwhjames:cargo-debrief:refactor-embedding. The `fastembed` crate seemed to offer a good match to the needs of the project. The contributor also considered `embed_anything`. (PR #1 comment, 2026-12-21.)

Regardless of option: the on-disk index contains NaN embeddings and must be rebuilt after the fix. Verify with `cargo test --test integration_network` (the `semantic_search_quality_smoke_test` failure has the same root cause) and a real query returning varied, relevant scores.

## Phases (original — superseded by Investigation above)

### Phase 1: Reproduce

Run `cargo run -- search "template specialization"` against a C++-only config and verify the score distribution. Then add Rust source (mixed content) to the index and check whether scores vary. Goal: determine whether saturation is content-dependent or always present.

### Phase 2: Investigate normalization

If the bug is confirmed, inspect `SearchIndex::search_by_vector` score computation. `hnsw_rs` raw cosine similarity returns values in [-1, 1]. Check whether the +1 normalization offset or the metadata boost is causing saturation to 1.0, and apply a fix that preserves relative ranking.
