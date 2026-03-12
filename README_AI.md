# Lorekeeper

Lorekeeper is a high-performance, language-agnostic skeletonization engine designed to extract structural signatures from source code. By reducing complex source files to their public-facing interfaces, Lorekeeper enables downstream AI agents to reason about codebase structure without being overwhelmed by implementation details.

---

## Table of Contents
1. [Architecture](#architecture)
2. [Technology Stack](#technology-stack)
3. [Installation](#installation)
4. [Usage](#usage)
5. [Development & Contribution](#development--contribution)
6. [License](#license)

---

## Architecture

Lorekeeper is architected as a modular Rust workspace, separating pure algorithmic logic from interface-specific overhead.

### Design Philosophy
The primary challenge in source skeletonization is balancing **precision** (retaining enough context) with **compression** (minimizing token usage). 

- **The Core (`/core`)**: The engine is built around a `DiscoveryEngine` and an `IntelligenceOrchestrator`. It leverages `tree-sitter` for robust syntactic parsing rather than error-prone regex. By generating a high-fidelity "skeleton" of the AST, we ensure that exported APIs, function signatures, and structural definitions remain intact while internal logic is stripped away.
- **The Interface Layers**:
    - **CLI**: A high-speed, `tokio`-powered runner for local filesystem analysis and batch processing.
    - **Python Bindings**: Built via `PyO3`, this layer allows data scientists and LLM application developers to integrate skeletonization directly into Python-based RAG (Retrieval-Augmented Generation) pipelines.

### Data Flow
1. **Source Discovery**: Files are scanned using `ignore` patterns (standardizing on `.gitignore` conventions).
2. **Skeletonization**: The `Skeletonizer` uses `tree-sitter` parsers to navigate the source.
3. **Caching**: Signature patterns are hashed and stored in the `QueryCache` to prevent redundant re-parsing of static library files.
4. **Report Generation**: An `AnalysisReport` is generated, providing the caller with the reduced code footprint.

---

## Technology Stack

| Component | Choice | Tradeoff |
| :--- | :--- | :--- |
| **Language** | Rust 2024 | Steep learning curve; however, provides zero-cost abstractions and memory safety essential for heavy AST traversal. |
| **Parsing** | `tree-sitter` | Requires maintaining grammar bindings, but offers superior resiliency to malformed code compared to a full compiler front-end. |
| **Concurrency** | `rayon` + `tokio` | `rayon` handles CPU-bound AST parsing, while `tokio` manages async I/O orchestration. |
| **AI Integration** | `rig-core` | Simplifies the implementation of LLM-native agents that might interact with these skeletons. |

---

## Usage

### CLI Interface
The CLI tool is the primary entry point for repository analysis.

```bash
# Analyze a specific directory and output the skeleton
lorekeeper -- /path/to/directory --output DOCS.md

### Python Integration
You can use the native extension directly in Python:

```python
import lorekeeper

# Skeletonize a single file content
code = "def add(a, b): return a + b"
skeleton = lorekeeper.skeletonize("test.py", code)
print(skeleton) # Output: def add(a, b): ...
```

---

## Development & Contribution

We welcome contributions to improve our parsing precision and expand language support.

### Areas for Improvement
- **Incremental Analysis**: The current cache is ephemeral. Implementing persistent caching (e.g., SQLite or binary local store) would significantly speed up repeated scans of large repos.
- **Deeper Tree-Sitter Support**: We currently prioritize Rust/Python. Support for other languages would be beneficial.
- **Heuristic Refinement**: The `collapse_whitespace_and_format` logic can be aggressive. Fine-tuning this for different documentation standards (e.g., Doxygen vs. Docstrings) is a priority.

### Setup
Ensure you have the Rust toolchain installed.
```bash
# Clone the repository
git clone <repository_url>
cd lorekeeper

# Build the workspace
cargo build --release

# Run tests
cargo test
```
