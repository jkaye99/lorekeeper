use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use lorekeeper_core::{
    AnalysisConfig, AnalysisPathKind, ComponentInfo, DependencyGraph, Diagnostic, DiagnosticCode,
    DiagnosticSeverity, DiscoveryEngine, FileCacheEntry, FileDependencies, FileDiff, FileFailure,
    GatheredFile, ImportKind, ImportResolutionStatus, ItemKind, ParameterInfo, RawImport,
    ResolvedImport, Skeleton, SkeletonItem, SkeletonStatus, StructuredGatherResult,
    skeletonize as core_skeletonize,
};

// ── Analysis config types ─────────────────────────────────────────────────────

#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyAnalysisPathKind {
    Source,
    Test,
    Generated,
    Vendor,
    Other,
}

impl From<AnalysisPathKind> for PyAnalysisPathKind {
    fn from(kind: AnalysisPathKind) -> Self {
        match kind {
            AnalysisPathKind::Source => PyAnalysisPathKind::Source,
            AnalysisPathKind::Test => PyAnalysisPathKind::Test,
            AnalysisPathKind::Generated => PyAnalysisPathKind::Generated,
            AnalysisPathKind::Vendor => PyAnalysisPathKind::Vendor,
            AnalysisPathKind::Other => PyAnalysisPathKind::Other,
        }
    }
}

impl PyAnalysisPathKind {
    fn as_str(&self) -> &'static str {
        match self {
            PyAnalysisPathKind::Source => "Source",
            PyAnalysisPathKind::Test => "Test",
            PyAnalysisPathKind::Generated => "Generated",
            PyAnalysisPathKind::Vendor => "Vendor",
            PyAnalysisPathKind::Other => "Other",
        }
    }
}

#[pymethods]
impl PyAnalysisPathKind {
    fn __str__(&self) -> &'static str {
        self.as_str()
    }
}

#[pyclass(module = "lorekeeper", get_all, set_all, skip_from_py_object)]
#[derive(Debug, Clone, Default)]
pub struct PyAnalysisConfig {
    pub include_roots: Vec<String>,
    pub exclude_roots: Vec<String>,
    pub source_roots: Vec<String>,
    pub test_roots: Vec<String>,
    pub generated_roots: Vec<String>,
    pub vendor_roots: Vec<String>,
    pub max_file_size_bytes: Option<u64>,
}

impl PyAnalysisConfig {
    fn to_core(&self) -> AnalysisConfig {
        AnalysisConfig {
            include_roots: self.include_roots.clone(),
            exclude_roots: self.exclude_roots.clone(),
            source_roots: self.source_roots.clone(),
            test_roots: self.test_roots.clone(),
            generated_roots: self.generated_roots.clone(),
            vendor_roots: self.vendor_roots.clone(),
            max_file_size_bytes: self.max_file_size_bytes,
        }
    }
}

impl From<AnalysisConfig> for PyAnalysisConfig {
    fn from(config: AnalysisConfig) -> Self {
        Self {
            include_roots: config.include_roots,
            exclude_roots: config.exclude_roots,
            source_roots: config.source_roots,
            test_roots: config.test_roots,
            generated_roots: config.generated_roots,
            vendor_roots: config.vendor_roots,
            max_file_size_bytes: config.max_file_size_bytes,
        }
    }
}

#[pymethods]
impl PyAnalysisConfig {
    #[new]
    #[pyo3(signature = (
        include_roots=None,
        exclude_roots=None,
        source_roots=None,
        test_roots=None,
        generated_roots=None,
        vendor_roots=None,
        max_file_size_bytes=None
    ))]
    fn new(
        include_roots: Option<Vec<String>>,
        exclude_roots: Option<Vec<String>>,
        source_roots: Option<Vec<String>>,
        test_roots: Option<Vec<String>>,
        generated_roots: Option<Vec<String>>,
        vendor_roots: Option<Vec<String>>,
        max_file_size_bytes: Option<u64>,
    ) -> Self {
        Self {
            include_roots: include_roots.unwrap_or_default(),
            exclude_roots: exclude_roots.unwrap_or_default(),
            source_roots: source_roots.unwrap_or_default(),
            test_roots: test_roots.unwrap_or_default(),
            generated_roots: generated_roots.unwrap_or_default(),
            vendor_roots: vendor_roots.unwrap_or_default(),
            max_file_size_bytes,
        }
    }

    fn includes_path(&self, path: &str) -> bool {
        self.to_core().includes_path(path)
    }

    fn allows_file_size(&self, size_bytes: u64) -> bool {
        self.to_core().allows_file_size(size_bytes)
    }

    fn classify_path(&self, path: &str) -> PyAnalysisPathKind {
        self.to_core().classify_path(path).into()
    }

    fn is_source_path(&self, path: &str) -> bool {
        self.to_core().is_source_path(path)
    }

    fn is_test_path(&self, path: &str) -> bool {
        self.to_core().is_test_path(path)
    }

    fn is_generated_path(&self, path: &str) -> bool {
        self.to_core().is_generated_path(path)
    }

    fn is_vendor_path(&self, path: &str) -> bool {
        self.to_core().is_vendor_path(path)
    }

    fn has_active_filters(&self) -> bool {
        self.to_core().has_active_filters()
    }

    fn __repr__(&self) -> String {
        format!(
            "PyAnalysisConfig(include_roots={}, exclude_roots={}, source_roots={}, test_roots={}, generated_roots={}, vendor_roots={}, max_file_size_bytes={:?})",
            self.include_roots.len(),
            self.exclude_roots.len(),
            self.source_roots.len(),
            self.test_roots.len(),
            self.generated_roots.len(),
            self.vendor_roots.len(),
            self.max_file_size_bytes
        )
    }
}

// ── PyItemKind ────────────────────────────────────────────────────────────────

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

// ── Diagnostics ───────────────────────────────────────────────────────────────

#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyDiagnosticSeverity {
    Info,
    Warning,
    Error,
}

impl From<DiagnosticSeverity> for PyDiagnosticSeverity {
    fn from(severity: DiagnosticSeverity) -> Self {
        match severity {
            DiagnosticSeverity::Info => PyDiagnosticSeverity::Info,
            DiagnosticSeverity::Warning => PyDiagnosticSeverity::Warning,
            DiagnosticSeverity::Error => PyDiagnosticSeverity::Error,
        }
    }
}

impl PyDiagnosticSeverity {
    fn as_str(&self) -> &'static str {
        match self {
            PyDiagnosticSeverity::Info => "Info",
            PyDiagnosticSeverity::Warning => "Warning",
            PyDiagnosticSeverity::Error => "Error",
        }
    }
}

#[pymethods]
impl PyDiagnosticSeverity {
    fn __str__(&self) -> &'static str {
        self.as_str()
    }
}

#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyDiagnosticCode {
    FileReadFailed,
    PathTraversalBlocked,
    UnsupportedLanguage,
    ParseFailed,
    NoItems,
    SkeletonizationFailed,
}

impl From<DiagnosticCode> for PyDiagnosticCode {
    fn from(code: DiagnosticCode) -> Self {
        match code {
            DiagnosticCode::FileReadFailed => PyDiagnosticCode::FileReadFailed,
            DiagnosticCode::PathTraversalBlocked => PyDiagnosticCode::PathTraversalBlocked,
            DiagnosticCode::UnsupportedLanguage => PyDiagnosticCode::UnsupportedLanguage,
            DiagnosticCode::ParseFailed => PyDiagnosticCode::ParseFailed,
            DiagnosticCode::NoItems => PyDiagnosticCode::NoItems,
            DiagnosticCode::SkeletonizationFailed => PyDiagnosticCode::SkeletonizationFailed,
        }
    }
}

impl PyDiagnosticCode {
    fn as_str(&self) -> &'static str {
        match self {
            PyDiagnosticCode::FileReadFailed => "FileReadFailed",
            PyDiagnosticCode::PathTraversalBlocked => "PathTraversalBlocked",
            PyDiagnosticCode::UnsupportedLanguage => "UnsupportedLanguage",
            PyDiagnosticCode::ParseFailed => "ParseFailed",
            PyDiagnosticCode::NoItems => "NoItems",
            PyDiagnosticCode::SkeletonizationFailed => "SkeletonizationFailed",
        }
    }
}

#[pymethods]
impl PyDiagnosticCode {
    fn __str__(&self) -> &'static str {
        self.as_str()
    }
}

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyDiagnostic {
    pub code: PyDiagnosticCode,
    pub severity: PyDiagnosticSeverity,
    pub message: String,
    pub path: Option<String>,
}

impl From<Diagnostic> for PyDiagnostic {
    fn from(diagnostic: Diagnostic) -> Self {
        Self {
            code: diagnostic.code.into(),
            severity: diagnostic.severity.into(),
            message: diagnostic.message,
            path: diagnostic.path,
        }
    }
}

// ── PyParameterInfo ───────────────────────────────────────────────────────────

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyParameterInfo {
    pub name: String,
    pub annotation: Option<String>,
    pub default_value: Option<String>,
}

impl From<ParameterInfo> for PyParameterInfo {
    fn from(param: ParameterInfo) -> Self {
        Self {
            name: param.name,
            annotation: param.annotation,
            default_value: param.default_value,
        }
    }
}

// ── PySkeletonItem ────────────────────────────────────────────────────────────

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PySkeletonItem {
    pub name: String,
    pub signature: String,
    pub kind: PyItemKind,
    pub range: (usize, usize),
    pub methods: Vec<String>,
    pub decorators: Vec<String>,
    pub qualified_name: Option<String>,
    pub parameters: Vec<PyParameterInfo>,
    pub return_annotation: Option<String>,
    pub bases: Vec<String>,
    pub visibility: Option<String>,
    pub is_async: bool,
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
            qualified_name: item.qualified_name,
            parameters: item
                .parameters
                .into_iter()
                .map(PyParameterInfo::from)
                .collect(),
            return_annotation: item.return_annotation,
            bases: item.bases,
            visibility: item.visibility,
            is_async: item.is_async,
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

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PySkeleton {
    pub path: String,
    pub items: Vec<PySkeletonItem>,
    pub status: PySkeletonStatus,
    pub is_skeletonized: bool,
}

#[pymethods]
impl PySkeleton {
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
            item_dict.set_item("qualified_name", &item.qualified_name)?;
            item_dict.set_item("parameters", {
                let params = pyo3::types::PyList::empty(py);
                for param in &item.parameters {
                    let param_dict = pyo3::types::PyDict::new(py);
                    param_dict.set_item("name", &param.name)?;
                    param_dict.set_item("annotation", &param.annotation)?;
                    param_dict.set_item("default_value", &param.default_value)?;
                    params.append(param_dict)?;
                }
                params
            })?;
            item_dict.set_item("return_annotation", &item.return_annotation)?;
            item_dict.set_item("bases", &item.bases)?;
            item_dict.set_item("visibility", &item.visibility)?;
            item_dict.set_item("is_async", item.is_async)?;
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
        }
    }
}

// ── PyFileCacheEntry ──────────────────────────────────────────────────────────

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

// ── Structured gather types ───────────────────────────────────────────────────

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyGatheredFile {
    pub path: String,
    pub content: String,
    pub skeleton: Option<PySkeleton>,
}

impl From<GatheredFile> for PyGatheredFile {
    fn from(file: GatheredFile) -> Self {
        Self {
            path: file.path,
            content: file.content,
            skeleton: file.skeleton.map(PySkeleton::from),
        }
    }
}

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyFileFailure {
    pub path: String,
    pub reason: String,
    pub diagnostic: PyDiagnostic,
}

impl From<FileFailure> for PyFileFailure {
    fn from(failure: FileFailure) -> Self {
        Self {
            path: failure.path,
            reason: failure.reason,
            diagnostic: failure.diagnostic.into(),
        }
    }
}

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
pub struct PyStructuredGatherResult {
    pub files: Vec<PyGatheredFile>,
    pub failed: Vec<PyFileFailure>,
    pub diagnostics: Vec<PyDiagnostic>,
}

impl From<StructuredGatherResult> for PyStructuredGatherResult {
    fn from(result: StructuredGatherResult) -> Self {
        Self {
            files: result.files.into_iter().map(PyGatheredFile::from).collect(),
            failed: result.failed.into_iter().map(PyFileFailure::from).collect(),
            diagnostics: result
                .diagnostics
                .into_iter()
                .map(PyDiagnostic::from)
                .collect(),
        }
    }
}

#[pymethods]
impl PyStructuredGatherResult {
    fn processed_paths(&self) -> Vec<String> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }

    #[getter]
    fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    #[getter]
    fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }
}

// ── Import and dependency types ───────────────────────────────────────────────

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

#[pyclass(module = "lorekeeper", eq, frozen, skip_from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyImportResolutionStatus {
    Resolved,
    Unresolved,
}

impl From<ImportResolutionStatus> for PyImportResolutionStatus {
    fn from(status: ImportResolutionStatus) -> Self {
        match status {
            ImportResolutionStatus::Resolved => PyImportResolutionStatus::Resolved,
            ImportResolutionStatus::Unresolved => PyImportResolutionStatus::Unresolved,
        }
    }
}

#[pymethods]
impl PyImportResolutionStatus {
    fn __str__(&self) -> &'static str {
        match self {
            PyImportResolutionStatus::Resolved => "Resolved",
            PyImportResolutionStatus::Unresolved => "Unresolved",
        }
    }
}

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

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyResolvedImport {
    pub raw_path: String,
    pub kind: PyImportKind,
    pub resolved_path: Option<String>,
    pub status: PyImportResolutionStatus,
}

impl From<ResolvedImport> for PyResolvedImport {
    fn from(import: ResolvedImport) -> Self {
        Self {
            raw_path: import.raw_path,
            kind: import.kind.into(),
            resolved_path: import.resolved_path,
            status: import.status.into(),
        }
    }
}

#[pyclass(module = "lorekeeper", get_all, frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct PyFileDependencies {
    pub file: String,
    pub raw_imports: Vec<PyRawImport>,
    pub resolved: Vec<String>,
    pub imports: Vec<PyResolvedImport>,
}

impl From<FileDependencies> for PyFileDependencies {
    fn from(d: FileDependencies) -> Self {
        Self {
            file: d.file,
            raw_imports: d.raw_imports.into_iter().map(PyRawImport::from).collect(),
            resolved: d.resolved,
            imports: d.imports.into_iter().map(PyResolvedImport::from).collect(),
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
        self.inner
            .details_of(file)
            .cloned()
            .map(PyFileDependencies::from)
    }

    fn imports_of(&self, file: &str) -> Vec<PyResolvedImport> {
        self.inner
            .imports_of(file)
            .iter()
            .cloned()
            .map(PyResolvedImport::from)
            .collect()
    }

    fn unresolved_imports_of(&self, file: &str) -> Vec<PyResolvedImport> {
        self.inner
            .unresolved_imports_of(file)
            .into_iter()
            .map(PyResolvedImport::from)
            .collect()
    }

    fn resolved_imports_of(&self, file: &str) -> Vec<PyResolvedImport> {
        self.inner
            .resolved_imports_of(file)
            .into_iter()
            .map(PyResolvedImport::from)
            .collect()
    }

    fn has_unresolved_imports(&self, file: &str) -> bool {
        self.inner.has_unresolved_imports(file)
    }

    fn all_files(&self) -> Vec<String> {
        self.inner.all_files()
    }

    fn __repr__(&self) -> String {
        format!(
            "DependencyGraph(files={}, edges={})",
            self.inner.all_files().len(),
            self.inner
                .all_files()
                .iter()
                .map(|f| self.inner.dependencies_of(f).len())
                .sum::<usize>()
        )
    }
}

// ── Internal config-aware helpers ─────────────────────────────────────────────

fn compute_file_hashes_with_config_impl(
    root: &str,
    cached: HashMap<String, PyFileCacheEntry>,
    config: &PyAnalysisConfig,
) -> PyResult<(String, HashMap<String, PyFileCacheEntry>)> {
    let rust_cached: HashMap<String, FileCacheEntry> =
        cached.into_iter().map(|(k, v)| (k, v.into())).collect();

    DiscoveryEngine::compute_file_hashes_with_config(
        Path::new(root),
        &rust_cached,
        &config.to_core(),
    )
    .map(|(project_hash, hashes)| {
        let py_hashes = hashes.into_iter().map(|(k, v)| (k, v.into())).collect();
        (project_hash, py_hashes)
    })
    .map_err(|e| PyRuntimeError::new_err(format!("Failed to compute file hashes: {}", e)))
}

fn list_project_file_paths_with_config_impl(root: &str, config: &PyAnalysisConfig) -> Vec<String> {
    DiscoveryEngine::list_project_file_paths_with_config(Path::new(root), &config.to_core())
}

fn build_dependency_graph_with_config_impl(
    root: &str,
    files: Vec<String>,
    config: &PyAnalysisConfig,
) -> PyDependencyGraph {
    PyDependencyGraph {
        inner: DependencyGraph::build_with_analysis_config(
            Path::new(root),
            &files,
            &config.to_core(),
        ),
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
#[pyo3(signature = (root, cached, config))]
fn compute_file_hashes_with_config(
    root: &str,
    cached: HashMap<String, PyFileCacheEntry>,
    config: PyRef<'_, PyAnalysisConfig>,
) -> PyResult<(String, HashMap<String, PyFileCacheEntry>)> {
    compute_file_hashes_with_config_impl(root, cached, &config)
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
fn list_project_file_paths(root: &str) -> Vec<String> {
    DiscoveryEngine::list_project_file_paths(Path::new(root))
}

#[pyfunction]
#[pyo3(signature = (root, config))]
fn list_project_file_paths_with_config(
    root: &str,
    config: PyRef<'_, PyAnalysisConfig>,
) -> Vec<String> {
    list_project_file_paths_with_config_impl(root, &config)
}

#[pyfunction]
#[pyo3(signature = (root, files))]
fn gather_files(root: &str, files: Vec<String>) -> PyStructuredGatherResult {
    DiscoveryEngine::gather_files(Path::new(root), &files).into()
}

// ── Dependency graph functions ────────────────────────────────────────────────

#[pyfunction]
#[pyo3(signature = (root, files))]
fn build_dependency_graph(root: &str, files: Vec<String>) -> PyDependencyGraph {
    PyDependencyGraph {
        inner: DependencyGraph::build(Path::new(root), &files),
    }
}

#[pyfunction]
#[pyo3(signature = (root, files, config))]
fn build_dependency_graph_with_config(
    root: &str,
    files: Vec<String>,
    config: PyRef<'_, PyAnalysisConfig>,
) -> PyDependencyGraph {
    build_dependency_graph_with_config_impl(root, files, &config)
}

// ── Module ────────────────────────────────────────────────────────────────────

#[pymodule]
fn lorekeeper(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyAnalysisPathKind>()?;
    m.add_class::<PyAnalysisConfig>()?;

    m.add_class::<PyItemKind>()?;
    m.add_class::<PySkeletonStatus>()?;
    m.add_class::<PyDiagnosticSeverity>()?;
    m.add_class::<PyDiagnosticCode>()?;
    m.add_class::<PyImportKind>()?;
    m.add_class::<PyImportResolutionStatus>()?;

    m.add_class::<PyDiagnostic>()?;
    m.add_class::<PyParameterInfo>()?;
    m.add_class::<PySkeletonItem>()?;
    m.add_class::<PySkeleton>()?;

    m.add_class::<PyFileCacheEntry>()?;
    m.add_class::<PyFileDiff>()?;
    m.add_class::<PyGatheredFile>()?;
    m.add_class::<PyFileFailure>()?;
    m.add_class::<PyStructuredGatherResult>()?;

    m.add_class::<PyRawImport>()?;
    m.add_class::<PyResolvedImport>()?;
    m.add_class::<PyFileDependencies>()?;
    m.add_class::<PyComponentInfo>()?;
    m.add_class::<PyDependencyGraph>()?;

    m.add_function(wrap_pyfunction!(skeletonize, m)?)?;
    m.add_function(wrap_pyfunction!(skeletonize_files, m)?)?;

    m.add_function(wrap_pyfunction!(compute_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(compute_file_hashes_with_config, m)?)?;
    m.add_function(wrap_pyfunction!(diff_file_hashes, m)?)?;
    m.add_function(wrap_pyfunction!(list_project_file_paths, m)?)?;
    m.add_function(wrap_pyfunction!(list_project_file_paths_with_config, m)?)?;
    m.add_function(wrap_pyfunction!(gather_files, m)?)?;

    m.add_function(wrap_pyfunction!(build_dependency_graph, m)?)?;
    m.add_function(wrap_pyfunction!(build_dependency_graph_with_config, m)?)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyDict, PyList};
    use tempfile::tempdir;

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
    fn py_analysis_config_helpers_work() {
        let config = PyAnalysisConfig::new(
            Some(vec!["src".to_string()]),
            Some(vec!["vendor".to_string()]),
            Some(vec!["src".to_string()]),
            Some(vec!["tests".to_string()]),
            Some(vec!["gen".to_string()]),
            Some(vec!["vendor".to_string()]),
            Some(100),
        );

        assert!(config.includes_path("src/app.py"));
        assert!(!config.includes_path("vendor/lib.py"));
        assert!(config.allows_file_size(100));
        assert!(!config.allows_file_size(101));
        assert_eq!(
            config.classify_path("src/app.py"),
            PyAnalysisPathKind::Source
        );
        assert!(config.is_source_path("src/app.py"));
        assert!(config.is_test_path("tests/test_app.py"));
        assert!(config.is_generated_path("gen/schema.py"));
        assert!(config.is_vendor_path("vendor/lib.py"));
        assert!(config.has_active_filters());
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
            let first_item = items.get_item(0).unwrap();
            let item = first_item.cast::<PyDict>().unwrap();

            let decorators_any = item.get_item("decorators").unwrap().unwrap();
            let decorators = decorators_any.cast::<PyList>().unwrap();

            assert_eq!(decorators.len(), 1);
            let first = decorators.get_item(0).unwrap().extract::<String>().unwrap();
            assert_eq!(first, "@retry(times=3)");
        });
    }

    #[test]
    fn py_gather_files_exposes_content_and_skeletons() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("service.py"), "def run():\n    pass\n").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "plain text body\n").unwrap();

        let result = gather_files(
            dir.path().to_string_lossy().as_ref(),
            vec![
                "service.py".to_string(),
                "notes.txt".to_string(),
                "missing.py".to_string(),
            ],
        );

        assert_eq!(result.files.len(), 2);
        assert_eq!(result.failed.len(), 1);
        assert!(!result.is_empty());
        assert!(result.has_failures());

        assert_eq!(result.files[0].path, "service.py");
        assert_eq!(result.files[0].content, "def run():\n    pass\n");
        assert!(result.files[0].skeleton.as_ref().unwrap().is_skeletonized);

        assert_eq!(result.files[1].path, "notes.txt");
        assert_eq!(result.files[1].content, "plain text body\n");
        assert_eq!(
            result.files[1].skeleton.as_ref().unwrap().status,
            PySkeletonStatus::Unsupported
        );

        assert_eq!(result.failed[0].path, "missing.py");
    }

    #[test]
    fn py_config_aware_file_listing_respects_filters() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
        std::fs::write(dir.path().join("src").join("app.py"), "print('ok')").unwrap();
        std::fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1").unwrap();

        let config = PyAnalysisConfig::new(
            Some(vec!["src".to_string(), "vendor".to_string()]),
            Some(vec!["vendor".to_string()]),
            None,
            None,
            None,
            None,
            None,
        );

        let files = list_project_file_paths_with_config_impl(
            dir.path().to_string_lossy().as_ref(),
            &config,
        );

        assert_eq!(files, vec!["src/app.py"]);
    }

    #[test]
    fn py_config_aware_hashing_respects_filters() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
        std::fs::write(dir.path().join("src").join("small.py"), "print('ok')").unwrap();
        std::fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1").unwrap();

        let config = PyAnalysisConfig::new(
            Some(vec!["src".to_string(), "vendor".to_string()]),
            Some(vec!["vendor".to_string()]),
            None,
            None,
            None,
            None,
            None,
        );

        let (_hash, result) = compute_file_hashes_with_config_impl(
            dir.path().to_string_lossy().as_ref(),
            HashMap::new(),
            &config,
        )
        .unwrap();

        assert!(result.contains_key("src/small.py"));
        assert!(!result.contains_key("vendor/lib.py"));
    }

    #[test]
    fn py_dependency_graph_exposes_import_metadata() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.py"),
            "import requests\nimport local_mod\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("local_mod.py"), "VALUE = 1\n").unwrap();

        let graph = build_dependency_graph(
            dir.path().to_string_lossy().as_ref(),
            vec!["app.py".to_string(), "local_mod.py".to_string()],
        );

        let imports = graph.imports_of("app.py");
        assert_eq!(imports.len(), 2);

        let unresolved = graph.unresolved_imports_of("app.py");
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].raw_path, "requests");

        let resolved = graph.resolved_imports_of("app.py");
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].resolved_path.as_deref(), Some("local_mod.py"));

        assert!(graph.has_unresolved_imports("app.py"));
        assert!(!graph.has_unresolved_imports("local_mod.py"));
    }

    #[test]
    fn py_dependency_graph_with_config_filters_paths() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("vendor")).unwrap();
        std::fs::write(dir.path().join("main.py"), "import vendor.lib\n").unwrap();
        std::fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1\n").unwrap();

        let config = PyAnalysisConfig::new(
            None,
            Some(vec!["vendor".to_string()]),
            None,
            None,
            None,
            None,
            None,
        );

        let graph = build_dependency_graph_with_config_impl(
            dir.path().to_string_lossy().as_ref(),
            vec!["main.py".to_string(), "vendor/lib.py".to_string()],
            &config,
        );

        assert_eq!(graph.all_files(), vec!["main.py".to_string()]);
        assert!(graph.dependencies_of("main.py").is_empty());

        assert!(graph.has_unresolved_imports("main.py"));
        let unresolved = graph.unresolved_imports_of("main.py");
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].raw_path, "vendor.lib");
    }
}
