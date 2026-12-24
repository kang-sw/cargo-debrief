---
title: "Replace burn/ort embedding backends with fastembed Qwen3 (Metal)"
category: refactor
priority: high
related:
  260412-bug-search-score-saturation: root cause investigation — this ticket supersedes its Options A–D with a backend replacement
---

# Replace burn/ort embedding backends with fastembed Qwen3 (Metal)

## Goal

Embeddings come from a single backend — `fastembed` 8.0.0 running
`Qwen/Qwen3-Embedding-0.6B` on candle/Metal (CPU fallback) — behind the
existing `Embedder` seam, with the burn and ort-cpu backends removed.
This eliminates the NaN-embedding failure that saturated every search
score to `1.0000` (see `260412-bug-search-score-saturation`) and
retires the `wgpu` / `ort-cpu` feature split.

## Motivation

The root cause is not a fixable knob in the current stack: burn
0.21.0-pre.3 `Wgpu` produces NaN or corrupted embeddings at seq ≥ 512
(batch-shape dependent), and `anndists` maps NaN-norm vectors to
distance 0, so `search` returns score exactly `1.0000` with arbitrary
ranking. Option D (burn upgrade) is unproven; Options A–C (448 cap,
ort-cpu default, NaN guard) keep a broken backend or sacrifice
throughput. Both replacement candidates keep nomic v1.5 as ONNX/CPU
only — a GPU upgrade requires switching models. `fastembed` + Qwen3
was spiked and passed every gate (see Spike evidence):

- 0 non-finite at seq 448/511/512/600/768, batches 1/32/64, both
  devices; Metal↔CPU cos ≥ 0.999999, unit norms, dim 1024.
- Throughput: Metal 155.6 chunks/s short texts, 23.14 chunks/s at
  64×512-token (CPU F32 collapses to 0.99 chunks/s at long lengths).
- Search quality on this repo's real `RustChunker` output (305 chunks,
  18 hand-labeled queries, brute-force cosine, no boosting): file-level
  recall@5 18/18 under both bare and `Instruct:` variants; scores
  varied, well below 1.0 — no saturation.

## Spike evidence (2026-12-19)

Evaluated in an isolated crate outside this repo (not committed),
pinned to `fastembed = "=8.0.0"` features `["qwen3", "metal"]`,
`candle-core = "=0.11.0"`, `tokenizers = "1.0.0"`, model
`Qwen/Qwen3-Embedding-0.6B`, F32, Apple M4 Max. No `src/` changes.

**Correctness** (`max_length=1024`, so truncation cannot mask the
boundary; exact token counts via the model's `tokenizer.json`):
`Device::new_metal(0)` ok; warm loads CPU 1.84 s / Metal 0.46 s.
Metal vs CPU parity min cos 0.999999, 0 non-finite, unit norms, dim
1024. Length boundary: 0 non-finite at 448/511/512/600/768, batches
1/32/64, both devices; min cos(alone vs batch64) ≥ 0.999999. The burn
failure (57–64/64 NaN at 512, batch 64) does not reproduce. Throughput
(median of 3, batch 64): short texts Metal 155.6 vs CPU 9.72 chunks/s;
64×512-token Metal 23.14 vs CPU 0.99 chunks/s — CPU F32 collapses at
long lengths; Metal is the viable path.

**`max_length` ceiling.** `from_hf` accepts any `max_length` with no
validation against the config (only a special-token minimum check);
`config.max_position_embeddings` is 32768 and RoPE is computed
analytically from `seq_len`. Empirically, `max_length=8192` embeds
2048- and 4096-token texts finite and unit-norm. The practical
ceiling is dense-attention memory (no sliding window), not the API.

**Search quality.** Real `RustChunker` over `src/**/*.rs`: 305 chunks
from 18 files, embedded on Metal, batch 64, brute-force cosine only
(no HNSW, no metadata boosting — a floor for production search).
Re-run at 512 (2026-12-19), 1024 and 2048 (2026-12-20) with the same
harness and corpus:

| max_length | truncated | chunks/s | bare recall@5 strict / file | bare MRR strict / file | Instruct: recall@5 strict / file | Instruct: MRR strict / file |
|---|---|---|---|---|---|---|
| 512 | 21/305 | 23.75 | 17/18 / 18/18 | 0.707 / 0.917 | 18/18 / 18/18 | 0.671 / 0.944 |
| 1024 | 2/305 | 38.56 | 17/18 / 18/18 | 0.707 / 0.917 | 18/18 / 18/18 | 0.671 / 0.944 |
| 2048 | 2/305 | 37.13 | 17/18 / 18/18 | 0.707 / 0.917 | 18/18 / 18/18 | 0.699 / 0.972 |

Scores varied, well below 1.0 — no saturation at any length. The
instructed prompt rescues the one bare miss (`RustChunker::chunk`,
rank 12 → 2) and improves file-level MRR; bare keeps higher strict
MRR at 512/1024. Most strict rank-2/3 results are file-correct but
lose to module-overview catch-alls or test functions — a chunking
property, not an embedding failure. The two largest chunks are single
~300-line functions (`apply_incremental_updates` 2,440 tok,
`run_index_for_sources` 2,411 tok); the chunker has no oversized-
function splitting (only `MIN_METHOD_CHUNK_LINES = 5`, a minimum).

**Fastembed facts relevant to integration.** `Qwen3TextEmbedding::from_hf`
and `embed` are sync; `embed` groups texts by token length into
unpadded batches and returns L2-normalized `Vec<Vec<f32>>` (dim =
`hidden_size`, 1024); `embed` runs texts as given — no query/document
prefixes are added. Caching: `from_hf` → `pull_from_hf` uses `HF_HOME`
as the cache root if set, else `get_cache_dir()` =
`$FASTEMBED_CACHE_DIR` or a relative `.fastembed_cache` (spike proved
the relative default: weights landed in the spike crate's CWD). The
cache root contains `models--…` directly (no `hub/` subdir join).
Dependency conflicts: fastembed pins `ort =2.0.0-rc.15` and
`tokenizers = "1.0.0"` (this project: `ort =2.0.0-rc.12`,
`tokenizers = "0.19"`) — they cannot share one dependency graph;
integration removes `ort` entirely. `embed_anything` was rejected:
async `embed` returning an enum, no `max_length` override, and its
`metal` feature does not affect the ONNX path (silent CPU fallback).

## Resolved Questions

### 1. `max_length` — **RESOLVED: 1024**

1024 and 512 give identical recall@5/MRR on the 18-query harness;
2048 adds only a marginal instructed-MRR gain (0.699/0.972 vs
0.671/0.944) at the same throughput, and all three truncate the same
two chunks (>2048 tokens). 1024 covers 303/305 real chunks, is
faster than 512 (38.56 vs 23.75 chunks/s), and halves dense-attention
memory vs 2048, leaving headroom for larger C++ headers.

### 2. Prompt — **RESOLVED: `Instruct:` on queries only, spike-verified string**

A single `const QUERY_INSTRUCTION` in `src/search.rs`, formatted
inline at the one query-embedding call site (`SearchIndex::search`);
documents stay bare and metadata boosting still uses the raw query.
Exact string (as measured, including
the space after `Query:`):

```
Instruct: Given a web search query, retrieve relevant passages that answer the query
Query: {query}
```

The model-card template (`Query:{query}`, no space) was considered
and deferred: the spike-verified string is the only one with
measured evidence. The Phase 2 ripgrep eval is the gate that can
flip either the prompt or its whitespace before Phase 3.

### 3. Cache location — **RESOLVED: HF_HOME / default HF cache; drop `cache_dir`**

`Embedder::load(model_name)` takes no `cache_dir` parameter.
Resolution order in `load`, before the first `from_hf` call:

1. `HF_HOME` set → respect as-is (fastembed uses it as the cache
   root directly, with `models--…` under it — upstream quirk, not
   normalized here).
2. Else `FASTEMBED_CACHE_DIR` set → respect as-is.
3. Else set `FASTEMBED_CACHE_DIR` (via `std::env::set_var`, unsafe
   in edition 2024) to `<home>/.cache/huggingface/hub`
   (`dirs::home_dir()`); if no home dir, leave unset and fall back
   to fastembed's relative `.fastembed_cache`.

This keeps weights in the conventional HF cache, CWD-independent
(CLI and daemon share one cache), and removes the
`dirs::data_dir()/debrief/models` convention from `build_embedder`
and `tests/integration_network.rs::model_cache_dir()`. Phase 1
verifies by inspection after the first run that no `.fastembed_cache`
appears in the CWD. `from_hf` has no revision parameter, so the
snapshot hash resolved by the first integration run is recorded in
the Phase 2 result instead of being pinned in code.

### 4. Feature removal — **RESOLVED: cfg surface is exactly three files**

Verified by grep: `#[cfg(feature = …)]` appears only in
`src/lib.rs` (two `compile_error!` guards + `nomic_bert_burn` module),
`src/store.rs` (`current_backend` + one test), and `src/embedder.rs`.
No `DepsIndexData`/`DEPS_INDEX_VERSION` exists anymore (removed in
multi-language Phase 1). `tokenizers`, `reqwest`, `indicatif`, and
`futures-util` are used only in `src/embedder.rs` (its download
helpers), so all four are removable with the old backends.

## Design Decisions

- **One `Embedder` struct, fastembed-backed; old impls replaced in
  Phase 1, not layered.** A second `Embedder` definition cannot
  coexist with the two existing `#[cfg]`-gated ones, and an enum
  wrapper adds a dispatch layer for a backend count of one. Phase 1
  replaces both old impls (and the now-dead `ensure_model_files` /
  `download_file` helpers) and bumps `INDEX_VERSION` 8 → 9 with a
  new `BackendTag::FastEmbedQwen3` (ungated `current_backend()`).
  Burn/ort deps and `src/nomic_bert_burn.rs` survive Phase 1 as
  unused-but-compiling code so Phase 1 is independently revertible;
  Phase 3 deletes them.
- **`ModelRegistry` stays, with one entry.** `lookup`/`DEFAULT_MODEL`
  are consumed by `service.rs` (`build_embedder`, `set_embedding_model`)
  and tests; keeping the shape means a stored `nomic-embed-text-v1.5`
  config value fails `lookup` loudly instead of silently reusing a
  Qwen3 index. `ModelSpec` drops the file-path fields
  (`weights_path`/`config_path`/`tokenizer_path`) — fastembed owns
  download; keeps `name`, `hf_repo`, `max_length` (1024),
  `embedding_dim` (1024). `set_embedding_model` error text names the
  single known model.
- **NaN guard in `embed_batch`.** Validate count, dim, finiteness,
  and unit norm (tolerance 1e-3) after every `embed` call and `bail!`
  on violation — the saturation bug was silent until scores
  saturated, and the guard is backend-independent insurance.
- **Device fallback is logged, never silent.** `Device::new_metal(0)`
  → on error, `Device::Cpu` with a `warn!` noting CPU F32 is ~23×
  slower at 512 tokens. First load runs in `spawn_blocking` (cold
  download ~1 min; warm Metal load 0.46 s).
- **Dim change 768 → 1024 is transparent to search.** `Hnsw::new`
  infers dimension from inserted vectors; persistence safety comes
  from the `INDEX_VERSION` bump + `BackendTag` mismatch → `Ok(None)`
  → rebuild, plus `embedding_model` name staleness in
  `load_or_rebuild_index`. `service.rs`'s `EMBED_BATCH_SIZE = 64`
  is unchanged.
- **No `Mutex` on the model unless the compiler demands it.**
  `Qwen3TextEmbedding::embed` takes `&self`; hold the model directly
  and let Phase 1's build surface any `Send`/`Sync` requirement
  (wrap in `Mutex` only if needed).
- **Plan stays in the ticket; no `ai-docs/plans/` doc.** Plans in
  this repo are pre-implementation API-research docs for unfamiliar
  surfaces. The spike already produced that research for fastembed,
  and its findings are inlined above; a separate plan would duplicate
  the Phases. If Phase 1 uncovers an API surprise, add a plan doc
  and a `plans:` frontmatter link then.

## Phases

### Phase 1: Replace the Embedder with fastembed Qwen3

- `Cargo.toml`: add `fastembed = "=8.0.0"` (features
  `["qwen3", "metal"]`) and `candle-core = "=0.11.0"`. Keep
  `burn`/`burn-store`/`ort`/`tokenizers`/`reqwest`/`indicatif`/
  `futures-util` and the `wgpu`/`ort-cpu` features for now.
- `src/embedder.rs`: rewrite to a single `Embedder { model:
  Qwen3TextEmbedding }`. `load(model_name)` (no `cache_dir`): resolve the name via
  `ModelRegistry::lookup` and error on unknown names (preserves
  current behavior); cache env resolution per Resolved Questions §3; device Metal → CPU
  fallback with `warn!`; `spawn_blocking` around `from_hf`
  (`"Qwen/Qwen3-Embedding-0.6B"` via the registry, `DType::F32`,
  `max_length` 1024). `embed_batch` delegates to `model.embed` and
  applies the NaN/finiteness/dim/norm guard; `embed` pops the single
  result. Delete both old `Embedder` impls, `get_burn_device`,
  `ensure_model_files`, `download_file`, and the `ModelSpec` file-path
  fields. Update the `#[cfg(test)]` block: lookup asserts for the
  Qwen3 entry (dim 1024, max_length 1024), unknown/`nomic-…` → `None`;
  ignored tests assert dim 1024 and truncation at 1024.
- `src/service.rs`: `build_embedder` drops the `cache_dir` construction
  and calls `Embedder::load(&model_name)`; `set_embedding_model`
  error text updated to the single known model.
- `src/search.rs`: add `const QUERY_INSTRUCTION` (spike-verified
  string, Resolved Questions §2) and wrap the query in
  `SearchIndex::search` before `embedder.embed`; symbol boosting
  still uses the raw query.
- `src/store.rs`: add `BackendTag::FastEmbedQwen3`; make
  `current_backend()` ungated returning it; `INDEX_VERSION` 8 → 9.
  Update `backend_mismatch_returns_none` to use `BackendTag::Wgpu`
  as the "other" backend (drop its `#[cfg(feature = "wgpu")]`).
- `tests/integration_network.rs`: drop `model_cache_dir()`; call
  `Embedder::load(ModelRegistry::DEFAULT_MODEL)`; assert dim 1024
  (not 768); replace the burn-specific `burn_nomic_bert_…` test
  with a fastembed Qwen3 normalized-vector test.

**Success criteria**

- `cargo build` and `cargo build --no-default-features --features ort-cpu`
  both compile (old deps still present; only the Embedder changed).
- `CARGO_DEBRIEF_SKIP_NETWORK=1 cargo test` green.
- Network gate: the updated fastembed vector test in
  `tests/integration_network.rs` passes (dim 1024, unit norm,
  finite) — this is Phase 1's functional gate; full quality checks
  are Phase 2's.
- First `Embedder::load` run: weights land under
  `$HOME/.cache/huggingface/hub/models--Qwen--Qwen3-Embedding-0.6B/`
  (or the env-configured root), no `.fastembed_cache` in the CWD;
  record the resolved snapshot hash in the Phase 1 result.

**Result (2026-12-20, `fcbef0e`)** — all gates pass. `cargo build`
and `cargo build --no-default-features --features ort-cpu` compile
(only expected unused-dependency warnings for `reqwest`/`tokenizers`).
Offline suite: 71 unit + 15/16 integration green; the sole failure,
`daemon_spawn_status_stop`, reproduces identically on the unmodified
baseline (pre-existing, unrelated to this change). Network gate:
`fastembed_qwen3_produces_normalized_1024d_vectors` passes, as do
both ignored `embed_batch` tests. Resolved snapshot:
`97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3` under
`$HOME/.cache/huggingface/hub/models--Qwen--Qwen3-Embedding-0.6B/`
(already cached from the spike — shared default HF cache), and no
`.fastembed_cache` appeared in the CWD. `fastembed` needed
`default-features = false`: its defaults pull `onnx` → `ort`
rc.15, conflicting with the pinned rc.12 still present in Phase 1.

### Phase 2: Verification gate (do not proceed past this without passing)

- `cargo test` (unit + offline integration) green; `cargo test
  --test integration_network` passes, including the previously
  failing `semantic_search_quality_smoke_test`.
- Manual: `cargo run -- rebuild-index` on this repo, then
  `cargo run -- search "GitRepoState"` — expect `src/store.rs` with
  varied scores (not all `1.0000`). Scan the rebuilt index for NaN
  via `store::load_index` as in the bug investigation.
- Ripgrep eval protocol (`ai-docs/ref/search-quality-eval.md`):
  run the 8 queries against a rebuilt ripgrep index, record results
  in that doc; this is the gate that can flip the prompt decision
  (Resolved Questions §2) before Phase 3.
- Daemon path: confirm first-use spawn + a search through the
  daemon works (warm load is sub-second; the daemon holds the
  embedder).

**Success criteria**

- All of the above pass; snapshot hash from Phase 1 re-confirmed
  (same hash, or any drift recorded and re-verified).
- Ripgrep results recorded; any prompt flip decided here is applied
  as a one-constant change in `src/search.rs` before Phase 3.

**Result (2026-12-20)** — all gates pass. Automated: unit 71 passed;
integration 15/16 (sole failure `daemon_spawn_status_stop`, pre-existing
and unrelated — see `261220-bug-daemon-stop-timeout`); network suite
4/4 including `semantic_search_quality_smoke_test`. Manual: `rebuild-index`
indexed 21 files / 329 chunks; `search "GitRepoState"` returns
`src/store.rs` #1 at 0.9812 with varied scores down to 0.4164 — no
`1.0000` saturation. NaN scan via `store::load_index` (throwaway
example, uncommitted): 329/329 chunks embedded, 0 non-finite, all
1024-dim, norms in [0.999999, 1.000001]. Ripgrep eval: all 8 queries
pass, overall relevance 15/24 (62.5%), symbol 2/2, semantic 4/4,
structural 2/2 — recorded as `## Run: 2026-12-20` in
`ai-docs/ref/search-quality-eval.md` (ripgrep pinned at
`3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`; prompt unchanged —
no evidence the `Instruct:` string is wrong). Daemon: cold
first-use spawn served a search through the IPC path with identical
scores (0.9812 / 0.5654); `cargo-debrief daemon stop` via the CLI
stopped it cleanly — the integration test's Stop timeout is a
narrower, still-open failure tracked in
`261220-bug-daemon-stop-timeout`. Snapshot hash re-confirmed:
`97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3`, no `.fastembed_cache`
in the CWD. Phase 3 unblocked.

### Phase 3: Remove the old backends

- Delete `src/nomic_bert_burn.rs`; update the
  `src/ipc/protocol.rs` roundtrip fixture's example model name to
  the Qwen3 name (wire-format example only, no behavior change);
  remove the `wgpu` and `ort-cpu` features, the two `compile_error!`
  guards, and the
  `#[cfg(feature = "wgpu")] pub mod nomic_bert_burn;` line from
  `src/lib.rs`. Remove `burn`, `burn-store`, `ort`,
  `tokenizers = "0.19"`, `reqwest`, `indicatif`, `futures-util`
  from `Cargo.toml` (verify by grep that nothing else references
  them first).
- Update `ai-docs/mental-model/embedder.md` (single fastembed
  backend, cache resolution, NaN guard, Metal→CPU fallback) and
  `ai-docs/_index.md` (tech stack, architecture table, test counts).
- Move `260412-bug-search-score-saturation` to `done/`, noting the
  replacement rather than a cap/guard fix.

**Success criteria**

- `cargo build` and `CARGO_DEBRIEF_SKIP_NETWORK=1 cargo test` green
  with no feature flags required.
- `grep -rn 'wgpu\|ort-cpu\|burn\|nomic' src/ Cargo.toml` returns
  nothing; `Cargo.lock` contains `fastembed` and no `burn`/`ort`
  package entries; manual `search "GitRepoState"` still returns
  `src/store.rs` with varied scores.

**Result (2026-12-20)** — all gates pass. `src/nomic_bert_burn.rs`
deleted; `wgpu`/`ort-cpu` features and both `compile_error!` guards
removed from `src/lib.rs`; `burn`, `burn-store`, `ort`, `tokenizers`,
`reqwest`, `indicatif`, `futures-util` removed from `Cargo.toml`
(grep-verified unused outside the deletion set; `Cargo.lock` now has
`fastembed` and no `burn`/`ort` entries). Stale model-name fixtures
updated in `src/ipc/protocol.rs`, `tests/integration.rs`, and the
`embedder.rs` registry probe. `ai-docs/mental-model/embedder.md`
rewritten for the single fastembed backend; `ai-docs/_index.md`
tech stack, architecture table, and test counts refreshed (67 unit,
16 offline integration, 4 network). `260412-bug-search-score-saturation`
moved to `done/` crediting the replacement. Verification:
`cargo build` and `CARGO_DEBRIEF_SKIP_NETWORK=1 cargo test` run with
no feature flags — 67 unit passed, integration 15/16 with the sole
failure being the pre-existing `daemon_spawn_status_stop` (tracked in
`261220-bug-daemon-stop-timeout`); the 71→67 unit count drop is
exactly the four tests that lived in the deleted module. Manual
`search "GitRepoState"` returns `src/store.rs` #1 at 0.9812 followed
by 0.5654 — varied scores, identical to the Phase 2 run.

## Non-goals

- Signature-only chunks (separate hypothesis; A/B via the quality
  harness before any chunker change).
- BF16 dtype (untested; stay F32 unless parity is re-verified).
- Linux/Windows integration testing (Metal is macOS-only; CPU path
  correctness is established, performance is not).
- Burn upgrade (Option D) — fallback only if this ticket stalls.
- Pinning a model revision in code — `from_hf` exposes no revision
  parameter; the Phase 2 result records the resolved snapshot hash.

## Constraints

- Never mix embeddings from different backends in one index; the
  `INDEX_VERSION` bump + new `BackendTag` enforce a rebuild. The
  current on-disk index contains NaN embeddings and must be rebuilt.
- Pin `fastembed`, `candle-core`, and `tokenizers` (transitively
  via fastembed) with `=` — the candle feature graph is
  version-sensitive.
- `ort` cannot coexist with fastembed in one dependency graph
  (rc.12 vs rc.15); integration removes `ort`, it does not work
  around it.
