use anyhow::{Context, Result};
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::config::AnalysisConfig;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::skeletonizer::{Skeleton, skeletonize};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatheredFile {
    pub path: String,
    pub content: String,
    pub skeleton: Option<Skeleton>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFailure {
    pub path: String,
    pub reason: String,
    pub diagnostic: Diagnostic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredGatherResult {
    pub files: Vec<GatheredFile>,
    pub failed: Vec<FileFailure>,
    pub diagnostics: Vec<Diagnostic>,
}

impl StructuredGatherResult {
    pub fn processed_paths(&self) -> Vec<String> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }
}
pub struct DiscoveryEngine;

impl DiscoveryEngine {
    #[inline(always)]
    fn hash_file(path: &Path) -> Result<String> {
        let contents = fs::read(path)
            .with_context(|| format!("Failed to read file for hashing: {}", path.display()))?;
        Ok(blake3::hash(&contents).to_hex().to_string())
    }

    fn should_include_entry(
        root: &Path,
        path: &Path,
        config: &AnalysisConfig,
        size_bytes: Option<u64>,
    ) -> bool {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();

        let size_ok = size_bytes
            .map(|size| config.allows_file_size(size))
            .unwrap_or(true);

        size_ok && config.includes_path(&rel)
    }

    fn requested_path_has_traversal(file_path_str: &str) -> bool {
        Path::new(file_path_str).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    }

    fn normalize_requested_path(file_path_str: &str) -> PathBuf {
        Path::new(file_path_str)
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn list_project_file_paths(root: &Path) -> Vec<String> {
        Self::list_project_file_paths_with_config(root, &AnalysisConfig::default())
    }

    pub fn list_project_file_paths_with_config(
        root: &Path,
        config: &AnalysisConfig,
    ) -> Vec<String> {
        let mut entries: Vec<String> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .filter_map(|e| {
                let size_bytes = e.metadata().ok().map(|m| m.len());
                if !Self::should_include_entry(root, e.path(), config, size_bytes) {
                    return None;
                }

                e.path()
                    .strip_prefix(root)
                    .ok()
                    .map(|rel| rel.to_string_lossy().to_string())
            })
            .collect();

        entries.sort_unstable();
        entries
    }

    pub fn compute_file_hashes(
        root: &Path,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> Result<(String, HashMap<String, FileCacheEntry>)> {
        Self::compute_file_hashes_with_config(root, cached, &AnalysisConfig::default())
    }

    pub fn compute_file_hashes_with_config(
        root: &Path,
        cached: &HashMap<String, FileCacheEntry>,
        config: &AnalysisConfig,
    ) -> Result<(String, HashMap<String, FileCacheEntry>)> {
        let entries: Vec<_> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .filter(|e| {
                let size_bytes = e.metadata().ok().map(|m| m.len());
                Self::should_include_entry(root, e.path(), config, size_bytes)
            })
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

    pub fn gather_files(root: &Path, files: &[String]) -> StructuredGatherResult {
        let results: Vec<(Option<GatheredFile>, Option<FileFailure>, Vec<Diagnostic>)> = files
            .par_iter()
            .map(|file_path_str| {
                if Self::requested_path_has_traversal(file_path_str) {
                    let diagnostic = Diagnostic::error(
                        DiagnosticCode::PathTraversalBlocked,
                        "path traversal outside project root",
                    )
                    .with_path(file_path_str.clone());

                    return (
                        None,
                        Some(FileFailure {
                            path: file_path_str.clone(),
                            reason: diagnostic.message.clone(),
                            diagnostic: diagnostic.clone(),
                        }),
                        vec![diagnostic],
                    );
                }

                let rel = Self::normalize_requested_path(file_path_str);
                let final_path = root.join(&rel);

                match fs::read_to_string(&final_path) {
                    Ok(content) => match skeletonize(&final_path, &content) {
                        Ok(skeleton) => {
                            let diagnostics: Vec<Diagnostic> = skeleton
                                .diagnostics()
                                .into_iter()
                                .map(|d| Diagnostic {
                                    path: Some(file_path_str.clone()),
                                    ..d
                                })
                                .collect();

                            (
                                Some(GatheredFile {
                                    path: file_path_str.clone(),
                                    content,
                                    skeleton: Some(skeleton),
                                }),
                                None,
                                diagnostics,
                            )
                        }
                        Err(e) => {
                            let diagnostic = Diagnostic::error(
                                DiagnosticCode::SkeletonizationFailed,
                                format!("Skeletonization failed: {e}"),
                            )
                            .with_path(file_path_str.clone());

                            (
                                Some(GatheredFile {
                                    path: file_path_str.clone(),
                                    content,
                                    skeleton: None,
                                }),
                                None,
                                vec![diagnostic],
                            )
                        }
                    },
                    Err(e) => {
                        let diagnostic =
                            Diagnostic::error(DiagnosticCode::FileReadFailed, e.to_string())
                                .with_path(file_path_str.clone());

                        (
                            None,
                            Some(FileFailure {
                                path: file_path_str.clone(),
                                reason: diagnostic.message.clone(),
                                diagnostic: diagnostic.clone(),
                            }),
                            vec![diagnostic],
                        )
                    }
                }
            })
            .collect();
        let mut files_out = Vec::new();
        let mut failed = Vec::new();
        let mut diagnostics = Vec::new();

        for (success, failure, file_diagnostics) in results {
            if let Some(file) = success {
                files_out.push(file);
            }
            if let Some(err) = failure {
                failed.push(err);
            }
            diagnostics.extend(file_diagnostics);
        }

        StructuredGatherResult {
            files: files_out,
            failed,
            diagnostics,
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
    fn list_project_file_paths_returns_sorted_relative_paths_without_prefix() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("b.rs"), "fn b() {}").unwrap();
        fs::create_dir_all(dir.path().join("nested")).unwrap();
        fs::write(dir.path().join("nested").join("a.py"), "def a(): pass").unwrap();

        let files = DiscoveryEngine::list_project_file_paths(dir.path());

        assert_eq!(files, vec!["b.rs", "nested/a.py"]);
    }

    #[test]
    fn list_project_file_paths_with_config_filters_paths() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::create_dir_all(dir.path().join("vendor")).unwrap();
        fs::write(dir.path().join("src").join("app.py"), "def run(): pass").unwrap();
        fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1").unwrap();

        let config = AnalysisConfig {
            include_roots: vec!["src".to_string(), "vendor".to_string()],
            exclude_roots: vec!["vendor".to_string()],
            ..AnalysisConfig::default()
        };

        let files = DiscoveryEngine::list_project_file_paths_with_config(dir.path(), &config);
        assert_eq!(files, vec!["src/app.py"]);
    }

    #[test]
    fn list_project_file_paths_respects_gitignore() {
        let dir = tempdir().unwrap();

        std::fs::create_dir(dir.path().join(".git")).unwrap();

        fs::write(dir.path().join(".gitignore"), "ignored.rs").unwrap();
        fs::write(dir.path().join("ignored.rs"), "fn ignored() {}").unwrap();
        fs::write(dir.path().join("visible.rs"), "fn visible() {}").unwrap();

        let files = DiscoveryEngine::list_project_file_paths(dir.path());

        assert_eq!(files, vec!["visible.rs"]);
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

        thread::sleep(Duration::from_secs(1));
        fs::write(&path, "fn a() { println!(\"hi\"); }").unwrap();

        let (_project_hash_2, hashes_2) =
            DiscoveryEngine::compute_file_hashes(dir.path(), &hashes_1).unwrap();
        let diff = DiscoveryEngine::diff_file_hashes(&hashes_2, &hashes_1);

        assert!(diff.changed.contains(&"a.rs".to_string()));
    }

    #[test]
    fn compute_file_hashes_with_config_skips_excluded_or_oversized_files() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::create_dir_all(dir.path().join("vendor")).unwrap();

        fs::write(dir.path().join("src").join("small.py"), "print('ok')").unwrap();
        fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1").unwrap();
        fs::write(dir.path().join("src").join("big.py"), "x".repeat(200)).unwrap();

        let config = AnalysisConfig {
            include_roots: vec!["src".to_string(), "vendor".to_string()],
            exclude_roots: vec!["vendor".to_string()],
            max_file_size_bytes: Some(100),
            ..AnalysisConfig::default()
        };

        let cached = HashMap::new();
        let (_project_hash, hashes) =
            DiscoveryEngine::compute_file_hashes_with_config(dir.path(), &cached, &config).unwrap();

        assert!(hashes.contains_key("src/small.py"));
        assert!(!hashes.contains_key("vendor/lib.py"));
        assert!(!hashes.contains_key("src/big.py"));
    }

    #[test]
    fn gather_files_returns_structured_per_file_inputs() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("service.py"), "def run():\n    pass\n").unwrap();
        fs::write(dir.path().join("notes.txt"), "plain text body\n").unwrap();

        let files = vec!["service.py".to_string(), "notes.txt".to_string()];
        let result = DiscoveryEngine::gather_files(dir.path(), &files);

        assert!(result.failed.is_empty());
        assert_eq!(result.processed_paths(), vec!["service.py", "notes.txt"]);

        assert_eq!(result.files.len(), 2);
        assert_eq!(result.files[0].path, "service.py");
        assert_eq!(result.files[0].content, "def run():\n    pass\n");
        assert!(result.files[0].skeleton.as_ref().unwrap().is_skeletonized());
        assert_eq!(result.files[1].path, "notes.txt");
        assert_eq!(result.files[1].content, "plain text body\n");
        assert_eq!(
            result.files[1].skeleton.as_ref().unwrap().status,
            crate::skeletonizer::SkeletonStatus::Unsupported
        );
    }

    #[test]
    fn gather_files_keeps_unsupported_files_and_reports_diagnostics() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("service.py"), "def run():\n    pass\n").unwrap();
        fs::write(dir.path().join("notes.txt"), "plain text body\n").unwrap();

        let files = vec!["service.py".to_string(), "notes.txt".to_string()];
        let result = DiscoveryEngine::gather_files(dir.path(), &files);

        assert!(result.failed.is_empty());
        assert_eq!(result.processed_paths(), vec!["service.py", "notes.txt"]);
        assert_eq!(result.files.len(), 2);
        assert!(result.files[0].skeleton.as_ref().unwrap().is_skeletonized());
        assert_eq!(
            result.files[1].skeleton.as_ref().unwrap().status,
            crate::skeletonizer::SkeletonStatus::Unsupported
        );

        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(
            result.diagnostics[0].code,
            DiagnosticCode::UnsupportedLanguage
        );
        assert_eq!(result.diagnostics[0].path.as_deref(), Some("notes.txt"));
    }
    #[test]
    fn gather_structured_context_reports_missing_files_as_failures() {
        let dir = tempdir().unwrap();

        let files = vec!["missing.py".to_string()];
        let result = DiscoveryEngine::gather_files(dir.path(), &files);

        assert!(result.files.is_empty());
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.failed[0].path, "missing.py");
    }

    #[test]
    fn gather_structured_context_blocks_path_traversal() {
        let dir = tempdir().unwrap();

        let files = vec!["../outside.py".to_string()];
        let result = DiscoveryEngine::gather_files(dir.path(), &files);

        assert!(result.files.is_empty());
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.failed[0].path, "../outside.py");
        assert_eq!(
            result.failed[0].diagnostic.code,
            DiagnosticCode::PathTraversalBlocked
        );
    }

    #[test]
    fn structured_gather_reports_failures_with_typed_records() {
        let dir = tempdir().unwrap();

        let files = vec!["../outside.py".to_string(), "missing.py".to_string()];
        let result = DiscoveryEngine::gather_files(dir.path(), &files);

        assert!(result.files.is_empty());
        assert_eq!(result.failed.len(), 2);
        assert_eq!(result.failed[0].path, "../outside.py");
        assert_eq!(
            result.failed[0].diagnostic.code,
            DiagnosticCode::PathTraversalBlocked
        );
        assert_eq!(result.failed[1].path, "missing.py");
        assert_eq!(
            result.failed[1].diagnostic.code,
            DiagnosticCode::FileReadFailed
        );

        assert_eq!(result.diagnostics.len(), 2);
    }

    #[test]
    fn structured_gather_result_helpers_report_empty_and_failures() {
        let empty = StructuredGatherResult {
            files: Vec::new(),
            failed: Vec::new(),
            diagnostics: Vec::new(),
        };

        assert!(empty.is_empty());
        assert!(!empty.has_failures());

        let with_failure = StructuredGatherResult {
            files: Vec::new(),
            failed: vec![FileFailure {
                path: "missing.py".to_string(),
                reason: "missing".to_string(),
                diagnostic: Diagnostic::error(DiagnosticCode::FileReadFailed, "missing")
                    .with_path("missing.py"),
            }],
            diagnostics: Vec::new(),
        };

        assert!(with_failure.is_empty());
        assert!(with_failure.has_failures());
    }
}
