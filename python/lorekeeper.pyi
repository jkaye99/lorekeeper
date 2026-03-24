from __future__ import annotations

from typing import ClassVar


class PyAnalysisPathKind:
    Source: ClassVar[PyAnalysisPathKind]
    Test: ClassVar[PyAnalysisPathKind]
    Generated: ClassVar[PyAnalysisPathKind]
    Vendor: ClassVar[PyAnalysisPathKind]
    Other: ClassVar[PyAnalysisPathKind]

    def __str__(self) -> str: ...


class PyAnalysisConfig:
    include_roots: list[str]
    exclude_roots: list[str]
    source_roots: list[str]
    test_roots: list[str]
    generated_roots: list[str]
    vendor_roots: list[str]
    max_file_size_bytes: int | None

    def __init__(
        self,
        include_roots: list[str] | None = None,
        exclude_roots: list[str] | None = None,
        source_roots: list[str] | None = None,
        test_roots: list[str] | None = None,
        generated_roots: list[str] | None = None,
        vendor_roots: list[str] | None = None,
        max_file_size_bytes: int | None = None,
    ) -> None: ...

    def includes_path(self, path: str) -> bool: ...
    def allows_file_size(self, size_bytes: int) -> bool: ...
    def classify_path(self, path: str) -> PyAnalysisPathKind: ...
    def is_source_path(self, path: str) -> bool: ...
    def is_test_path(self, path: str) -> bool: ...
    def is_generated_path(self, path: str) -> bool: ...
    def is_vendor_path(self, path: str) -> bool: ...
    def has_active_filters(self) -> bool: ...


class PyItemKind:
    Function: ClassVar[PyItemKind]
    Struct: ClassVar[PyItemKind]
    Enum: ClassVar[PyItemKind]
    Trait: ClassVar[PyItemKind]
    Impl: ClassVar[PyItemKind]
    Const: ClassVar[PyItemKind]
    Static: ClassVar[PyItemKind]
    TypeAlias: ClassVar[PyItemKind]
    Class: ClassVar[PyItemKind]

    def __str__(self) -> str: ...


class PySkeletonStatus:
    Unsupported: ClassVar[PySkeletonStatus]
    ParseFailed: ClassVar[PySkeletonStatus]
    NoItems: ClassVar[PySkeletonStatus]
    Skeletonized: ClassVar[PySkeletonStatus]

    def __str__(self) -> str: ...


class PyDiagnosticSeverity:
    Info: ClassVar[PyDiagnosticSeverity]
    Warning: ClassVar[PyDiagnosticSeverity]
    Error: ClassVar[PyDiagnosticSeverity]

    def __str__(self) -> str: ...


class PyDiagnosticCode:
    FileReadFailed: ClassVar[PyDiagnosticCode]
    PathTraversalBlocked: ClassVar[PyDiagnosticCode]
    UnsupportedLanguage: ClassVar[PyDiagnosticCode]
    ParseFailed: ClassVar[PyDiagnosticCode]
    NoItems: ClassVar[PyDiagnosticCode]
    SkeletonizationFailed: ClassVar[PyDiagnosticCode]

    def __str__(self) -> str: ...


class PyDiagnostic:
    code: PyDiagnosticCode
    severity: PyDiagnosticSeverity
    message: str
    path: str | None


class PyParameterInfo:
    name: str
    annotation: str | None
    default_value: str | None


class PySkeletonItem:
    name: str
    signature: str
    kind: PyItemKind
    range: tuple[int, int]
    methods: list[str]
    decorators: list[str]
    qualified_name: str | None
    parameters: list[PyParameterInfo]
    return_annotation: str | None
    bases: list[str]
    visibility: str | None
    is_async: bool

    def extract(self, source: str) -> str: ...


class PySkeleton:
    path: str
    items: list[PySkeletonItem]
    status: PySkeletonStatus
    is_skeletonized: bool

    def to_dict(self) -> object: ...
    def __len__(self) -> int: ...
    def __getitem__(self, idx: int) -> PySkeletonItem: ...


class PyFileCacheEntry:
    hash: str
    mtime: int

    def __init__(self, hash: str, mtime: int) -> None: ...


class PyFileDiff:
    changed: list[str]
    deleted: list[str]
    unchanged: list[str]

    @property
    def has_changes(self) -> bool: ...


class PyGatheredFile:
    path: str
    content: str
    skeleton: PySkeleton | None


class PyFileFailure:
    path: str
    reason: str
    diagnostic: PyDiagnostic


class PyStructuredGatherResult:
    files: list[PyGatheredFile]
    failed: list[PyFileFailure]
    diagnostics: list[PyDiagnostic]

    def processed_paths(self) -> list[str]: ...

    @property
    def is_empty(self) -> bool: ...

    @property
    def has_failures(self) -> bool: ...


class PyImportKind:
    Use: ClassVar[PyImportKind]
    Import: ClassVar[PyImportKind]
    FromImport: ClassVar[PyImportKind]

    def __str__(self) -> str: ...


class PyImportResolutionStatus:
    Resolved: ClassVar[PyImportResolutionStatus]
    Unresolved: ClassVar[PyImportResolutionStatus]

    def __str__(self) -> str: ...


class PyRawImport:
    path: str
    kind: PyImportKind


class PyResolvedImport:
    raw_path: str
    kind: PyImportKind
    resolved_path: str | None
    status: PyImportResolutionStatus


class PyFileDependencies:
    file: str
    raw_imports: list[PyRawImport]
    resolved: list[str]
    imports: list[PyResolvedImport]


class PyComponentInfo:
    members: list[str]
    total_in_degree: int
    size: int
    score: int


class PyDependencyGraph:
    def in_degree(self, file: str) -> int: ...
    def out_degree(self, file: str) -> int: ...
    def most_imported(self, top_n: int) -> list[tuple[str, int]]: ...
    def dependencies_of(self, file: str) -> list[str]: ...
    def dependents_of(self, file: str) -> list[str]: ...
    def leaf_files(self) -> list[str]: ...
    def isolated_files(self) -> list[str]: ...
    def ranked_components(self, top_n: int) -> list[PyComponentInfo]: ...
    def file_dependencies(self, file: str) -> PyFileDependencies | None: ...
    def imports_of(self, file: str) -> list[PyResolvedImport]: ...
    def unresolved_imports_of(self, file: str) -> list[PyResolvedImport]: ...
    def resolved_imports_of(self, file: str) -> list[PyResolvedImport]: ...
    def has_unresolved_imports(self, file: str) -> bool: ...
    def all_files(self) -> list[str]: ...


def skeletonize(path: str, content: str) -> PySkeleton: ...
def skeletonize_files(files: list[tuple[str, str]]) -> list[PySkeleton]: ...

def compute_file_hashes(
    root: str,
    cached: dict[str, PyFileCacheEntry],
) -> tuple[str, dict[str, PyFileCacheEntry]]: ...

def compute_file_hashes_with_config(
    root: str,
    cached: dict[str, PyFileCacheEntry],
    config: PyAnalysisConfig,
) -> tuple[str, dict[str, PyFileCacheEntry]]: ...

def diff_file_hashes(
    current: dict[str, PyFileCacheEntry],
    cached: dict[str, PyFileCacheEntry],
) -> PyFileDiff: ...

def list_project_file_paths(root: str) -> list[str]: ...
def list_project_file_paths_with_config(
    root: str,
    config: PyAnalysisConfig,
) -> list[str]: ...

def gather_files(
    root: str,
    files: list[str],
) -> PyStructuredGatherResult: ...

def build_dependency_graph(
    root: str,
    files: list[str],
) -> PyDependencyGraph: ...

def build_dependency_graph_with_config(
    root: str,
    files: list[str],
    config: PyAnalysisConfig,
) -> PyDependencyGraph: ...
