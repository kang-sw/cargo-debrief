# AGENTS.md - cargo-debrief

## Project Memory

Read at every session start, before other action:

1. **Preamble** - repo identity, project map/topology, and canonical flows live in this file's `## Project Orientation` section below; read the `repo` note layer at `ai-docs/ws-notes/` (one file per key) for volatile session context, `ai-docs/manuals/` for procedures, and the ticket status directories for current work. Keep only context a session must not re-derive.
2. **Project arc** - run `git log --oneline --graph -50`.
3. **Binding anchor** - when the task touches a topic declared under `## Workflow` -> `### Binding Anchor`, read the declared anchor before answering or editing.

## Response Discipline

- **Evidence before claims.** Run verification and read output before stating success.
- **No performative agreement.** Restate the requirement, verify, then act or push back.
- **Actions over words.** Prefer "Fixed. [what changed]" or the diff. Skip filler.

## Code Standards

1. **Descriptive naming.** Prefer self-documenting identifiers over abbreviated ones because names serve as implicit search metadata for RAG retrieval.

## Workflow

### Approval Protocol

- **Auto-proceed:** bug fixes, pattern-following additions, tests, boilerplate, single-module refactors.
- **Ask first:** new components/protocols, architecture changes, cross-module interfaces, observable behavior changes.
- **Always ask:** deleting functionality, changing protocol/API semantics, modifying persistence schema.

### Implementation Conventions

A worker reads the manual of every row whose `paths` match a file the change touches, before editing those paths.

| paths | manual |
|---|---|
| `src/chunk.rs, src/chunker/**, src/store.rs, src/embedder.rs, src/search.rs` | `ai-docs/manuals/indexing-pipeline.md` |
| `src/service.rs, src/config.rs, src/daemon.rs, src/ipc/**, src/main.rs, src/lib.rs` | `ai-docs/manuals/service-and-daemon.md` |
| `src/**, tests/**` | `ai-docs/manuals/testing.md` |

### Binding Anchor

<!-- Optional. Names one ticket a lead must read before answering or editing
     when the task touches one of the topics. When the project declares one,
     add a `text` code fence here holding both keys, each at the start of its
     own line:

       anchor: ai-docs/tickets/<status>/<stem>.md
       topics: [comma-separated topics]

     Both keys are required; an empty section, a section carrying only one
     key, or no section at all declares no anchor. Leave the section empty
     until the project declares one, and delete it when it declares none. -->

### Review Policy

<!-- Optional. This section's single `text` code fence is the one home for
     every review-policy key: `review-track`, `release-boundary`,
     `rendezvous-backend`, and `full-suite`. A second `### Review Policy`
     section would be shadowed by the first. When declaring a value, use:

       full-suite: <command or manual path | none>

     The range review sweep runs the declared full suite in parallel with
     its reviewers and clears a range only when it passes. Absent or `none`
     runs no suite. Leave the section body empty until the project declares
     a value. -->

```text
review-track: master
release-boundary: none
rendezvous-backend: canary
full-suite: ai-docs/manuals/testing.md
```

### Commit Rules

Auto-create one commit per logical unit. Include `## AI Context` explaining why the approach was chosen.

```text
<type>(<scope>): <summary>

<what changed - brief>

## AI Context
- <decision rationale, rejected alternatives, user directives, etc.>

## Ticket Updates                          # optional - ticket-driven only
- <ticket-stem>[: <optional-label>]
  > Forward: <future-phase finding>
```

### Context Window Discipline

- Source code is ground truth; load only docs relevant to the task.
- Update drifted docs on contact.

## Architecture Rules

1. **Single binary.** The tool ships as one binary with no external database or sidecar processes, serializing its vector index to disk.
2. **CLI-first.** The primary interface is the CLI, with a per-workspace background daemon lazy-spawned on first use and auto-expired on idle.
3. **Git-aware indexing.** Incremental re-indexing tracks per-git-root commits and dirty file hashes so unchanged files are never re-indexed.
4. **Single embedding backend.** `Embedder` uses fastembed `Qwen3TextEmbedding` (`Qwen/Qwen3-Embedding-0.6B`, dim 1024, max_length 1024) with no cargo feature flags, Metal preferred and CPU fallback.
5. **Library integration boundary.** Declare all domain modules in `src/lib.rs` rather than `src/main.rs` so offline and network integration tests share the public crate surface.

## Project Orientation

- **Repo identity.** Rust (2024 edition) CLI tool providing AST-aware RAG over codebases via tree-sitter chunking, local neural embeddings (fastembed `Qwen/Qwen3-Embedding-0.6B`, candle/Metal with CPU fallback), and `hnsw_rs` cosine vector search with symbol-name metadata boosting.
- **Project map / topology.** `src/main.rs` (CLI entry point), `src/lib.rs` (crate root), `src/chunk.rs`, `src/chunker/mod.rs`, `src/chunker/rust.rs`, `src/chunker/cpp.rs`, `src/config.rs`, `src/git.rs`, `src/store.rs`, `src/embedder.rs`, `src/search.rs`, `src/service.rs`, `src/daemon.rs`, `src/ipc/mod.rs`, `src/ipc/protocol.rs`, `src/ipc/unix.rs`, `src/ipc/windows.rs`; `tests/integration.rs`, `tests/integration_multi_language_sources.rs`, `tests/integration_network.rs`; `ai-docs/manuals/`, `ai-docs/ws-notes/`, `ai-docs/tickets/`, `ai-docs/ref/`, `ai-docs/.plans/`, `ai-docs/.old/`, `ai-docs/WORKFLOW.md`, `ai-docs/smoke-test.md`.
- **Canonical flows.** Single build profile: `cargo build` (fastembed, Metal with CPU fallback, no feature flags); offline test suite `cargo test` (network tests are `#[ignore]`d; see `ai-docs/manuals/testing.md`); CLI flows `add`/`sources`/`remove`, `search`/`overview` (auto-refresh via per-git-root incremental diffing), `rebuild-index [--source <path>]`, `set-embedding-model`, and `daemon status|stop`.

## Project Knowledge

- Project state and cross-session context live in `ai-docs/`.
- Workflow shape and plugin-less maintenance guidance live in `ai-docs/WORKFLOW.md`; read it only if the `ws` or `wsflow` `workflow-manual` MCP tool is not in your toolbox. It is explanatory and does not override plugin runtime or MCP parser behavior.
- Before creating or editing tickets, follow the ticket conventions and the shape of existing tickets under `ai-docs/tickets/`.
- Reference tickets by stem only, never full path; stems survive status moves.
- To check ticket completion or prior phase results, use `git log --grep=<ticket-stem>` and inspect `## Ticket Updates`.
- Claude Code compatibility is `CLAUDE.md` containing `@AGENTS.md`.
- **Language:** A ticket's frontmatter `title:` uses `workflow.lang` when set, otherwise English; the rest of the ticket is English. Other AI-authored docs, plans, commits, and code comments are English. Human-facing UI strings are exempt.

<!-- Inclusion test: keep a rule in this file only if it applies to every
     path and its body is one sentence after the bold name. A rule whose
     body takes more, or that applies to some paths only, goes in
     `ai-docs/manuals/<name>.md` and is declared under `## Workflow` ->
     `### Implementation Conventions` with the paths it covers. A rule a test can check becomes a test. A trap
     tied to one site becomes a code comment at that site. A fact about an
     external system goes in `ai-docs/ref/`. Context goes in this file's
     `## Project Orientation` section or the `repo` note layer; a procedure
     goes in `ai-docs/manuals/`. -->

<!-- Template Version: v0053 -->
