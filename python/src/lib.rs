use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use lorekeeper_core::{
    DiscoveryEngine, FileCacheEntry, FileDiff, GatherResult, ItemKind, Skeleton, SkeletonItem,
    skeletonize as core_skeletonize,
};

// ── PyItemKind ────────────────────────────────────────────────────────────────

/// The kind of top-level construct a SkeletonItem represents.
#[pyclass(module = "lorekeeper", eq, frozen, from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyItemKind {
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Const,
    Static,
    TypeAlias,
    Class,
}

impl From<ItemKind> for PyItemKind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Function => PyItemKind::Function,
            ItemKind::Struct => PyItemKind::Struct,
            ItemKind::Enum => PyItemKind::Enum,
            ItemKind::Trait => PyItemKind::Trait,
            ItemKind::Impl => PyItemKind::Impl,
            ItemKind::Const => PyItemKind::Const,
            ItemKind::Static => PyItemKind::Static,
            ItemKind::TypeAlias => PyItemKind::TypeAlias,
            ItemKind::Class => PyItemKind::Class,
        }
    }
}

impl PyItemKind {
    fn as_str(&self) -> &'static str {
        match self {
            PyItemKind::Function => "Function",
            PyItemKind::Struct => "Struct",
            PyItemKind::Enum => "Enum",
            PyItemKind::Trait => "Trait",
            PyItemKind::Impl => "Impl",
            PyItemKind::Const => "Const",
            PyItemKind::Static => "Static",
            PyItemKind::TypeAlias => "TypeAlias",
            PyItemKind::Class => "Class",
        }
    }
}

#[pymethods]
impl PyItemKind {
    fn __str__(&self) -> &'static str {
        self.as_str()
    }
}

// ── PySkeletonItem ────────────────────────────────────────────────────────────

/// A single top-level item extracted from a source file.
///
/// Attributes:
///     name: The identifier name — e.g. `Config`, `new`, `DataProcessor`.
///           For impl items this is the type being implemented.
///           Empty string if no name node is found.
///     signature: The collapsed single-line signature with body replaced by
///                `{ ... }` (Rust) or `: ...` (Python).
///     kind: The PyItemKind of this construct.
///     range: A (start_byte, end_byte) tuple of this node's byte position in
///            the original source. Useful for extracting source text, linking
///            dependencies, or cross-file analysis without re-parsing.
///     methods: Signatures of child items for Impl, Trait, and Class nodes.
///              Empty for all other kinds.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PySkeletonItem {
    pub name: String,
    pub signature: String,
    pub kind: PyItemKind,
    pub range: (usize, usize),
    pub methods: Vec<String>,
}

impl From<SkeletonItem> for PySkeletonItem {
    fn from(item: SkeletonItem) -> Self {
        let methods = item.children.into_iter().map(|c| c.signature).collect();
        Self {
            name: item.name,
            signature: item.signature,
            kind: item.kind.into(),
            range: item.range,
            methods,
        }
    }
}

#[pymethods]
impl PySkeletonItem {
    fn __repr__(&self) -> String {
        format!(
            "SkeletonItem(kind='{}', name='{}')",
            self.kind.as_str(),
            self.name,
        )
    }

    /// Extracts the original source text of this item using its byte range.
    ///
    /// Args:
    ///     source: The full source text of the file this item was parsed from.
    ///             Must be the same string that was passed to skeletonize().
    ///
    /// Returns:
    ///     The original source text of this item including its full body,
    ///     not the collapsed signature.
    ///
    /// Example:
    ///     >>> content = open("src/lib.rs").read()
    ///     >>> skeleton = lorekeeper.skeletonize("src/lib.rs", content)
    ///     >>> for item in skeleton.items:
    ///     ...     print(item.extract(content))
    fn extract(&self, source: &str) -> PyResult<String> {
        let (start, end) = self.range;
        source
            .get(start..end)
            .map(|s| s.to_string())
            .ok_or_else(|| {
                PyValueError::new_err(format!(
                    "Range {}..{} is out of bounds for source of length {}",
                    start,
                    end,
                    source.len()
                ))
            })
    }
}

// ── PySkeleton ────────────────────────────────────────────────────────────────

/// The structured result of skeletonizing a source file.
///
/// Attributes:
///     path: The file path as a string.
///     items: Top-level items in source order.
///     is_skeletonized: Whether the file was successfully parsed and items
///                      were found. False for unsupported extensions or files
///                      with no structural nodes — fall back to original
///                      file content in those cases.
///
/// Example:
///     >>> skeleton = lorekeeper.skeletonize("views.py", content)
///     >>> if skeleton.is_skeletonized:
///     ...     fns = [i for i in skeleton.items if i.kind == lorekeeper.PyItemKind.Function]
///     ...     print(f"Found {len(fns)} functions")
///     ...     print(skeleton.to_prompt_string())
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PySkeleton {
    pub path: String,
    pub items: Vec<PySkeletonItem>,
    pub is_skeletonized: bool,
    // Rendered once during From<Skeleton> so the language context
    // stays in Rust and is not re-derived in the bindings.
    prompt_string: String,
}

#[pymethods]
impl PySkeleton {
    /// Renders the skeleton as a formatted string suitable for an LLM prompt.
    ///
    /// Container items render with children indented inside using
    /// language-appropriate block syntax (braces for Rust, colon for Python).
    fn to_prompt_string(&self) -> &str {
        &self.prompt_string
    }

    /// Returns the skeleton as a nested Python dict suitable for serialization
    /// or passing to an LLM as structured JSON.
    ///
    /// Shape:
    ///     {
    ///         "path": str,
    ///         "is_skeletonized": bool,
    ///         "items": [
    ///             {
    ///                 "name": str,
    ///                 "signature": str,
    ///                 "kind": str,         # e.g. "Function", "Impl", "Class"
    ///                 "range": [int, int],  # [start_byte, end_byte]
    ///                 "methods": [str]
    ///             }
    ///         ]
    ///     }
    ///
    /// Example:
    ///     >>> import json
    ///     >>> skeleton = lorekeeper.skeletonize("lib.rs", content)
    ///     >>> print(json.dumps(skeleton.to_dict(), indent=2))
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let dict = pyo3::types::PyDict::new(py);
        dict.set_item("path", &self.path)?;
        dict.set_item("is_skeletonized", self.is_skeletonized)?;

        let items_list = pyo3::types::PyList::empty(py);
        for item in &self.items {
            let item_dict = pyo3::types::PyDict::new(py);
            item_dict.set_item("name", &item.name)?;
            item_dict.set_item("signature", &item.signature)?;
            item_dict.set_item("kind", item.kind.as_str())?;
            item_dict.set_item("range", vec![item.range.0, item.range.1])?;
            item_dict.set_item("methods", &item.methods)?;
            items_list.append(item_dict)?;
        }

        dict.set_item("items", items_list)?;
        Ok(dict.into_any().into())
    }

    fn __repr__(&self) -> String {
        format!(
            "PySkeleton(path='{}', items={}, skeletonized={})",
            self.path,
            self.items.len(),
            self.is_skeletonized,
        )
    }

    /// Returns the number of top-level items in the skeleton.
    fn __len__(&self) -> usize {
        self.items.len()
    }

    /// Iterates over the top-level items in the skeleton.
    ///
    /// Example:
    ///     >>> for item in skeleton:
    ///     ...     print(item.name, item.signature)
    fn __iter__(slf: PyRef<'_, Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        // Wrap each item in Py<PySkeletonItem> so PyList::new can accept them.
        let py_items: Vec<Py<PySkeletonItem>> = slf
            .items
            .iter()
            .map(|item| Py::new(py, item.clone()))
            .collect::<PyResult<_>>()?;
        Ok(pyo3::types::PyList::new(py, py_items)?.into_any().into())
    }
}

impl From<Skeleton> for PySkeleton {
    fn from(skeleton: Skeleton) -> Self {
        let prompt_string = skeleton.to_prompt_string();
        let is_skeletonized = skeleton.is_skeletonized();
        let path = skeleton.path.clone();
        let items = skeleton
            .items
            .into_iter()
            .map(PySkeletonItem::from)
            .collect();
        Self {
            path,
            items,
            is_skeletonized,
            prompt_string,
        }
    }
}

// ── PyFileCacheEntry ──────────────────────────────────────────────────────────

/// Per-file cache state.
///
/// Stores the blake3 content hash and the file's mtime so incremental runs
/// can skip re-hashing files whose modification time is unchanged.
///
/// Args:
///     hash: The blake3 hex digest of the file contents.
///     mtime: Unix timestamp in seconds of the file's last modification.
///
/// Pass a dict of these keyed by relative path as the `cached` argument to
/// compute_file_hashes. Pass an empty dict for a cold start.
#[pyclass(module = "lorekeeper", get_all, from_py_object, new = "from_fields")]
#[derive(Clone, Debug)]
pub struct PyFileCacheEntry {
    pub hash: String,
    pub mtime: u64,
}

impl From<FileCacheEntry> for PyFileCacheEntry {
    fn from(e: FileCacheEntry) -> Self {
        Self {
            hash: e.hash,
            mtime: e.mtime,
        }
    }
}

impl From<PyFileCacheEntry> for FileCacheEntry {
    fn from(e: PyFileCacheEntry) -> Self {
        Self {
            hash: e.hash,
            mtime: e.mtime,
        }
    }
}

// ── PyFileDiff ────────────────────────────────────────────────────────────────

/// The result of diffing current file hashes against a cached state.
///
/// Attributes:
///     changed: Paths that are new or whose content has changed.
///     deleted: Paths present in the cache that no longer exist on disk.
///     unchanged: Paths whose content hash is identical to the cache.
///     has_changes: True if any files changed or were deleted.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PyFileDiff {
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: Vec<String>,
}

#[pymethods]
impl PyFileDiff {
    /// Returns True if any files have changed or been deleted.
    #[getter]
    fn has_changes(&self) -> bool {
        !self.changed.is_empty() || !self.deleted.is_empty()
    }
}

impl From<FileDiff> for PyFileDiff {
    fn from(d: FileDiff) -> Self {
        Self {
            changed: d.changed,
            deleted: d.deleted,
            unchanged: d.unchanged,
        }
    }
}

// ── PyGatherResult ────────────────────────────────────────────────────────────

/// The result of gathering and skeletonizing context for a set of files.
///
/// Attributes:
///     context: The assembled context string ready to pass to an LLM.
///     processed: Paths that were successfully read and skeletonized.
///     failed: List of (path, reason) tuples for files that could not be read.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PyGatherResult {
    pub context: String,
    pub processed: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl From<GatherResult> for PyGatherResult {
    fn from(r: GatherResult) -> Self {
        Self {
            context: r.context,
            processed: r.processed,
            failed: r.failed,
        }
    }
}

// ── Skeletonizer ──────────────────────────────────────────────────────────────

/// Produces a structured skeleton of a source file.
///
/// Supported languages: Rust (.rs), Python (.py).
/// All other file types return a Skeleton with is_skeletonized=False —
/// callers should fall back to the original file content in that case.
///
/// Args:
///     path: File path string — used for extension detection and labeling.
///     content: The full source text of the file.
///
/// Returns:
///     A PySkeleton with items, to_prompt_string(), and to_dict().
///
/// Raises:
///     ValueError: If tree-sitter fails to parse the file.
///
/// Example:
///     >>> with open("src/lib.rs") as f:
///     ...     content = f.read()
///     >>> skeleton = lorekeeper.skeletonize("src/lib.rs", content)
///     >>> for item in skeleton.items:
///     ...     print(item.kind, item.name, item.signature)
#[pyfunction]
#[pyo3(signature = (path, content))]
fn skeletonize(path: &str, content: &str) -> PyResult<PySkeleton> {
    core_skeletonize(Path::new(path), content)
        .map(PySkeleton::from)
        .map_err(|e| PyValueError::new_err(format!("Failed to skeletonize: {}", e)))
}

/// Skeletonizes a batch of files in parallel across all CPU cores.
///
/// This is significantly faster than calling skeletonize() in a Python loop
/// because the parallelism happens entirely in Rust — the Python GIL is
/// released for the duration of the batch and rayon distributes the
/// tree-sitter parsing work across all available cores.
///
/// Args:
///     files: A list of (path, content) tuples. Path is used for extension
///            detection and labeling. Content is the full source text.
///
/// Returns:
///     A list of PySkeleton values in the same order as the input.
///     Files that fail to parse return a PySkeleton with is_skeletonized=False
///     rather than raising — errors are not surfaced individually.
///     If you need per-file error details, use skeletonize() in a loop instead.
///
/// Example:
///     >>> import os
///     >>> files = [
///     ...     (path, open(path).read())
///     ...     for path in Path("src").rglob("*.rs")
///     ... ]
///     >>> skeletons = lorekeeper.skeletonize_files(files)
///     >>> parsed = [s for s in skeletons if s.is_skeletonized]
///     >>> print(f"Parsed {len(parsed)} of {len(files)} files")
#[pyfunction]
#[pyo3(signature = (files))]
fn skeletonize_files(py: Python<'_>, files: Vec<(String, String)>) -> Vec<PySkeleton> {
    // Release the GIL for the duration of the parallel parse so other Python
    // threads are not blocked while Rust works across all CPU cores.
    // allow_threads was renamed to detach in PyO3 0.28.
    py.detach(|| {
        use rayon::prelude::*;
        files
            .par_iter()
            .map(|(path, content)| {
                core_skeletonize(Path::new(path.as_str()), content.as_str())
                    .map(PySkeleton::from)
                    .unwrap_or_else(|_| PySkeleton {
                        path: path.clone(),
                        items: Vec::new(),
                        is_skeletonized: false,
                        prompt_string: String::new(),
                    })
            })
            .collect()
    })
}

// ── DiscoveryEngine ───────────────────────────────────────────────────────────

/// Builds a complete per-file hash map for the current project state.
///
/// Walks the project root respecting .gitignore and standard filters.
/// Hashing runs in parallel across all CPU cores. Uses mtime gating —
/// if a file's mtime matches the cached entry the cached hash is reused
/// without reading the file from disk.
///
/// Args:
///     root: Absolute path to the project root.
///     cached: Dict mapping relative path strings to PyFileCacheEntry values
///             from a previous run. Pass an empty dict for a cold start.
///
/// Returns:
///     A tuple of (project_hash, file_hashes) where project_hash is a
///     blake3 hex digest of the entire project state (includes file paths,
///     so renames are detected even when content is unchanged) and
///     file_hashes maps relative paths to PyFileCacheEntry values.
///
/// Raises:
///     RuntimeError: If the directory walk fails.
///
/// Example:
///     >>> # Cold start
///     >>> project_hash, hashes = lorekeeper.compute_file_hashes("/path/to/project", {})
///     >>> # Incremental — pass previous hashes to enable mtime gating
///     >>> project_hash2, hashes2 = lorekeeper.compute_file_hashes("/path/to/project", hashes)
///     >>> if project_hash != project_hash2:
///     ...     print("Project changed")
#[pyfunction]
#[pyo3(signature = (root, cached))]
fn compute_file_hashes(
    root: &str,
    cached: HashMap<String, PyFileCacheEntry>,
) -> PyResult<(String, HashMap<String, PyFileCacheEntry>)> {
    let rust_cached: HashMap<String, FileCacheEntry> =
        cached.into_iter().map(|(k, v)| (k, v.into())).collect();

    DiscoveryEngine::compute_file_hashes(Path::new(root), &rust_cached)
        .map(|(project_hash, hashes)| {
            let py_hashes = hashes.into_iter().map(|(k, v)| (k, v.into())).collect();
            (project_hash, py_hashes)
        })
        .map_err(|e| PyRuntimeError::new_err(format!("Failed to compute file hashes: {}", e)))
}

/// Diffs the current file hashes against a cached state.
///
/// The content hash is the source of truth — a file whose mtime changed
/// but whose content is identical will be correctly reported as unchanged.
///
/// Args:
///     current: File hashes from the current run (from compute_file_hashes).
///     cached: File hashes from the previous run.
///
/// Returns:
///     A PyFileDiff with changed, deleted, and unchanged path lists.
///
/// Example:
///     >>> diff = lorekeeper.diff_file_hashes(current_hashes, previous_hashes)
///     >>> if diff.has_changes:
///     ...     print(f"{len(diff.changed)} changed, {len(diff.deleted)} deleted")
#[pyfunction]
#[pyo3(signature = (current, cached))]
fn diff_file_hashes(
    current: HashMap<String, PyFileCacheEntry>,
    cached: HashMap<String, PyFileCacheEntry>,
) -> PyFileDiff {
    let rust_current: HashMap<String, FileCacheEntry> =
        current.into_iter().map(|(k, v)| (k, v.into())).collect();
    let rust_cached: HashMap<String, FileCacheEntry> =
        cached.into_iter().map(|(k, v)| (k, v.into())).collect();

    DiscoveryEngine::diff_file_hashes(&rust_current, &rust_cached).into()
}

/// Returns a sorted, deterministic flat listing of all files in the project root.
///
/// Respects .gitignore and standard ignore filters. The returned string
/// is newline-joined and suitable for passing directly to an LLM as a
/// file listing for architectural analysis.
///
/// Args:
///     root: Absolute path to the project root.
///
/// Returns:
///     A tuple of (file_listing_string, file_count).
///
/// Example:
///     >>> listing, count = lorekeeper.list_project_files("/path/to/project")
///     >>> print(f"{count} files\n{listing}")
#[pyfunction]
#[pyo3(signature = (root))]
fn list_project_files(root: &str) -> (String, usize) {
    DiscoveryEngine::build_directory_tree(Path::new(root))
}

/// Gathers and skeletonizes file contents for a list of paths.
///
/// Skeletonization runs in parallel. Files that cannot be read are collected
/// into failed rather than raising — the caller decides how to handle them.
/// Unsupported file types are passed through as-is.
///
/// Args:
///     root: Absolute path to the project root.
///     files: List of relative path strings to gather.
///
/// Returns:
///     A PyGatherResult with:
///       - context: assembled prompt-ready string for the LLM
///       - processed: paths successfully read and skeletonized
///       - failed: list of (path, reason) for files that could not be read
///
/// Example:
///     >>> result = lorekeeper.gather_context("/path/to/project", ["src/lib.rs", "src/main.rs"])
///     >>> for path, reason in result.failed:
///     ...     print(f"Warning: {path}: {reason}")
///     >>> llm_input = result.context
#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_context(root: &str, files: Vec<String>) -> PyGatherResult {
    DiscoveryEngine::gather_context(Path::new(root), &files).into()
}

// ── Module ────────────────────────────────────────────────────────────────────

/// Lorekeeper — core parsing and discovery engine for evolving codebases.
///
/// No AI dependencies — bring your own LLM client and prompts.
///
/// Skeletonizer:
///     skeletonize(path, content) -> PySkeleton
///
/// Discovery:
///     compute_file_hashes(root, cached) -> (project_hash, file_hashes)
///     diff_file_hashes(current, cached) -> PyFileDiff
///     list_project_files(root) -> (file_listing_string, file_count)
///     gather_context(root, files) -> PyGatherResult
///
/// Quick start:
///     >>> import lorekeeper, json
///     >>>
///     >>> # Skeletonize a file
///     >>> skeleton = lorekeeper.skeletonize("lib.rs", open("lib.rs").read())
///     >>> print(skeleton.to_prompt_string())
///     >>>
///     >>> # Hash a project for change detection
///     >>> project_hash, hashes = lorekeeper.compute_file_hashes("/my/project", {})
#[pymodule]
fn lorekeeper(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Skeletonizer types
    m.add_class::<PyItemKind>()?;
    m.add_class::<PySkeletonItem>()?;
    m.add_class::<PySkeleton>()?;

    // Discovery types
    m.add_class::<PyFileCacheEntry>()?;
    m.add_class::<PyFileDiff>()?;
    m.add_class::<PyGatherResult>()?;

    // Skeletonizer functions
    m.add_function(wrap_pyfunction!(skeletonize, m)?)?;
    m.add_function(wrap_pyfunction!(skeletonize_files, m)?)?;

    // Discovery functions
    m.add_function(wrap_pyfunction!(compute_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(diff_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(list_project_files, m)?)?;
    m.add_function(wrap_pyfunction!(gather_context, m)?)?;

    Ok(())
}
