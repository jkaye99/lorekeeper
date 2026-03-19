use anyhow::{Context, Result};
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::skeletonizer::{self, skeletonize};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct FileCacheEntry {
    pub hash: String,
    pub mtime: u64,
}

#[derive(Deserialize, Serialize)]
pub struct CacheEntry<T = ()> {
    pub project_hash: String,
    pub file_hashes: HashMap<String, FileCacheEntry>,
    pub metadata: Option<T>,
}

pub struct FileDiff {
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: Vec<String>,
}

impl FileDiff {
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty() || !self.deleted.is_empty()
    }
}

pub struct GatherResult {
    pub context: String,
    pub processed: Vec<String>,
    pub failed: Vec<(String, String)>,
}

pub struct DiscoveryEngine;

impl DiscoveryEngine {
    #[inline(always)]
    fn hash_file(path: &Path) -> Result<String> {
        let contents = fs::read(path)
            .with_context(|| format!("Failed to read file for hashing: {}", path.display()))?;
        Ok(blake3::hash(&contents).to_hex().to_string())
    }

    pub fn compute_file_hashes(
        root: &Path,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> Result<(String, HashMap<String, FileCacheEntry>)> {
        let entries: Vec<_> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .collect();

        let file_hashes: HashMap<String, FileCacheEntry> = entries
            .into_par_iter()
            .filter_map(|entry| {
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .to_string();

                let current_mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);

                let hash = cached
                    .get(&rel)
                    .filter(|e| e.mtime == current_mtime)
                    .map(|e| e.hash.clone())
                    .unwrap_or_else(|| Self::hash_file(path).unwrap_or_default());

                Some((
                    rel,
                    FileCacheEntry {
                        hash,
                        mtime: current_mtime,
                    },
                ))
            })
            .collect();

        let mut sorted_keys: Vec<&String> = file_hashes.keys().collect();
        sorted_keys.sort_unstable();

        let combined_capacity: usize = sorted_keys
            .iter()
            .map(|k| k.len() + file_hashes[*k].hash.len())
            .sum();
        let mut combined = String::with_capacity(combined_capacity);
        for key in sorted_keys {
            combined.push_str(key);
            combined.push_str(&file_hashes[key].hash);
        }
        let project_hash = blake3::hash(combined.as_bytes()).to_hex().to_string();

        Ok((project_hash, file_hashes))
    }

    pub fn diff_file_hashes(
        current: &HashMap<String, FileCacheEntry>,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> FileDiff {
        let mut changed: Vec<String> = Vec::new();
        let mut unchanged: Vec<String> = Vec::with_capacity(current.len());

        for (path, entry) in current {
            match cached.get(path) {
                Some(cached_entry) if cached_entry.hash == entry.hash => {
                    unchanged.push(path.clone());
                }
                _ => changed.push(path.clone()),
            }
        }

        let deleted: Vec<String> = cached
            .keys()
            .filter(|path| !current.contains_key(*path))
            .cloned()
            .collect();

        FileDiff {
            changed,
            deleted,
            unchanged,
        }
    }

    pub fn build_directory_tree(root: &Path) -> (String, usize) {
        let mut entries: Vec<String> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .filter_map(|e| {
                e.path().strip_prefix(root).ok().map(|rel| {
                    let mut s = String::with_capacity(rel.as_os_str().len() + 2);
                    s.push_str("./");
                    s.push_str(&rel.to_string_lossy());
                    s
                })
            })
            .collect();

        entries.sort_unstable();

        let count = entries.len();
        let tree = entries.join("\n");
        (tree, count)
    }

    pub fn gather_context(root: &Path, files: &[String]) -> GatherResult {
        Self::gather_with(root, files, |skeleton, content| {
            if skeleton.is_skeletonized() {
                skeleton.to_prompt_string()
            } else {
                content.to_string()
            }
        })
    }

    pub fn gather_compact_context(root: &Path, files: &[String]) -> GatherResult {
        Self::gather_with(root, files, |skeleton, _content| {
            if skeleton.is_skeletonized() {
                skeleton.to_compact_string()
            } else {
                String::new()
            }
        })
    }

    fn gather_with<F>(root: &Path, files: &[String], render: F) -> GatherResult
    where
        F: Fn(skeletonizer::Skeleton, &str) -> String + Sync,
    {
        let results: Vec<(Option<String>, Option<(String, String)>, String)> = files
            .par_iter()
            .map(|file_path_str| {
                let rel: std::path::PathBuf = std::path::Path::new(file_path_str)
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s),
                        _ => None,
                    })
                    .collect();

                let final_path = root.join(&rel);

                if !final_path.starts_with(root) {
                    let reason = "path traversal outside project root".to_string();
                    return (None, Some((file_path_str.clone(), reason)), String::new());
                }

                match fs::read_to_string(&final_path) {
                    Ok(content) => {
                        let body = skeletonize(&final_path, &content)
                            .map(|s| render(s, &content))
                            .unwrap_or_else(|_| content.clone());

                        if body.trim().is_empty() {
                            return (None, None, String::new());
                        }

                        let capacity = file_path_str.len() + body.len() + 25;
                        let mut block = String::with_capacity(capacity);
                        block.push_str("\n--- FILE: ");
                        block.push_str(file_path_str);
                        block.push_str(" ---\n");
                        block.push_str(&body);
                        block.push('\n');

                        (Some(file_path_str.clone()), None, block)
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        (None, Some((file_path_str.clone(), reason)), String::new())
                    }
                }
            })
            .collect();

        let mut processed = Vec::new();
        let mut failed = Vec::new();
        let total_context_capacity: usize = results.iter().map(|(_, _, block)| block.len()).sum();
        let mut context = String::with_capacity(total_context_capacity);

        for (success, failure, block) in results {
            if let Some(path) = success {
                processed.push(path);
                context.push_str(&block);
            }
            if let Some(err) = failure {
                failed.push(err);
            }
        }

        GatherResult {
            context,
            processed,
            failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::thread;
    use std::time::Duration;
    use tempfile::tempdir;

    #[test]
    fn diff_file_hashes_classifies_changed_deleted_and_unchanged() {
        let mut current = HashMap::new();
        current.insert(
            "a.rs".to_string(),
            FileCacheEntry {
                hash: "hash-a-new".to_string(),
                mtime: 2,
            },
        );
        current.insert(
            "b.rs".to_string(),
            FileCacheEntry {
                hash: "hash-b".to_string(),
                mtime: 2,
            },
        );

        let mut cached = HashMap::new();
        cached.insert(
            "a.rs".to_string(),
            FileCacheEntry {
                hash: "hash-a-old".to_string(),
                mtime: 1,
            },
        );
        cached.insert(
            "b.rs".to_string(),
            FileCacheEntry {
                hash: "hash-b".to_string(),
                mtime: 1,
            },
        );
        cached.insert(
            "c.rs".to_string(),
            FileCacheEntry {
                hash: "hash-c".to_string(),
                mtime: 1,
            },
        );

        let diff = DiscoveryEngine::diff_file_hashes(&current, &cached);

        assert!(diff.changed.contains(&"a.rs".to_string()));
        assert!(diff.unchanged.contains(&"b.rs".to_string()));
        assert!(diff.deleted.contains(&"c.rs".to_string()));
        assert!(diff.has_changes());
    }

    #[test]
    fn build_directory_tree_returns_sorted_relative_paths_with_prefix() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("b.rs"), "fn b() {}").unwrap();
        fs::create_dir_all(dir.path().join("nested")).unwrap();
        fs::write(dir.path().join("nested").join("a.py"), "def a(): pass").unwrap();

        let (tree, count) = DiscoveryEngine::build_directory_tree(dir.path());

        assert_eq!(count, 2);

        let lines: Vec<_> = tree.lines().collect();
        assert_eq!(lines, vec!["./b.rs", "./nested/a.py"]);
    }

    #[test]
    fn build_directory_tree_respects_gitignore() {
        let dir = tempdir().unwrap();

        std::fs::create_dir(dir.path().join(".git")).unwrap();

        fs::write(dir.path().join(".gitignore"), "ignored.rs").unwrap();
        fs::write(dir.path().join("ignored.rs"), "fn ignored() {}").unwrap();
        fs::write(dir.path().join("visible.rs"), "fn visible() {}").unwrap();

        let (tree, _count) = DiscoveryEngine::build_directory_tree(dir.path());

        assert!(tree.contains("visible.rs"));
        assert!(!tree.contains("ignored.rs"));
    }

    #[test]
    fn compute_file_hashes_returns_entries_and_stable_project_hash_without_changes() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("a.rs"), "fn a() {}").unwrap();
        fs::write(dir.path().join("b.py"), "def b(): pass").unwrap();

        let cached = HashMap::new();
        let (project_hash_1, hashes_1) =
            DiscoveryEngine::compute_file_hashes(dir.path(), &cached).unwrap();
        let (project_hash_2, hashes_2) =
            DiscoveryEngine::compute_file_hashes(dir.path(), &hashes_1).unwrap();

        assert_eq!(hashes_1.len(), 2);
        assert_eq!(hashes_2.len(), 2);
        assert_eq!(project_hash_1, project_hash_2);

        for (path, entry) in &hashes_1 {
            assert_eq!(hashes_2.get(path).unwrap().hash, entry.hash);
        }
    }

    #[test]
    fn compute_file_hashes_detects_content_change() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.rs");

        fs::write(&path, "fn a() {}").unwrap();
        let cached = HashMap::new();
        let (_project_hash_1, hashes_1) =
            DiscoveryEngine::compute_file_hashes(dir.path(), &cached).unwrap();

        // Ensure mtime granularity ticks on filesystems with 1-second precision.
        thread::sleep(Duration::from_secs(1));
        fs::write(&path, "fn a() { println!(\"hi\"); }").unwrap();

        let (_project_hash_2, hashes_2) =
            DiscoveryEngine::compute_file_hashes(dir.path(), &hashes_1).unwrap();
        let diff = DiscoveryEngine::diff_file_hashes(&hashes_2, &hashes_1);

        assert!(diff.changed.contains(&"a.rs".to_string()));
    }

    #[test]
    fn gather_context_uses_skeleton_for_supported_files_and_raw_text_for_unsupported() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("service.py"), "def run():\n    pass\n").unwrap();

        fs::write(
            dir.path().join("notes.txt"),
            "plain text body\nsecond line\n",
        )
        .unwrap();

        let files = vec!["service.py".to_string(), "notes.txt".to_string()];
        let result = DiscoveryEngine::gather_context(dir.path(), &files);

        assert_eq!(result.failed.len(), 0);
        assert_eq!(result.processed.len(), 2);

        assert!(result.context.contains("--- FILE: service.py ---"));
        assert!(
            result
                .context
                .contains("[SKETCH] Architectural skeleton of")
        );

        assert!(result.context.contains("--- FILE: notes.txt ---"));
        assert!(result.context.contains("plain text body"));
    }

    #[test]
    fn gather_compact_context_omits_unsupported_files() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("service.py"), "def run():\n    pass\n").unwrap();

        fs::write(dir.path().join("notes.txt"), "plain text body\n").unwrap();

        let files = vec!["service.py".to_string(), "notes.txt".to_string()];
        let result = DiscoveryEngine::gather_compact_context(dir.path(), &files);

        assert_eq!(result.failed.len(), 0);
        assert_eq!(result.processed, vec!["service.py".to_string()]);
        assert!(result.context.contains("--- FILE: service.py ---"));
        assert!(result.context.contains("[COMPACT]"));
        assert!(!result.context.contains("notes.txt"));
        assert!(!result.context.contains("plain text body"));
    }

    #[test]
    fn gather_context_reports_missing_files_as_failures() {
        let dir = tempdir().unwrap();

        let files = vec!["missing.py".to_string()];
        let result = DiscoveryEngine::gather_context(dir.path(), &files);

        assert!(result.processed.is_empty());
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.failed[0].0, "missing.py");
    }

    #[test]
    fn gather_context_blocks_path_traversal() {
        let dir = tempdir().unwrap();

        let files = vec!["../outside.py".to_string()];
        let result = DiscoveryEngine::gather_context(dir.path(), &files);

        assert!(result.processed.is_empty());
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.failed[0].0, "../outside.py");
    }
}
