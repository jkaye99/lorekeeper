use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use lorekeeper_core::{
    ComponentInfo, DependencyGraph, DiscoveryEngine, FileCacheEntry, FileDependencies, FileDiff,
    GatherResult, ImportKind, ItemKind, RawImport, Skeleton, SkeletonItem, SkeletonStatus,
    skeletonize as core_skeletonize,
};

// ── PyItemKind ────────────────────────────────────────────────────────────────

/// The kind of top-level construct a SkeletonItem represents.
#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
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

// ── PySkeletonStatus ──────────────────────────────────────────────────────────

/// The outcome of skeletonizing a source file.
#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PySkeletonStatus {
    Unsupported,
    ParseFailed,
    NoItems,
    Skeletonized,
}

impl From<SkeletonStatus> for PySkeletonStatus {
    fn from(status: SkeletonStatus) -> Self {
        match status {
            SkeletonStatus::Unsupported => PySkeletonStatus::Unsupported,
            SkeletonStatus::ParseFailed => PySkeletonStatus::ParseFailed,
            SkeletonStatus::NoItems => PySkeletonStatus::NoItems,
            SkeletonStatus::Skeletonized => PySkeletonStatus::Skeletonized,
        }
    }
}

impl PySkeletonStatus {
    fn as_str(&self) -> &'static str {
        match self {
            PySkeletonStatus::Unsupported => "Unsupported",
            PySkeletonStatus::ParseFailed => "ParseFailed",
            PySkeletonStatus::NoItems => "NoItems",
            PySkeletonStatus::Skeletonized => "Skeletonized",
        }
    }
}

#[pymethods]
impl PySkeletonStatus {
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
///     decorators: Python decorators attached to this item, if any.
///                 Empty for Rust items and undecorated Python items.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PySkeletonItem {
    pub name: String,
    pub signature: String,
    pub kind: PyItemKind,
    pub range: (usize, usize),
    pub methods: Vec<String>,
    pub decorators: Vec<String>,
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
            decorators: item.decorators,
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
///     status: Rich skeletonization outcome.
///     is_skeletonized: Backward-compatible boolean indicating whether the
///                      file produced structural items.
#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PySkeleton {
    pub path: String,
    pub items: Vec<PySkeletonItem>,
    pub status: PySkeletonStatus,
    pub is_skeletonized: bool,
    prompt_string: String,
    compact_string: String,
}

#[pymethods]
impl PySkeleton {
    fn to_prompt_string(&self) -> &str {
        &self.prompt_string
    }

    fn to_compact_string(&self) -> &str {
        &self.compact_string
    }

    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let dict = pyo3::types::PyDict::new(py);
        dict.set_item("path", &self.path)?;
        dict.set_item("status", self.status.as_str())?;
        dict.set_item("is_skeletonized", self.is_skeletonized)?;

        let items_list = pyo3::types::PyList::empty(py);
        for item in &self.items {
            let item_dict = pyo3::types::PyDict::new(py);
            item_dict.set_item("name", &item.name)?;
            item_dict.set_item("signature", &item.signature)?;
            item_dict.set_item("kind", item.kind.as_str())?;
            item_dict.set_item("range", vec![item.range.0, item.range.1])?;
            item_dict.set_item("methods", &item.methods)?;
            item_dict.set_item("decorators", &item.decorators)?;
            items_list.append(item_dict)?;
        }

        dict.set_item("items", items_list)?;
        Ok(dict.into_any().unbind())
    }

    fn __repr__(&self) -> String {
        format!(
            "PySkeleton(path='{}', items={}, status='{}', skeletonized={})",
            self.path,
            self.items.len(),
            self.status.as_str(),
            self.is_skeletonized,
        )
    }

    fn __len__(&self) -> usize {
        self.items.len()
    }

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
        let prompt_string = skeleton.to_prompt_string();
        let compact_string = skeleton.to_compact_string();
        let is_skeletonized = skeleton.is_skeletonized();
        let status = skeleton.status.into();
        let path = skeleton.path.clone();
        let items = skeleton
            .items
            .into_iter()
            .map(PySkeletonItem::from)
            .collect();
        Self {
            path,
            items,
            status,
            is_skeletonized,
            prompt_string,
            compact_string,
        }
    }
}

// ── PyFileCacheEntry ──────────────────────────────────────────────────────────

/// Per-file cache state used for incremental hashing.
#[pyclass(module = "lorekeeper", get_all, from_py_object)]
#[derive(Clone, Debug)]
pub struct PyFileCacheEntry {
    pub hash: String,
    pub mtime: u64,
}

#[pymethods]
impl PyFileCacheEntry {
    #[new]
    fn from_fields(hash: String, mtime: u64) -> Self {
        Self { hash, mtime }
    }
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

#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyImportKind {
    Use,
    Import,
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

#[pyclass(module = "lorekeeper", frozen, skip_from_py_object)]
pub struct PyDependencyGraph {
    inner: DependencyGraph,
}

#[pymethods]
impl PyDependencyGraph {
    fn in_degree(&self, file: &str) -> usize {
        self.inner.in_degree(file)
    }

    fn out_degree(&self, file: &str) -> usize {
        self.inner.out_degree(file)
    }

    fn most_imported(&self, top_n: usize) -> Vec<(String, usize)> {
        self.inner.most_imported(top_n)
    }

    fn dependencies_of(&self, file: &str) -> Vec<String> {
        self.inner.dependencies_of(file).to_vec()
    }

    fn dependents_of(&self, file: &str) -> Vec<String> {
        self.inner.dependents_of(file)
    }

    fn leaf_files(&self) -> Vec<String> {
        self.inner.leaf_files()
    }

    fn isolated_files(&self) -> Vec<String> {
        self.inner.isolated_files()
    }

    fn ranked_components(&self, top_n: usize) -> Vec<PyComponentInfo> {
        self.inner
            .ranked_components(top_n)
            .into_iter()
            .map(PyComponentInfo::from)
            .collect()
    }

    fn file_dependencies(&self, file: &str) -> Option<PyFileDependencies> {
        let norm = file.trim_start_matches("./");
        self.inner
            .details
            .get(norm)
            .cloned()
            .map(PyFileDependencies::from)
    }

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

#[pyfunction]
#[pyo3(signature = (path, content))]
fn skeletonize(path: &str, content: &str) -> PyResult<PySkeleton> {
    core_skeletonize(Path::new(path), content)
        .map(PySkeleton::from)
        .map_err(|e| PyValueError::new_err(format!("Failed to skeletonize: {}", e)))
}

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
                        status: PySkeletonStatus::ParseFailed,
                        is_skeletonized: false,
                        prompt_string: String::new(),
                        compact_string: String::new(),
                    })
            })
            .collect()
    })
}

// ── DiscoveryEngine functions ─────────────────────────────────────────────────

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

#[pyfunction]
#[pyo3(signature = (root))]
fn list_project_files(root: &str) -> (String, usize) {
    DiscoveryEngine::build_directory_tree(Path::new(root))
}

#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_context(root: &str, files: Vec<String>) -> PyGatherResult {
    DiscoveryEngine::gather_context(Path::new(root), &files).into()
}

#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_compact_context(root: &str, files: Vec<String>) -> PyGatherResult {
    DiscoveryEngine::gather_compact_context(Path::new(root), &files).into()
}

// ── Dependency graph function ─────────────────────────────────────────────────

#[pyfunction]
#[pyo3(signature = (root, files))]
fn build_dependency_graph(root: &str, files: Vec<String>) -> PyDependencyGraph {
    PyDependencyGraph {
        inner: DependencyGraph::build(Path::new(root), &files),
    }
}

// ── Module ────────────────────────────────────────────────────────────────────

#[pymodule]
fn lorekeeper(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyItemKind>()?;
    m.add_class::<PySkeletonStatus>()?;
    m.add_class::<PySkeletonItem>()?;
    m.add_class::<PySkeleton>()?;

    m.add_class::<PyFileCacheEntry>()?;
    m.add_class::<PyFileDiff>()?;
    m.add_class::<PyGatherResult>()?;

    m.add_class::<PyImportKind>()?;
    m.add_class::<PyRawImport>()?;
    m.add_class::<PyFileDependencies>()?;
    m.add_class::<PyComponentInfo>()?;
    m.add_class::<PyDependencyGraph>()?;

    m.add_function(wrap_pyfunction!(skeletonize, m)?)?;
    m.add_function(wrap_pyfunction!(skeletonize_files, m)?)?;

    m.add_function(wrap_pyfunction!(compute_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(diff_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(list_project_files, m)?)?;
    m.add_function(wrap_pyfunction!(gather_context, m)?)?;
    m.add_function(wrap_pyfunction!(gather_compact_context, m)?)?;

    m.add_function(wrap_pyfunction!(build_dependency_graph, m)?)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyDict, PyList};

    fn with_python<F>(f: F)
    where
        F: for<'py> FnOnce(Python<'py>),
    {
        match Python::try_attach(f) {
            Some(()) => {}
            None => eprintln!("skipping PyO3 test: Python interpreter not available"),
        }
    }

    #[test]
    fn py_skeleton_item_exposes_python_decorators() {
        let src = r#"
@login_required
@cached(ttl=60)
def endpoint():
    pass
"#;

        let skel = skeletonize("api.py", src).unwrap();

        assert!(skel.is_skeletonized);
        assert_eq!(skel.status, PySkeletonStatus::Skeletonized);
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert_eq!(item.name, "endpoint");
        assert_eq!(
            item.decorators,
            vec!["@login_required".to_string(), "@cached(ttl=60)".to_string()]
        );
        assert!(!item.signature.contains("@"));
    }

    #[test]
    fn py_skeleton_item_exposes_empty_decorators_for_rust_items() {
        let src = r#"
struct Config;

impl Config {
    fn run(&self) {}
}
"#;

        let skel = skeletonize("config.rs", src).unwrap();

        assert!(skel.is_skeletonized);
        assert_eq!(skel.status, PySkeletonStatus::Skeletonized);
        assert_eq!(skel.items.len(), 2);

        for item in &skel.items {
            assert!(item.decorators.is_empty());
        }
    }

    #[test]
    fn py_skeleton_to_dict_includes_decorators_key() {
        with_python(|py| {
            let src = r#"
@retry(times=3)
def run():
    pass
"#;

            let skel = skeletonize("service.py", src).unwrap();
            let dict_obj = skel.to_dict(py).unwrap();
            let dict = dict_obj.bind(py).cast::<PyDict>().unwrap();

            let items_any = dict.get_item("items").unwrap().unwrap();
            let items = items_any.cast::<PyList>().unwrap();

            assert_eq!(items.len(), 1);

            let first_any = items.get_item(0).unwrap();
            let first = first_any.cast::<PyDict>().unwrap();

            let decorators_any = first.get_item("decorators").unwrap().unwrap();
            let decorators = decorators_any.cast::<PyList>().unwrap();

            assert_eq!(decorators.len(), 1);
            assert_eq!(
                decorators.get_item(0).unwrap().extract::<String>().unwrap(),
                "@retry(times=3)"
            );
        });
    }

    #[test]
    fn py_skeleton_to_dict_includes_empty_decorators_for_undecorated_items() {
        with_python(|py| {
            let src = r#"
def helper():
    pass
"#;

            let skel = skeletonize("helper.py", src).unwrap();
            let dict_obj = skel.to_dict(py).unwrap();
            let dict = dict_obj.bind(py).cast::<PyDict>().unwrap();

            let items_any = dict.get_item("items").unwrap().unwrap();
            let items = items_any.cast::<PyList>().unwrap();

            assert_eq!(items.len(), 1);

            let first_any = items.get_item(0).unwrap();
            let first = first_any.cast::<PyDict>().unwrap();

            let decorators_any = first.get_item("decorators").unwrap().unwrap();
            let decorators = decorators_any.cast::<PyList>().unwrap();

            assert_eq!(decorators.len(), 0);
        });
    }

    #[test]
    fn py_skeleton_indexing_preserves_decorators() {
        with_python(|py| {
            let src = r#"
@trace
def first():
    pass

def second():
    pass
"#;

            let skel = skeletonize("mod.py", src).unwrap();

            let first = skel.__getitem__(0, py).unwrap();
            let first_ref = first.bind(py).borrow();

            assert_eq!(first_ref.name, "first");
            assert_eq!(first_ref.decorators, vec!["@trace".to_string()]);

            let second = skel.__getitem__(1, py).unwrap();
            let second_ref = second.bind(py).borrow();

            assert_eq!(second_ref.name, "second");
            assert!(second_ref.decorators.is_empty());
        });
    }

    #[test]
    fn py_skeleton_item_extract_still_returns_original_source() {
        let src = r#"
@cached(ttl=30)
def compute():
    return 42
"#;

        let skel = skeletonize("compute.py", src).unwrap();
        let item = &skel.items[0];

        let extracted = item.extract(src).unwrap();

        assert!(extracted.contains("def compute():"));
        assert!(extracted.contains("return 42"));
        assert!(!extracted.contains("@cached"));
    }

    #[test]
    fn unsupported_file_returns_unsupported_status() {
        let skel = skeletonize("notes.txt", "hello world").unwrap();

        assert_eq!(skel.status, PySkeletonStatus::Unsupported);
        assert!(!skel.is_skeletonized);
        assert!(skel.items.is_empty());
        assert!(skel.to_compact_string().contains("[UNSUPPORTED]"));
    }

    #[test]
    fn supported_empty_file_returns_no_items_status() {
        let skel = skeletonize("empty.py", "").unwrap();

        assert_eq!(skel.status, PySkeletonStatus::NoItems);
        assert!(!skel.is_skeletonized);
        assert!(skel.items.is_empty());
    }

    #[test]
    fn skeletonize_files_preserves_decorators_for_python_items() {
        with_python(|py| {
            let files = vec![
                (
                    "api.py".to_string(),
                    "@login_required\ndef endpoint():\n    pass\n".to_string(),
                ),
                ("config.rs".to_string(), "struct Config;\n".to_string()),
            ];

            let out = skeletonize_files(py, files);

            assert_eq!(out.len(), 2);

            let py_file = out.iter().find(|s| s.path == "api.py").unwrap();
            assert_eq!(py_file.status, PySkeletonStatus::Skeletonized);
            assert_eq!(py_file.items.len(), 1);
            assert_eq!(
                py_file.items[0].decorators,
                vec!["@login_required".to_string()]
            );

            let rust_file = out.iter().find(|s| s.path == "config.rs").unwrap();
            assert_eq!(rust_file.status, PySkeletonStatus::Skeletonized);
            assert_eq!(rust_file.items.len(), 1);
            assert!(rust_file.items[0].decorators.is_empty());
        });
    }

    #[test]
    fn py_skeleton_to_dict_includes_status() {
        with_python(|py| {
            let skel = skeletonize("empty.py", "").unwrap();
            let dict_obj = skel.to_dict(py).unwrap();
            let dict = dict_obj.bind(py).cast::<PyDict>().unwrap();

            let status = dict
                .get_item("status")
                .unwrap()
                .unwrap()
                .extract::<String>()
                .unwrap();

            let is_skeletonized = dict
                .get_item("is_skeletonized")
                .unwrap()
                .unwrap()
                .extract::<bool>()
                .unwrap();

            assert_eq!(status, "NoItems");
            assert!(!is_skeletonized);
        });
    }

    #[test]
    fn py_skeleton_repr_includes_status() {
        let skel = skeletonize("notes.txt", "hello").unwrap();
        let repr = skel.__repr__();

        assert!(repr.contains("status='Unsupported'"));
        assert!(repr.contains("skeletonized=false"));
    }
}
