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
