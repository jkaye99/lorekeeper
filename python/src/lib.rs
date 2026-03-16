use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use lorekeeper_core::{
    ComponentInfo, DependencyGraph, DiscoveryEngine, FileCacheEntry, FileDependencies, FileDiff,
    GatherResult, ImportKind, ItemKind, RawImport, Skeleton, SkeletonItem,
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
///                      with no structural nodes.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PySkeleton {
    pub path: String,
    pub items: Vec<PySkeletonItem>,
    pub is_skeletonized: bool,
    prompt_string: String,
    compact_string: String,
}

#[pymethods]
impl PySkeleton {
    /// Renders the full skeleton as a formatted string suitable for an LLM prompt.
    /// Includes all signatures and docstrings. Use for the scholar and scribe passes.
    fn to_prompt_string(&self) -> &str {
        &self.prompt_string
    }

    /// Renders a compact name-only summary for token-efficient triage.
    ///
    /// Shows only the file path and item names grouped by kind — no signatures,
    /// no bodies. Typically 5–10x smaller than to_prompt_string(). Use for
    /// the scout pass or any situation where token budget is a concern.
    ///
    /// Example output:
    ///     // [COMPACT] core/src/discovery.rs
    ///     //   struct:  FileCacheEntry, CacheEntry, FileDiff, GatherResult
    ///     //   impl:    DiscoveryEngine
    fn to_compact_string(&self) -> &str {
        &self.compact_string
    }

    /// Returns the skeleton as a nested Python dict suitable for serialization
    /// or passing to an LLM as structured JSON.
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

    fn __len__(&self) -> usize {
        self.items.len()
    }

    /// Supports index access and makes PySkeleton iterable via Python's
    /// sequence protocol.
    ///
    /// Example:
    ///     >>> skeleton[0]           # index access
    ///     >>> for item in skeleton: # automatic iteration via sequence protocol
    ///     ...     print(item.name)
    ///     >>> # Prefer skeleton.items for list comprehensions — it's more explicit:
    ///     >>> fns = [i for i in skeleton.items if i.kind == lorekeeper.PyItemKind.Function]
    fn __getitem__(&self, idx: isize, py: Python<'_>) -> PyResult<Py<PySkeletonItem>> {
        let len = self.items.len() as isize;
        let actual = if idx < 0 { len + idx } else { idx };
        if actual < 0 || actual >= len {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "index {} out of range for skeleton with {} items",
                idx,
                self.items.len()
            )));
        }
        Py::new(py, self.items[actual as usize].clone())
    }
}

impl From<Skeleton> for PySkeleton {
    fn from(skeleton: Skeleton) -> Self {
        // Render both string forms eagerly so the language context stays in
        // Rust and is not re-derived in the bindings.
        let prompt_string = skeleton.to_prompt_string();
        let compact_string = skeleton.to_compact_string();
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
            compact_string,
        }
    }
}

// ── PyFileCacheEntry ──────────────────────────────────────────────────────────

/// Per-file cache state used for incremental hashing.
///
/// Attributes:
///     hash: The blake3 hex digest of the file contents.
///     mtime: Unix timestamp in seconds of the file's last modification.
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

// ── PyImportKind ──────────────────────────────────────────────────────────────

/// The kind of import statement a RawImport represents.
#[pyclass(module = "lorekeeper", eq, frozen, from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyImportKind {
    /// Rust `use` or `mod` declaration.
    Use,
    /// Python `import foo` statement.
    Import,
    /// Python `from foo import bar` statement.
    FromImport,
}

impl From<ImportKind> for PyImportKind {
    fn from(k: ImportKind) -> Self {
        match k {
            ImportKind::Use => PyImportKind::Use,
            ImportKind::Import => PyImportKind::Import,
            ImportKind::FromImport => PyImportKind::FromImport,
        }
    }
}

#[pymethods]
impl PyImportKind {
    fn __str__(&self) -> &'static str {
        match self {
            PyImportKind::Use => "Use",
            PyImportKind::Import => "Import",
            PyImportKind::FromImport => "FromImport",
        }
    }
}

// ── PyRawImport ───────────────────────────────────────────────────────────────

/// A raw import statement extracted from a source file before path resolution.
///
/// Attributes:
///     path: The import path as written in source — e.g. `crate::discovery`,
///           `pathlib`, or `.models`.
///     kind: The PyImportKind of this import.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyRawImport {
    pub path: String,
    pub kind: PyImportKind,
}

impl From<RawImport> for PyRawImport {
    fn from(r: RawImport) -> Self {
        Self {
            path: r.path,
            kind: r.kind.into(),
        }
    }
}

// ── PyFileDependencies ────────────────────────────────────────────────────────

/// All dependency information extracted from a single file.
///
/// Attributes:
///     file: Relative path of this file within the project.
///     raw_imports: Import statements as they appear in the source.
///     resolved: Project-local files this file depends on after resolution.
///               External packages that cannot be resolved are omitted.
#[pyclass(module = "lorekeeper", frozen, skip_from_py_object)]
pub struct PyFileDependencies {
    pub file: String,
    pub raw_imports: Vec<PyRawImport>,
    pub resolved: Vec<String>,
}

#[pymethods]
impl PyFileDependencies {
    #[getter]
    fn file(&self) -> &str {
        &self.file
    }

    #[getter]
    fn resolved(&self) -> Vec<String> {
        self.resolved.clone()
    }

    /// Returns the raw import statements as a list of PyRawImport objects.
    #[getter]
    fn raw_imports(&self, py: Python<'_>) -> PyResult<Vec<Py<PyRawImport>>> {
        self.raw_imports
            .iter()
            .map(|r| Py::new(py, r.clone()))
            .collect()
    }
}

impl From<FileDependencies> for PyFileDependencies {
    fn from(d: FileDependencies) -> Self {
        Self {
            file: d.file,
            raw_imports: d.raw_imports.into_iter().map(PyRawImport::from).collect(),
            resolved: d.resolved,
        }
    }
}

// ── PyComponentInfo ───────────────────────────────────────────────────────────

/// A scored architectural component produced by SCC detection.
///
/// Single-file components are the common case in well-structured Rust.
/// Multi-file components are cyclic subsystems — groups of mutually dependent
/// files that together form a single architectural unit.
///
/// Attributes:
///     members: All files that form this component.
///     total_in_degree: Sum of in-degrees across all member files.
///     size: Number of files in the component.
///     score: Composite score (total_in_degree + size) used for ranking.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PyComponentInfo {
    pub members: Vec<String>,
    pub total_in_degree: usize,
    pub size: usize,
    pub score: usize,
}

impl From<ComponentInfo> for PyComponentInfo {
    fn from(c: ComponentInfo) -> Self {
        Self {
            members: c.members,
            total_in_degree: c.total_in_degree,
            size: c.size,
            score: c.score,
        }
    }
}

#[pymethods]
impl PyComponentInfo {
    fn __repr__(&self) -> String {
        if self.size == 1 {
            format!("Component('{}', score={})", self.members[0], self.score)
        } else {
            format!(
                "Component([{}], score={})",
                self.members.join(", "),
                self.score
            )
        }
    }
}

// ── PyDependencyGraph ─────────────────────────────────────────────────────────

/// A directed graph of intra-project file dependencies.
///
/// Built from import statements across all project files. Only intra-project
/// dependencies are included — external packages are dropped during resolution.
///
/// Example:
///     >>> graph = lorekeeper.build_dependency_graph("/path/to/project", files)
///     >>> print(graph.in_degree("core/src/discovery.rs"))
///     >>> for dep in graph.dependencies_of("cli/src/main.rs"):
///     ...     print(dep)
///     >>> components = graph.ranked_components(20)
///     >>> for c in components:
///     ...     print(c)
#[pyclass(module = "lorekeeper", frozen, skip_from_py_object)]
pub struct PyDependencyGraph {
    inner: DependencyGraph,
}

#[pymethods]
impl PyDependencyGraph {
    /// Returns the number of project files that import this file.
    /// High in-degree indicates an architecturally central file.
    fn in_degree(&self, file: &str) -> usize {
        self.inner.in_degree(file)
    }

    /// Returns the number of project files this file imports.
    /// High out-degree indicates an orchestrator or entry point.
    fn out_degree(&self, file: &str) -> usize {
        self.inner.out_degree(file)
    }

    /// Returns the top n files sorted by in-degree descending.
    fn most_imported(&self, top_n: usize) -> Vec<(String, usize)> {
        self.inner.most_imported(top_n)
    }

    /// Returns the project files that this file directly depends on.
    fn dependencies_of(&self, file: &str) -> Vec<String> {
        self.inner.dependencies_of(file).to_vec()
    }

    /// Returns all project files that directly depend on this file.
    fn dependents_of(&self, file: &str) -> Vec<String> {
        self.inner.dependents_of(file)
    }

    /// Returns files that are imported by others but import nothing themselves.
    fn leaf_files(&self) -> Vec<String> {
        self.inner.leaf_files()
    }

    /// Returns files that neither import nor are imported by any other file.
    fn isolated_files(&self) -> Vec<String> {
        self.inner.isolated_files()
    }

    /// Returns architectural components ranked by score descending.
    ///
    /// Each component is a Strongly Connected Component from the dependency
    /// graph. Multi-file components are cyclic subsystems. Score combines
    /// total_in_degree and component size so cyclic subsystems surface
    /// alongside individually well-imported files.
    ///
    /// Args:
    ///     top_n: Maximum number of components to return.
    fn ranked_components(&self, top_n: usize) -> Vec<PyComponentInfo> {
        self.inner
            .ranked_components(top_n)
            .into_iter()
            .map(PyComponentInfo::from)
            .collect()
    }

    /// Returns the full dependency details for a single file including
    /// raw import statements before resolution.
    fn file_dependencies(&self, file: &str) -> Option<PyFileDependencies> {
        let norm = file.trim_start_matches("./");
        self.inner
            .details
            .get(norm)
            .cloned()
            .map(PyFileDependencies::from)
    }

    /// Returns all files tracked in the graph.
    fn all_files(&self) -> Vec<String> {
        let mut files: Vec<String> = self.inner.edges.keys().cloned().collect();
        files.sort();
        files
    }

    fn __repr__(&self) -> String {
        format!(
            "DependencyGraph(files={}, edges={})",
            self.inner.edges.len(),
            self.inner.edges.values().map(|v| v.len()).sum::<usize>()
        )
    }
}

// ── Skeletonizer functions ────────────────────────────────────────────────────

/// Produces a structured skeleton of a source file.
///
/// Supported languages: Rust (.rs), Python (.py).
/// All other file types return a Skeleton with is_skeletonized=False.
#[pyfunction]
#[pyo3(signature = (path, content))]
fn skeletonize(path: &str, content: &str) -> PyResult<PySkeleton> {
    core_skeletonize(Path::new(path), content)
        .map(PySkeleton::from)
        .map_err(|e| PyValueError::new_err(format!("Failed to skeletonize: {}", e)))
}

/// Skeletonizes a batch of files in parallel across all CPU cores.
///
/// Releases the GIL for the duration of the batch so rayon can use all
/// cores without blocking other Python threads.
///
/// Files that fail to parse return a PySkeleton with is_skeletonized=False
/// rather than raising. Use skeletonize() in a loop for per-file errors.
#[pyfunction]
#[pyo3(signature = (files))]
fn skeletonize_files(py: Python<'_>, files: Vec<(String, String)>) -> Vec<PySkeleton> {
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
                        compact_string: String::new(),
                    })
            })
            .collect()
    })
}

// ── DiscoveryEngine functions ─────────────────────────────────────────────────

/// Builds a complete per-file hash map for the current project state.
///
/// Hashing runs in parallel. Uses mtime gating — if a file's mtime matches
/// the cached entry the cached hash is reused without reading the file.
///
/// Pass an empty dict for a cold start.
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

/// Diffs current file hashes against a cached state.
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

/// Returns a sorted flat listing of all files in the project root.
/// Respects .gitignore and standard ignore filters.
#[pyfunction]
#[pyo3(signature = (root))]
fn list_project_files(root: &str) -> (String, usize) {
    DiscoveryEngine::build_directory_tree(Path::new(root))
}

/// Gathers and skeletonizes file contents for a list of paths.
///
/// Returns full skeletons including signatures. Use for the scholar and
/// scribe passes where signature detail matters.
#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_context(root: &str, files: Vec<String>) -> PyGatherResult {
    DiscoveryEngine::gather_context(Path::new(root), &files).into()
}

/// Gathers compact name-only summaries for a list of paths.
///
/// Returns item names grouped by kind, without signatures or bodies.
/// Typically 5-10x smaller than gather_context. Use for the scout pass
/// or any situation where token budget is a concern.
///
/// Unsupported file types are omitted entirely rather than passed through
/// as raw content — this preserves the token savings.
#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_compact_context(root: &str, files: Vec<String>) -> PyGatherResult {
    DiscoveryEngine::gather_compact_context(Path::new(root), &files).into()
}

// ── Dependency graph function ─────────────────────────────────────────────────

/// Builds a directed dependency graph from import statements across all files.
///
/// Parsing runs in parallel across all CPU cores. Only intra-project
/// dependencies are included — external packages are silently dropped.
///
/// Args:
///     root: Absolute path to the project root.
///     files: List of relative path strings to analyse. Typically the output
///            of list_project_files split by newline.
///
/// Returns:
///     A PyDependencyGraph with in_degree, out_degree, dependencies_of,
///     dependents_of, ranked_components, and more.
///
/// Example:
///     >>> listing, _ = lorekeeper.list_project_files("/my/project")
///     >>> files = listing.splitlines()
///     >>> graph = lorekeeper.build_dependency_graph("/my/project", files)
///     >>> for component in graph.ranked_components(10):
///     ...     print(component)
#[pyfunction]
#[pyo3(signature = (root, files))]
fn build_dependency_graph(root: &str, files: Vec<String>) -> PyDependencyGraph {
    PyDependencyGraph {
        inner: DependencyGraph::build(Path::new(root), &files),
    }
}

// ── Module ────────────────────────────────────────────────────────────────────

/// Lorekeeper — core parsing and discovery engine for codebases.
///
/// No AI dependencies — bring your own LLM client and prompts.
///
/// Skeletonizer:
///     skeletonize(path, content) -> PySkeleton
///     skeletonize_files(files) -> list[PySkeleton]
///
/// Discovery:
///     compute_file_hashes(root, cached) -> (project_hash, file_hashes)
///     diff_file_hashes(current, cached) -> PyFileDiff
///     list_project_files(root) -> (file_listing_string, file_count)
///     gather_context(root, files) -> PyGatherResult        # full skeletons
///     gather_compact_context(root, files) -> PyGatherResult # name-only, 5-10x smaller
///
/// Dependency graph:
///     build_dependency_graph(root, files) -> PyDependencyGraph
///
/// Quick start:
///     >>> import lorekeeper
///     >>>
///     >>> # Skeletonize a single file
///     >>> skeleton = lorekeeper.skeletonize("lib.rs", open("lib.rs").read())
///     >>> print(skeleton.to_prompt_string())   # full signatures
///     >>> print(skeleton.to_compact_string())  # names only
///     >>>
///     >>> # Build a dependency graph
///     >>> listing, _ = lorekeeper.list_project_files("/my/project")
///     >>> files = listing.splitlines()
///     >>> graph = lorekeeper.build_dependency_graph("/my/project", files)
///     >>> for component in graph.ranked_components(10):
///     ...     print(component.members, component.score)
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

    // Dependency types
    m.add_class::<PyImportKind>()?;
    m.add_class::<PyRawImport>()?;
    m.add_class::<PyFileDependencies>()?;
    m.add_class::<PyComponentInfo>()?;
    m.add_class::<PyDependencyGraph>()?;

    // Skeletonizer functions
    m.add_function(wrap_pyfunction!(skeletonize, m)?)?;
    m.add_function(wrap_pyfunction!(skeletonize_files, m)?)?;

    // Discovery functions
    m.add_function(wrap_pyfunction!(compute_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(diff_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(list_project_files, m)?)?;
    m.add_function(wrap_pyfunction!(gather_context, m)?)?;
    m.add_function(wrap_pyfunction!(gather_compact_context, m)?)?;

    // Dependency graph
    m.add_function(wrap_pyfunction!(build_dependency_graph, m)?)?;

    Ok(())
}
