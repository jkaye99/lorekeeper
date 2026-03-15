# Lorekeeper

Lorekeeper is a high-performance software architecture analysis tool designed to bridge the gap between raw source code and AI-driven insights. By employing a technique called "skeletonization," Lorekeeper extracts structural metadata—such as function signatures, type definitions, and docstrings—while stripping away implementation details. This reduces noise and token consumption, allowing Large Language Models (LLMs) to reason over entire codebases effectively.

The system combines static analysis (via Tree-sitter), graph theory (dependency ranking), and a multi-stage AI agent pipeline to generate architectural documentation, perform impact analysis, and provide high-level system overviews.

# Table of Contents

- [Project Overview](#project-overview)
- [Architecture](#architecture)
- [Technology Stack](#technology-stack)
- [Code Structure](#code-structure)
- [Usage](#usage)
- [Deployment](#deployment)
- [Development Workflow](#development-workflow)
- [Contributing](#contributing)

# Architecture

Lorekeeper is designed as a modular Rust workspace consisting of three primary layers:

### 1. The Core Analysis Engine (`core`)
The engine is responsible for the heavy lifting of static analysis.
- **Skeletonizer:** Uses Tree-sitter to parse source files and extract "skeletons." It preserves the "what" (API surface) and discards the "how" (logic).
- **Dependency Graph:** Analyzes import statements to build a directed graph of the codebase. It calculates file importance using metrics like in-degree (how many files depend on this) to prioritize context for the AI.
- **Discovery Module:** Manages file system scanning, ignores irrelevant files (via `.gitignore` logic), and uses BLAKE3 hashing to track changes and optimize re-processing.

### 2. The Intelligence Orchestrator (`cli`)
The CLI layer manages the `IntelligenceOrchestrator`, which implements a multi-stage agentic pipeline:
- **Scout:** Performs initial repository reconnaissance to identify entry points and core modules.
- **Scholar:** Conducts deep architectural analysis, identifying patterns, design trade-offs, and structural bottlenecks.
- **Scribe:** Synthesizes the findings from the previous stages into high-quality documentation or reports.

### 3. The Python FFI Layer (`python`)
A PyO3-based wrapper that exposes the Core Engine's capabilities to the Python ecosystem, enabling data scientists and DevOps engineers to integrate Lorekeeper's analysis into existing Python-based tooling.

# Technology Stack

- **Language:** Rust (Edition 2024) for memory safety, concurrency, and performance.
- **Parsing:** `tree-sitter` with specialized grammars for Rust and Python.
- **AI Framework:** `rig-core` for managing LLM interactions and agent workflows.
- **Concurrency:** `tokio` for async orchestration and `rayon` for parallel file processing.
- **FFI:** `pyo3` for seamless Python integration.
- **Hashing:** `blake3` for high-speed file change detection.
- **Serialization:** `serde` and `serde_json` for structured data exchange between agents.

### Design Tradeoffs
- **Skeletonization vs. Full Parsing:** By focusing on skeletons rather than full ASTs, we significantly reduce the context window requirements for LLMs, enabling the analysis of much larger projects than traditional "copy-paste" methods.
- **Static vs. Dynamic Analysis:** Lorekeeper relies entirely on static analysis to remain language-agnostic and environment-independent, avoiding the overhead of compiling or running the target code.

# Code Structure

The project is organized as a Cargo workspace:

- **`core/`**: The foundational library.
    - `skeletonizer.rs`: Logic for stripping code bodies and extracting signatures.
    - `dependency.rs`: Import extraction and graph construction.
    - `discovery.rs`: File system traversal and change tracking.
- **`cli/`**: The primary binary interface.
    - `orchestrator.rs`: Implementation of the Scout, Scholar, and Scribe agent pipeline.
    - `config.rs`: Application configuration and environment management.
- **`python/`**: The Python extension module.
    - `lib.rs`: PyO3 bindings mapping Rust structs (e.g., `Skeleton`, `GatherResult`) to Python classes.

# Usage

### CLI Usage
Lorekeeper can be used to analyze a local directory:

```bash
# Analyze the current directory and generate a report
cargo run

# Analyze a different directory
cargo run -- /path/to/directory --output README.md

# Force regeneration when cache has not changed
cargo run -- --force
```

### Python API
The core engine can be utilized within Python scripts:

```python
import lorekeeper

# Skeletonize a specific file
skeleton = lorekeeper.skeletonize("main.rs", "fn main() { println!(\"Hello\"); }")
print(skeleton.to_prompt_string())

# Gather context for an entire project
context = lorekeeper.gather_context("./src", ["main.rs", "lib.rs"])
```

# Deployment

### Binary Distribution
Lorekeeper is compiled as a statically linked binary. 
- **Production Build:** `cargo build --release`
- **Artifacts:** The resulting binary in `target/release/lorekeeper` can be distributed to CI/CD environments or developer workstations.

### Python Package
The Python bindings are built using `maturin`.
- **Development:** `maturin develop`
- **Distribution:** `maturin build --release` to generate wheels for PyPI.

# Development Workflow

1.  **Prerequisites:** Install Rust (latest stable), Python 3.9+, and `maturin`.
2.  **Building:** Use `cargo build` at the workspace root to compile all components.
3.  **Testing:** 
    - Rust tests: `cargo test`
    - Python tests: `pytest` (requires `maturin develop`)
4.  **Environment:** Create a `.env` file in the root with your LLM provider credentials (e.g., `GEMINI_API_KEY`).

# Contributing

We welcome contributions to Lorekeeper. Areas of particular interest include:
- **Language Support:** Adding new Tree-sitter grammars to `core/src/skeletonizer.rs`.
- **Agent Prompts:** Refining the prompts in `cli/src/orchestrator.rs` for better architectural insights.
- **Performance:** Optimizing the dependency graph construction for massive repositories.

Please ensure all pull requests include updated tests and adhere to the existing code style (run `cargo fmt` and `cargo clippy` before submitting).