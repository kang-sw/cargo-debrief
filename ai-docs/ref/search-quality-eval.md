# Search Quality Evaluation Protocol

Standardized protocol for measuring cargo-debrief search quality.
Run after embedding model changes, chunker modifications, or search
algorithm updates to track quality regressions and improvements.

## Target Repository

**ripgrep** — `test-repos/ripgrep/` (shallow clone, pinned commit).
Must be fully indexed before running queries.

## Query Set

8 queries covering 4 categories. Each query evaluated on top-3 results.

### Symbol Lookup (exact match)

| ID | Query | Expected top-1 | Pass if |
|----|-------|----------------|---------|
| S1 | `Searcher` | `Searcher` struct overview | top-1 score > 0.85 |
| S2 | `BufReader` | (not in codebase) | top-1 score < 0.55 (no false confidence) |

### Semantic — Specific Topic

| ID | Query | Expected in top-3 | Pass if |
|----|-------|-------------------|---------|
| T1 | `ignore rules and gitignore` | `Gitignore` struct, `GitignoreBuilder` | relevance >= 2/3 |
| T2 | `file searching and filtering` | `Searcher::search_file`, `search_path` | relevance >= 2/3 |
| T3 | `printer output formatting` | `Standard<W>`, `print_matches` | relevance >= 1/3 |

### Semantic — Structural

| ID | Query | Expected in top-3 | Pass if |
|----|-------|-------------------|---------|
| R1 | `command line argument parsing` | `Flag` trait, `HiArgs`, parser dispatch | relevance >= 1/3 |
| R2 | `parallel directory walking` | `WalkBuilder`, `WalkParallel` | relevance >= 1/3 |

### Semantic — General

| ID | Query | Expected in top-3 | Pass if |
|----|-------|-------------------|---------|
| G1 | `regex pattern matching` | regex compilation/matching code | relevance >= 1/3 |

## Evaluation Procedure

1. Ensure ripgrep is fully indexed (`rebuild-index` from `test-repos/ripgrep/`)
2. For each query, run `search "<query>" --top-k 5`
3. Record per-result: rank, score, file, symbol name
4. Judge relevance of top-3: 0 (irrelevant), 1 (tangential), 2 (relevant)
5. Compute metrics

## Metrics

### Per-query

| Metric | Formula |
|--------|---------|
| Top-3 relevance | count of relevant results in top 3 (0-3) |
| Top-1 score | similarity score of rank 1 result |
| Precision@3 | relevant / 3 |

### Aggregate

| Metric | Formula |
|--------|---------|
| Overall relevance | sum of all top-3 relevance / (8 * 3) |
| Symbol accuracy | S1 pass + S2 pass / 2 |
| Semantic accuracy | (T1 + T2 + T3 + G1 pass count) / 4 |
| Structural accuracy | (R1 + R2 pass count) / 2 |

## Results Chart

Copy and fill this template for each evaluation run.

```
## Run: <date> — <description>

Model: <model name and version>
Chunker: <notable changes>
Index: <chunk count> chunks, <file count> files

| ID | Query                           | Top-1 Score | Top-3 Rel | Pass |
|----|---------------------------------|-------------|-----------|------|
| S1 | Searcher                        |             |           |      |
| S2 | BufReader                       |             |           |      |
| T1 | ignore rules and gitignore      |             |           |      |
| T2 | file searching and filtering    |             |           |      |
| T3 | printer output formatting       |             |           |      |
| R1 | command line argument parsing   |             |           |      |
| R2 | parallel directory walking      |             |           |      |
| G1 | regex pattern matching          |             |           |      |

Aggregate:
- Overall relevance: __/24 (__%）
- Symbol accuracy: __/2
- Semantic accuracy: __/4
- Structural accuracy: __/2

Notes:
- <observations, regressions, improvements>
```

## Baseline (2026-04-04, 5-file subset)

**Caveat:** Run on 5-file subset only (full index failed, P0 blocker).
R2 invalid — `walk.rs` not in subset.

Model: nomic-embed-text-v1.5
Index: 1,332 chunks, 5 files

| ID | Query                           | Top-1 Score | Top-3 Rel | Pass |
|----|---------------------------------|-------------|-----------|------|
| S1 | Searcher                        | 0.9043      | 3/3       | Y    |
| S2 | BufReader                       | 0.4899      | 1/3       | Y    |
| T1 | ignore rules and gitignore      | 0.7626      | 3/3       | Y    |
| T2 | file searching and filtering    | 0.6501      | 3/3       | Y    |
| T3 | printer output formatting       | 0.5677      | 2/3       | Y    |
| R1 | command line argument parsing   | 0.5741      | 0/3       | N    |
| R2 | parallel directory walking      | 0.5352      | 0/3       | N*   |
| G1 | regex pattern matching          | 0.7250      | 2/3       | Y    |

Aggregate:
- Overall relevance: 14/24 (58%)
- Symbol accuracy: 2/2
- Semantic accuracy: 4/4
- Structural accuracy: 0/2 (R2 invalid due to subset)

Notes:
- Subset test only. Full-repo baseline pending P0 fix.
- R2 failure is coverage gap, not search quality issue.
- R1 failure is micro-chunk problem (P1) + embedding model limitation.

## Run: 2026-04-04 — Full ripgrep, post-P0 batch split fix

Model: nomic-embed-text-v1.5
Chunker: no changes from baseline
Index: 3070 chunks, 100 files (CPU, 9m37s)

| ID | Query                           | Top-1 Score | Top-3 Rel | Pass |
|----|---------------------------------|-------------|-----------|------|
| S1 | Searcher                        | 0.7695      | 3/3       | N    |
| S2 | BufReader                       | 0.4966      | 0/3       | Y    |
| T1 | ignore rules and gitignore      | 0.7881      | 3/3       | Y    |
| T2 | file searching and filtering    | 0.7040      | 2/3       | Y    |
| T3 | printer output formatting       | 0.6034      | 0/3       | N    |
| R1 | command line argument parsing   | 0.6184      | 1/3       | Y    |
| R2 | parallel directory walking      | 0.6495      | 3/3       | Y    |
| G1 | regex pattern matching          | 0.6985      | 3/3       | Y    |

Aggregate:
- Overall relevance: 15/24 (62.5%)
- Symbol accuracy: 1/2
- Semantic accuracy: 3/4
- Structural accuracy: 2/2

Notes:
- P0 fix validated: full repo indexes without crash (3070 chunks, not ~26K as estimated).
- R1, R2 improved: index now includes parse.rs, config.rs, walk.rs.
- S1 regressed: overview chunk diluted by more `impl Searcher` method chunks (0.90 → 0.77).
- T3 regressed: micro-chunk competition worse with full index.
- S1, T3 failures are P1 micro-chunk merging targets.
- GPU/CoreML: SIGTERM at 4m25s, "Context leak" — not production-ready.

## Run: 2026-12-20 — Qwen3-Embedding-0.6B via fastembed (Phase 2 gate)

Model: Qwen/Qwen3-Embedding-0.6B (fastembed 8.0.0, candle/Metal,
F32, max_length 1024, dim 1024), snapshot
`97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3`. Queries use the
`Instruct:` prefix (documents bare); see
`261220-refactor-fastembed-qwen3-embedder` Resolved Questions §2.
Ripgrep pinned at commit `3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`
(2026-11-24, shallow clone).
Index: 2,009 chunks, 105 files

| ID | Query                           | Top-1 Score | Top-3 Rel | Pass |
|----|---------------------------------|-------------|-----------|------|
| S1 | Searcher                        | 0.8939      | 2/3       | Y    |
| S2 | BufReader                       | 0.5320      | 0/3       | Y    |
| T1 | ignore rules and gitignore      | 0.7401      | 2/3       | Y    |
| T2 | file searching and filtering    | 0.5441      | 2/3       | Y    |
| T3 | printer output formatting       | 0.5398      | 2/3       | Y    |
| R1 | command line argument parsing   | 0.5747      | 2/3       | Y    |
| R2 | parallel directory walking      | 0.5936      | 2/3       | Y    |
| G1 | regex pattern matching          | 0.6224      | 3/3       | Y    |

Aggregate:
- Overall relevance: 15/24 (62.5%)
- Symbol accuracy: 2/2
- Semantic accuracy: 4/4
- Structural accuracy: 2/2

Top-3 hits judged relevant (2):
- S1: `pub struct Searcher`, `pub struct SearcherBuilder` (HiArgs tangential)
- S2: none (LineBufferReader ×2 tangential; no false confidence — top-1 0.5320 < 0.55)
- T1: `fn gitignore()` in `dir.rs` and `overrides.rs` (python gitignore bench tangential)
- T2: `struct Filter` in `walk.rs`, `fn search` in `simplegrep.rs` (File flag tangential)
- T3: `enum Printer`, `fn printer_contents` in `printer/src/standard.rs` (HyperlinkFormat tangential)
- R1: `impl Parser`, `fn parse_low` (test_line_number irrelevant)
- R2: `pub struct WalkParallel`, `fn walk_collect_parallel` (walk example tangential)
- G1: `enum PatternMatcher`, `pub struct RegexMatcher`, RegexMatcher testutil

Notes:
- All 8 queries pass — first full pass on this protocol. Overall
  relevance (15/24) matches the nomic full-index baseline, but the
  failures are gone: S1 (0.7695 → 0.8939) and T3 (0/3 → 2/3).
- Qwen3 scores run lower than nomic's (top-1 0.54–0.74 vs 0.60–0.79)
  but rank as well or better; the S1 > 0.85 threshold still passes.
  No evidence the `Instruct:` prompt is wrong — prompt unchanged.
- Fewer chunks than the nomic run (2,009 vs 3,070): chunker
  behaviour changed since April, not an embedder effect.

## Run: 2026-12-24 — Qwen3-Embedding-0.6B via fastembed (re-run of 2026-12-20 gate)

Model: Qwen/Qwen3-Embedding-0.6B (fastembed 8.0.0, candle/Metal,
F32, max_length 1024, dim 1024), snapshot
`97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3` (same as the
2026-12-20 run). Queries use the `Instruct:` prefix (documents bare).
Ripgrep pinned at commit `3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`.
Index: 2,009 chunks, 105 files (rebuilt with
`CARGO_DEBRIEF_NO_DAEMON=1 cargo-debrief rebuild-index` from
`test-repos/ripgrep/`; identical chunk/file counts to the
2026-12-20 run). Rebuild throughput: 2,009 chunks in 1m01s
(~33 chunks/s, Metal, batch 64, max_length 1024) — consistent
with the spike harness figure of 38.56 chunks/s at max_length 1024. This run records the full per-result top-3
(rank, score, file, symbol) that the 2026-12-20 run omitted.

Judgments: 2 = relevant, 1 = tangential, 0 = irrelevant.

### S1 — `Searcher` (top-1 > 0.85)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.8939 | crates/searcher/src/searcher/mod.rs:611-1095 | `pub struct Searcher` | 2 |
| 2 | 0.6490 | crates/core/flags/hiargs.rs:731-769 | `impl HiArgs` | 1 |
| 3 | 0.6417 | crates/searcher/src/searcher/mod.rs:300-601 | `pub struct SearcherBuilder` | 2 |

Top-3 relevance 2/3 — **pass** (top-1 0.8939 > 0.85).

### S2 — `BufReader` (top-1 < 0.55, no false confidence)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.5320 | crates/searcher/src/line_buffer.rs:207-285 | `pub(crate) struct LineBufferReader` | 1 |
| 2 | 0.5145 | crates/searcher/src/line_buffer.rs:218-224 | `impl LineBufferReader` | 1 |
| 3 | 0.4681 | crates/searcher/src/searcher/mod.rs:1041-1094 | `impl Searcher` | 0 |

Top-3 relevance 0/3 — **pass** (top-1 0.5320 < 0.55).

### T1 — `ignore rules and gitignore` (relevance >= 2/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.7401 | crates/ignore/src/dir.rs:1229-1239 | `fn gitignore()` | 2 |
| 2 | 0.7086 | crates/ignore/src/overrides.rs:236-246 | `fn gitignore()` | 2 |
| 3 | 0.6747 | crates/ignore/benches/workloads.rs:325-348 | `fn match_python_gitignore` | 1 |

Top-3 relevance 2/3 — **pass**.

### T2 — `file searching and filtering` (relevance >= 2/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.5296 | crates/grep/examples/simplegrep.rs:31-68 | `fn search` | 2 |
| 2 | 0.5268 | crates/core/flags/defs.rs:1990-2036 | `struct File` | 1 |
| 3 | 0.5239 | crates/core/main.rs:106-154 | `fn search` | 2 |

Top-3 relevance 2/3 — **pass**. Note: top-1 score (0.5296) and rank-2
hit (`struct File` in defs.rs) differ slightly from the 2026-12-20
run (top-1 0.5441, `struct Filter` in walk.rs) on the same snapshot
and chunk counts — HNSW/index-build nondeterminism, not model
drift. Relevance and pass outcome are unchanged.

### T3 — `printer output formatting` (relevance >= 1/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.5398 | crates/core/search.rs:202-221 | `pub(crate) enum Printer` | 2 |
| 2 | 0.4438 | crates/core/flags/defs.rs:3024-3134 | `impl Flag for HyperlinkFormat` | 1 |
| 3 | 0.4401 | crates/printer/src/standard.rs:1800-4014 | `fn printer_contents` | 2 |

Top-3 relevance 2/3 — **pass**.

### R1 — `command line argument parsing` (relevance >= 1/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.5747 | crates/core/flags/defs.rs:3944-3956 | `fn test_line_number` | 0 |
| 2 | 0.5731 | crates/core/flags/parse.rs:220-292 | `impl Parser` | 2 |
| 3 | 0.5631 | crates/core/flags/parse.rs:63-112 | `fn parse_low` | 2 |

Top-3 relevance 2/3 — **pass**.

### R2 — `parallel directory walking` (relevance >= 1/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.5936 | crates/ignore/src/walk.rs:1454-1587 | `pub struct WalkParallel` | 2 |
| 2 | 0.5880 | crates/ignore/examples/walk.rs:4-49 | `fn main` | 1 |
| 3 | 0.5780 | crates/ignore/src/walk.rs:2313-2327 | `fn walk_collect_parallel` | 2 |

Top-3 relevance 2/3 — **pass**.

### G1 — `regex pattern matching` (relevance >= 1/3)

| Rank | Score | File | Symbol | Judgment |
|------|-------|------|--------|----------|
| 1 | 0.6224 | crates/core/search.rs:192-196 | `pub(crate) enum PatternMatcher` | 2 |
| 2 | 0.6017 | crates/regex/src/matcher.rs:366-506 | `pub struct RegexMatcher` | 2 |
| 3 | 0.5922 | crates/searcher/src/testutil.rs:31-37 | `impl RegexMatcher` | 2 |

Top-3 relevance 3/3 — **pass**.

Aggregate:
- Overall relevance: 15/24 (62.5%)
- Symbol accuracy: 2/2
- Semantic accuracy: 4/4
- Structural accuracy: 2/2

Notes:
- Reproduces the 2026-12-20 outcome exactly at aggregate level:
  8/8 pass, 15/24 overall, identical top-1 scores except T2
  (see note above). Prompt unchanged.
