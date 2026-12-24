---
summary: Single fastembed build, offline vs network test commands, and manual smoke-test protocol.
---

# Testing

## Build

Single build profile, no cargo feature flags:

- `cargo build` — fastembed `Qwen/Qwen3-Embedding-0.6B` via candle, Metal preferred with CPU fallback.

The former `wgpu` (burn) and `ort-cpu` (ONNX Runtime) profiles were removed by `261220-refactor-fastembed-qwen3-embedder`.

## Test Commands

- Default offline suite: `cargo test` — the network integration tests are `#[ignore]`d and report as `ignored`, and need no model download.
- Full suite: `cargo test -- --ignored` — additionally runs the `#[ignore]`d network integration tests, which download the embedding model (~0.6B, `Qwen/Qwen3-Embedding-0.6B`) on first use and cache it in the HuggingFace cache (`HF_HOME`, else `FASTEMBED_CACHE_DIR`, else `~/.cache/huggingface/hub`).

## Test Layers

| Layer | Location |
|---|---|
| Unit | `src/*.rs` (`#[cfg(test)]` modules in each source file) |
| Offline integration | `tests/integration.rs`, `tests/integration_multi_language_sources.rs` |
| Network integration | `tests/integration_network.rs` (requires model download; `#[ignore]`d, run with `cargo test -- --ignored`) |

Run the offline suite by default. Run the network suite explicitly when a change touches embedding, model loading, or search quality.

## Smoke Test

For end-to-end verification against real codebases, follow the manual protocol in `ai-docs/smoke-test.md`.

## Debug Environment Variable

- `CARGO_DEBRIEF_NO_DAEMON=1` — disables the background daemon, forcing the in-process service path. Use it to debug daemon/IPC issues in isolation.
