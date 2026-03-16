"""
Type stubs for the lorekeeper Python package.

Lorekeeper — core parsing and discovery engine for codebases.
No AI dependencies — bring your own LLM client and prompts.
"""

from __future__ import annotations
from typing import Iterator, overload

# ── Enums ─────────────────────────────────────────────────────────────────────

class PyItemKind:
    """The kind of top-level construct a SkeletonItem represents."""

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
    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...


class PyImportKind:
    """The kind of import statement a RawImport represents."""

    Use: PyImportKind
    """Rust `use` or `mod` declaration."""
    Import: PyImportKind
    """Python `import foo` statement."""
    FromImport: PyImportKind
    """Python `from foo import bar` statement."""

    def __str__(self) -> str: ...
    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...


# ── Skeleton types ────────────────────────────────────────────────────────────

class PySkeletonItem:
    """A single top-level item extracted from a source file.

    Attributes:
        name: The identifier name — e.g. ``Config``, ``new``, ``DataProcessor``.
              For impl items this is the type being implemented.
              Empty string if no name node is found.
        signature: The collapsed single-line signature with body replaced by
                   ``{ ... }`` (Rust) or ``: ...`` (Python).
        kind: The PyItemKind of this construct.
        range: A ``(start_byte, end_byte)`` tuple of this node's byte position
               in the original source.
        methods: Signatures of child items for Impl, Trait, and Class nodes.
                 Empty for all other kinds.
    """

    name: str
    signature: str
    kind: PyItemKind
    range: tuple[int, int]
    methods: list[str]

    def __repr__(self) -> str: ...

    def extract(self, source: str) -> str:
        """Extracts the original source text of this item using its byte range.

        Args:
            source: The full source text of the file this item was parsed from.
                    Must be the same string that was passed to ``skeletonize()``.

        Returns:
            The original source text including the full implementation body,
            not the collapsed signature.

        Raises:
            ValueError: If the range is out of bounds for the given source.
        """
        ...


class PySkeleton:
    """The structured result of skeletonizing a source file.

    Supports index access and iteration via the sequence protocol::

        skeleton[0]                    # index access
        for item in skeleton: ...      # iteration
        len(skeleton)                  # item count

    Prefer ``skeleton.items`` for list comprehensions — it's more explicit::

        fns = [i for i in skeleton.items if i.kind == PyItemKind.Function]

    Attributes:
        path: The file path as a string.
        items: Top-level items in source order.
        is_skeletonized: False for unsupported file types or files with no
                         structural nodes — fall back to original content.
    """

    path: str
    items: list[PySkeletonItem]
    is_skeletonized: bool

    def to_prompt_string(self) -> str:
        """Renders the full skeleton as a formatted string for an LLM prompt.

        Includes all signatures and Python docstrings. Use for the scholar
        and scribe passes where signature detail matters.
        """
        ...

    def to_compact_string(self) -> str:
        """Renders a compact name-only summary for token-efficient triage.

        Shows only the file path and item names grouped by kind — no
        signatures, no bodies. Typically 5–10x smaller than
        ``to_prompt_string()``. Use for the scout pass or any situation
        where token budget is a concern.

        Example output::

            // [COMPACT] core/src/discovery.rs
            //   struct:  FileCacheEntry, CacheEntry, FileDiff, GatherResult
            //   impl:    DiscoveryEngine
        """
        ...

    def to_dict(self) -> dict:
        """Returns the skeleton as a nested Python dict for serialization.

        Shape::

            {
                "path": str,
                "is_skeletonized": bool,
                "items": [
                    {
                        "name": str,
                        "signature": str,
                        "kind": str,          # e.g. "Function", "Impl", "Class"
                        "range": [int, int],   # [start_byte, end_byte]
                        "methods": [str, ...]
                    }
                ]
            }
        """
        ...

    def __repr__(self) -> str: ...
    def __len__(self) -> int: ...
    def __iter__(self) -> Iterator[PySkeletonItem]: ...

    @overload
    def __getitem__(self, idx: int) -> PySkeletonItem: ...
    @overload
    def __getitem__(self, idx: slice) -> list[PySkeletonItem]: ...
    def __getitem__(self, idx: int | slice) -> PySkeletonItem | list[PySkeletonItem]: ...


# ── Discovery types ───────────────────────────────────────────────────────────

class PyFileCacheEntry:
    """Per-file cache state used for incremental hashing.

    Attributes:
        hash: The blake3 hex digest of the file contents.
        mtime: Unix timestamp in seconds of the file's last modification.

    Pass a dict of these keyed by relative path as the ``cached`` argument
    to ``compute_file_hashes()``. Pass an empty dict for a cold start.
    """

    hash: str
    mtime: int

    def __init__(self, hash: str, mtime: int) -> None: ...


class PyFileDiff:
    """The result of diffing current file hashes against a cached state.

    Attributes:
        changed: Paths that are new or whose content has changed.
        deleted: Paths present in the cache that no longer exist on disk.
        unchanged: Paths whose content hash is identical to the cache.
        has_changes: True if any files changed or were deleted.
    """

    changed: list[str]
    deleted: list[str]
    unchanged: list[str]

    @property
    def has_changes(self) -> bool: ...


class PyGatherResult:
    """The result of gathering and skeletonizing context for a set of files.

    Attributes:
        context: The assembled context string ready to pass to an LLM.
        processed: Paths that were successfully read and skeletonized.
        failed: List of ``(path, reason)`` tuples for files that could not
                be read or processed.
    """

    context: str
    processed: list[str]
    failed: list[tuple[str, str]]


# ── Dependency types ──────────────────────────────────────────────────────────

class PyRawImport:
    """A raw import statement extracted from a source file before resolution.

    Attributes:
        path: The import path as written in source — e.g. ``crate::discovery``,
              ``pathlib``, or ``.models``.
        kind: The PyImportKind of this import.
    """

    path: str
    kind: PyImportKind


class PyFileDependencies:
    """All dependency information extracted from a single file.

    Attributes:
        file: Relative path of this file within the project.
        raw_imports: Import statements as they appear in the source.
        resolved: Project-local files this file depends on after resolution.
                  External packages that cannot be resolved are omitted.
    """

    file: str
    raw_imports: list[PyRawImport]
    resolved: list[str]


class PyComponentInfo:
    """A scored architectural component produced by SCC detection.

    Single-file components are the common case in well-structured Rust.
    Multi-file components are cyclic subsystems — groups of mutually dependent
    files that form a single architectural unit and should be selected together.

    Attributes:
        members: All files that form this component.
        total_in_degree: Sum of in-degrees across all member files.
        size: Number of files in the component.
        score: Composite score (``total_in_degree + size``) used for ranking.
    """

    members: list[str]
    total_in_degree: int
    size: int
    score: int

    def __repr__(self) -> str: ...


class PyDependencyGraph:
    """A directed graph of intra-project file dependencies.

    Built from import statements across all project files. Only intra-project
    dependencies are included — external packages are dropped during resolution.

    Example::

        listing, _ = lorekeeper.list_project_files("/my/project")
        files = listing.splitlines()
        graph = lorekeeper.build_dependency_graph("/my/project", files)

        print(graph.in_degree("core/src/discovery.rs"))

        for dep in graph.dependencies_of("cli/src/main.rs"):
            print(dep)

        for component in graph.ranked_components(10):
            print(component.members, component.score)
    """

    def in_degree(self, file: str) -> int:
        """Returns the number of project files that import this file.

        High in-degree indicates an architecturally central file.
        """
        ...

    def out_degree(self, file: str) -> int:
        """Returns the number of project files this file imports.

        High out-degree indicates an orchestrator or entry point.
        """
        ...

    def most_imported(self, top_n: int) -> list[tuple[str, int]]:
        """Returns the top n files sorted by in-degree descending."""
        ...

    def dependencies_of(self, file: str) -> list[str]:
        """Returns the project files that this file directly depends on."""
        ...

    def dependents_of(self, file: str) -> list[str]:
        """Returns all project files that directly depend on this file."""
        ...

    def leaf_files(self) -> list[str]:
        """Returns files that are imported by others but import nothing themselves."""
        ...

    def isolated_files(self) -> list[str]:
        """Returns files with no intra-project imports or dependents."""
        ...

    def ranked_components(self, top_n: int) -> list[PyComponentInfo]:
        """Returns architectural components ranked by score descending.

        Each component is a Strongly Connected Component. Multi-file
        components are cyclic subsystems. Score = ``total_in_degree + size``.
        """
        ...

    def file_dependencies(self, file: str) -> PyFileDependencies | None:
        """Returns full dependency details for a file including raw imports."""
        ...

    def all_files(self) -> list[str]:
        """Returns all files tracked in the graph, sorted."""
        ...

    def __repr__(self) -> str: ...


# ── Skeletonizer functions ────────────────────────────────────────────────────

def skeletonize(path: str, content: str) -> PySkeleton:
    """Produces a structured skeleton of a source file.

    Supported languages: Rust (``.rs``), Python (``.py``).
    All other file types return a skeleton with ``is_skeletonized=False``.

    Args:
        path: File path string — used for extension detection and labeling.
        content: The full source text of the file.

    Returns:
        A PySkeleton with ``items``, ``to_prompt_string()``,
        ``to_compact_string()``, and ``to_dict()``.

    Raises:
        ValueError: If tree-sitter fails to parse the file.

    Example::

        with open("src/lib.rs") as f:
            content = f.read()
        skeleton = lorekeeper.skeletonize("src/lib.rs", content)
        for item in skeleton.items:
            print(item.kind, item.name, item.signature)
    """
    ...


def skeletonize_files(files: list[tuple[str, str]]) -> list[PySkeleton]:
    """Skeletonizes a batch of files in parallel across all CPU cores.

    Releases the GIL for the duration so rayon can use all cores without
    blocking other Python threads.

    Files that fail to parse return a skeleton with ``is_skeletonized=False``
    rather than raising. Use ``skeletonize()`` in a loop for per-file errors.

    Args:
        files: A list of ``(path, content)`` tuples.

    Returns:
        A list of PySkeleton values in the same order as the input.
    """
    ...


# ── Discovery functions ───────────────────────────────────────────────────────

def compute_file_hashes(
    root: str,
    cached: dict[str, PyFileCacheEntry],
) -> tuple[str, dict[str, PyFileCacheEntry]]:
    """Builds a complete per-file hash map for the current project state.

    Hashing runs in parallel. Uses mtime gating — if a file's mtime matches
    the cached entry the cached hash is reused without reading the file.

    Args:
        root: Absolute path to the project root.
        cached: Dict mapping relative path strings to PyFileCacheEntry values
                from a previous run. Pass an empty dict for a cold start.

    Returns:
        A tuple of ``(project_hash, file_hashes)`` where ``project_hash`` is a
        blake3 hex digest of the entire project state and ``file_hashes`` maps
        relative paths to PyFileCacheEntry values.

    Raises:
        RuntimeError: If the directory walk fails.

    Example::

        project_hash, hashes = lorekeeper.compute_file_hashes("/my/project", {})
        # Next run — pass previous hashes for mtime-gated incremental hashing
        project_hash2, hashes2 = lorekeeper.compute_file_hashes("/my/project", hashes)
        if project_hash != project_hash2:
            print("Project changed")
    """
    ...


def diff_file_hashes(
    current: dict[str, PyFileCacheEntry],
    cached: dict[str, PyFileCacheEntry],
) -> PyFileDiff:
    """Diffs current file hashes against a cached state.

    The content hash is the source of truth — a file whose mtime changed
    but whose content is identical is correctly reported as unchanged.
    """
    ...


def list_project_files(root: str) -> tuple[str, int]:
    """Returns a sorted flat listing of all files in the project root.

    Respects .gitignore and standard ignore filters.

    Args:
        root: Absolute path to the project root.

    Returns:
        A tuple of ``(file_listing_string, file_count)`` where the listing
        is newline-joined relative paths suitable for passing to an LLM.
    """
    ...


def gather_context(root: str, files: list[str]) -> PyGatherResult:
    """Gathers full skeletons for a list of files.

    Skeletonization runs in parallel. Unsupported file types are passed
    through as raw content. Use for the scholar and scribe passes where
    signature detail matters.

    Args:
        root: Absolute path to the project root.
        files: List of relative path strings to gather.
    """
    ...


def gather_compact_context(root: str, files: list[str]) -> PyGatherResult:
    """Gathers compact name-only summaries for a list of files.

    Typically 5–10x smaller than ``gather_context()``. Unsupported file
    types are omitted entirely to preserve the token savings. Use for the
    scout pass or any situation where token budget is a concern.

    Args:
        root: Absolute path to the project root.
        files: List of relative path strings to gather.
    """
    ...


# ── Dependency graph function ─────────────────────────────────────────────────

def build_dependency_graph(root: str, files: list[str]) -> PyDependencyGraph:
    """Builds a directed dependency graph from import statements.

    Parsing runs in parallel across all CPU cores. Only intra-project
    dependencies are included — external packages are silently dropped.

    Args:
        root: Absolute path to the project root.
        files: List of relative path strings. Typically the output of
               ``list_project_files()`` split by newline.

    Example::

        listing, _ = lorekeeper.list_project_files("/my/project")
        files = listing.splitlines()
        graph = lorekeeper.build_dependency_graph("/my/project", files)
        for component in graph.ranked_components(10):
            print(component.members, component.score)
    """
    ...
