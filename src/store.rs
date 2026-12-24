use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::chunk::Chunk;

// Warning: any change to the `Chunk`, `ChunkMetadata`, or `IndexData`
// serialization layout requires bumping `INDEX_VERSION`.
const INDEX_VERSION: u32 = 9;

// ---------------------------------------------------------------------------
// Git state tracking (Phase 1 of 260412-fix-incremental-indexing)
// ---------------------------------------------------------------------------

/// Snapshot of dirty (modified/untracked) files at index time.
/// Keys are repo-relative paths (relative to the git root).
/// Values are sha256 content hashes at the time of indexing.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct DirtySnapshot {
    pub file_hashes: HashMap<PathBuf, [u8; 32]>,
}

/// Per-git-root state recorded at index time.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct GitRepoState {
    pub last_indexed_commit: String,
    pub dirty_snapshot: DirtySnapshot,
}

/// Identifies which embedding backend produced this index.
/// On load, a mismatch triggers re-indexing to avoid mixing embeddings
/// from different backends in the same HNSW index.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendTag {
    Wgpu,
    OrtCpu,
    FastEmbedQwen3,
}

pub const fn current_backend() -> BackendTag {
    BackendTag::FastEmbedQwen3
}

// Warning: `version` must remain the first serialized field in bincode
// so older/newer binaries detect a version mismatch cleanly before
// decoding the remaining fields.
#[derive(Serialize, Deserialize)]
pub struct IndexData {
    version: u32,
    backend: BackendTag,
    /// Per-git-root state. Key = git root absolute path.
    pub git_states: HashMap<PathBuf, GitRepoState>,
    pub embedding_model: Option<String>,
    pub chunks: HashMap<PathBuf, Vec<Chunk>>,
}

impl IndexData {
    pub fn new() -> Self {
        Self {
            version: INDEX_VERSION,
            backend: current_backend(),
            git_states: HashMap::new(),
            embedding_model: None,
            chunks: HashMap::new(),
        }
    }
}

/// Save the index to disk. Creates parent directories if they don't exist.
pub fn save_index(path: &Path, data: &IndexData) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = bincode::serialize(data)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Load the index from disk.
/// Returns `Ok(None)` if the file doesn't exist, can't be deserialized (e.g. layout from an
/// older version), the version doesn't match `INDEX_VERSION`, or the backend tag doesn't match
/// the current build's backend. I/O errors are returned as `Err`.
pub fn load_index(path: &Path) -> Result<Option<IndexData>> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(path)?;
    let data: IndexData = match bincode::deserialize(&bytes) {
        Ok(d) => d,
        Err(_) => return Ok(None),
    };
    if data.version != INDEX_VERSION {
        return Ok(None);
    }
    if data.backend != current_backend() {
        return Ok(None);
    }
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, ChunkKind, ChunkMetadata, ChunkOrigin, ChunkType, Visibility};

    fn sample_chunk(name: &str) -> Chunk {
        Chunk {
            display_text: format!("fn {name}() {{}}"),
            embedding_text: format!("function {name}"),
            metadata: ChunkMetadata {
                symbol_name: name.to_string(),
                kind: ChunkKind::Function,
                chunk_type: ChunkType::Function,
                parent: None,
                visibility: Visibility::Pub,
                file_path: "src/lib.rs".to_string(),
                line_range: (1, 3),
                signature: Some(format!("fn {name}()")),
            },
            embedding: Some(vec![0.1, 0.2, 0.3]),
            origin: ChunkOrigin::Project,
        }
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");

        let mut data = IndexData::new();
        data.git_states.insert(
            PathBuf::from("/repo/root"),
            GitRepoState {
                last_indexed_commit: "abc123".to_string(),
                dirty_snapshot: DirtySnapshot::default(),
            },
        );
        data.embedding_model = Some("all-MiniLM-L6-v2".to_string());
        data.chunks.insert(
            PathBuf::from("src/lib.rs"),
            vec![sample_chunk("foo"), sample_chunk("bar")],
        );

        save_index(&path, &data).unwrap();
        let loaded = load_index(&path).unwrap().expect("expected Some");

        assert_eq!(loaded.version, INDEX_VERSION);
        let state = loaded
            .git_states
            .get(&PathBuf::from("/repo/root"))
            .expect("git_states entry should exist");
        assert_eq!(state.last_indexed_commit, "abc123");
        assert_eq!(loaded.embedding_model.as_deref(), Some("all-MiniLM-L6-v2"));

        let chunks = loaded.chunks.get(&PathBuf::from("src/lib.rs")).unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].metadata.symbol_name, "foo");
        assert_eq!(chunks[1].metadata.symbol_name, "bar");
    }

    #[test]
    fn missing_file_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nonexistent.bin");
        let result = load_index(&path).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn version_mismatch_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");

        save_index(&path, &IndexData::new()).unwrap();

        // Overwrite the first 4 bytes (version u32, little-endian) with a wrong version
        let mut bytes = std::fs::read(&path).unwrap();
        let bad_version: u32 = 999;
        bytes[..4].copy_from_slice(&bad_version.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();

        let result = load_index(&path).unwrap();
        assert!(result.is_none());
    }

    /// Verifies that an index produced by a different backend is treated as stale.
    #[test]
    fn backend_mismatch_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");

        // Construct an index with a non-current backend (Wgpu) and save it.
        let fake = IndexData {
            backend: BackendTag::Wgpu,
            ..IndexData::new()
        };
        save_index(&path, &fake).unwrap();

        // Loading should detect the backend mismatch and return None.
        let result = load_index(&path).unwrap();
        assert!(result.is_none(), "backend mismatch should return None");
    }

    #[test]
    fn parent_directory_creation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b").join("c").join("index.bin");
        assert!(!path.parent().unwrap().exists());

        save_index(&path, &IndexData::new()).unwrap();
        assert!(path.exists());
    }
}
