from __future__ import annotations

from typing import Any, Literal


class PyItemKind:
    Function: PyItemKind
    Struct: PyItemKind
    Enum: PyItemKind
    Trait: PyItemKind
    Impl: PyItemKind
    Const: PyItemKind
    Static: PyItemKind
    TypeAlias: PyItemKind
    Class: PyItemKind

    def __str__(self) -> str: ...


class PySkeletonStatus:
    Unsupported: PySkeletonStatus
    ParseFailed: PySkeletonStatus
    NoItems: PySkeletonStatus
    Skeletonized: PySkeletonStatus

    def __str__(self) -> str: ...


class PySkeletonItem:
    name: str
    signature: str
    kind: PyItemKind
    range: tuple[int, int]
    methods: list[str]
    decorators: list[str]

    def __repr__(self) -> str: ...
    def extract(self, source: str) -> str: ...


class PySkeleton:
    path: str
    items: list[PySkeletonItem]
    status: PySkeletonStatus
    is_skeletonized: bool

    def to_prompt_string(self) -> str: ...
    def to_compact_string(self) -> str: ...
    def to_dict(self) -> dict[str, Any]: ...
    def __repr__(self) -> str: ...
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


class PyGatherResult:
    context: str
    processed: list[str]
    failed: list[tuple[str, str]]


class PyImportKind:
    Use: PyImportKind
    Import: PyImportKind
    FromImport: PyImportKind

    def __str__(self) -> str: ...


class PyRawImport:
    path: str
    kind: PyImportKind


class PyFileDependencies:
    file: str
    resolved: list[str]

    @property
    def raw_imports(self) -> list[PyRawImport]: ...


class PyComponentInfo:
    members: list[str]
    total_in_degree: int
    size: int
    score: int

    def __repr__(self) -> str: ...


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
    def all_files(self) -> list[str]: ...
    def __repr__(self) -> str: ...


def skeletonize(path: str, content: str) -> PySkeleton: ...
def skeletonize_files(files: list[tuple[str, str]]) -> list[PySkeleton]: ...

def compute_file_hashes(
    root: str,
    cached: dict[str, PyFileCacheEntry],
) -> tuple[str, dict[str, PyFileCacheEntry]]: ...

def diff_file_hashes(
    current: dict[str, PyFileCacheEntry],
    cached: dict[str, PyFileCacheEntry],
) -> PyFileDiff: ...

def list_project_files(root: str) -> tuple[str, int]: ...
def gather_context(root: str, files: list[str]) -> PyGatherResult: ...
def gather_compact_context(root: str, files: list[str]) -> PyGatherResult: ...
def build_dependency_graph(root: str, files: list[str]) -> PyDependencyGraph: ...
