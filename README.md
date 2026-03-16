# Project Overview

**Lorekeeper** is a modular architecture analysis tool designed to extract, analyze, and document the structural metadata of source code repositories. By combining high-performance static analysis with LLM-driven reasoning, Lorekeeper enables developers to generate up-to-date documentation, identify architectural bottlenecks, and maintain a deep understanding of complex codebases.

# Table of Contents

1. [Architecture](#architecture)
2. [Technology Stack](#technology-stack)
3. [Code Structure](#code-structure)
4. [Usage](#usage)
5. [Deployment](#deployment)
6. [Development Workflow](#development-workflow)
7. [Contributing](#contributing)

# Architecture

Lorekeeper follows a layered architecture designed for extensibility and performance:

*   **Core Analysis Engine:** The foundation of the system. It performs language-agnostic dependency resolution and code skeletonization. It utilizes a strategy pattern to support multiple programming languages, allowing for easy integration of new syntax rules.
*   **CLI Orchestration Layer:** Manages the high-level workflow. It coordinates the `DiscoveryEngine` (for file system traversal) and the `IntelligenceOrchestrator` (for LLM interactions).
*   **LLM Integration Subsystem:** A provider-agnostic layer that abstracts LLM interactions. It supports various backends (e.g., Ollama, Gemini) via a unified `LlmProvider` trait, enabling the system to switch models based on the task (Scout, Scholar, or Scribe).
*   **Python FFI Bridge:** Exposes the Rust core to Python via `PyO3`. This allows users to write custom analysis scripts or integrate Lorekeeper into existing Python-based CI/CD pipelines while maintaining native performance.

# Technology Stack

*   **Language:** Rust (Core & CLI) for memory safety and performance; Python (Bindings) for scripting.
*   **Static Analysis:** Custom tree-sitter-like node analysis for code skeletonization.
*   **Concurrency:** `tokio` for asynchronous LLM orchestration and file I/O.
*   **FFI:** `PyO3` and `maturin` for seamless Rust-to-Python interoperability.
*   **Design Tradeoffs:** 
    *   *Strategy Pattern:* Used for language analyzers to ensure the core engine remains decoupled from specific language syntax.
    *   *Provider Pattern:* Used for LLM backends to prevent vendor lock-in and allow for local (Ollama) vs. cloud (Gemini) model flexibility.

# Code Structure

*   `/core`: The engine responsible for parsing and graph generation.
    *   `dependency/`: Logic for building dependency graphs and resolving imports.
    *   `skeletonizer/`: Logic for reducing source code to its structural "skeleton" (signatures, docstrings).
    *   `discovery/`: File system traversal and change detection.
*   `/cli`: The user-facing interface.
    *   `llm/`: Provider implementations and the `LlmRuntime` manager.
    *   `orchestrator.rs`: The `IntelligenceOrchestrator` which manages the agentic workflow.
*   `/python`: Python bindings exposing the core functionality for custom scripting.

# Usage

### CLI Usage
The CLI is designed to orchestrate repository analysis. You can configure the engine using the following flags:

| Flag | Description | Default |
| :--- | :--- | :--- |
| `[path]` | Path to the repository | `.` |
| `-o, --output` | Output file path | `README_AI.md` |
| `-f, --force` | Overwrite existing output | `false` |
| `--template` | Path to a custom template file | - |
| `--refine` | Feedback string for refinement | - |
| `--provider` | LLM provider to use | `gemini-grpc` |
| `--scout-model` | Model for the scout agent | - |
| `--scholar-model` | Model for the scholar agent | - |
| `--scribe-model` | Model for the scribe agent | - |
| `--inspect` | Path to inspect structural metadata | - |

Example workflow:
```bash
# Analyze current directory and generate documentation
lorekeeper --output docs/ARCHITECTURE.md --provider gemini-grpc

# Force regeneration with a specific model
lorekeeper --force --scribe-model gemini-1.5-pro
```

### Python API Usage
You can leverage the core engine directly in Python for custom analysis:
```python
import lorekeeper

# Build a dependency graph for a project
graph = lorekeeper.build_dependency_graph("./my_project", ["main.py", "utils.py"])

# Identify central components
central = graph.ranked_components(top_n=5)
print(central)
```

# Deployment

Lorekeeper is distributed as a binary via Cargo or as a Python package via PyPI. 
*   **Production:** Deploy as a containerized service in CI/CD pipelines. Ensure the environment variables for the chosen LLM provider (e.g., `GEMINI_API_KEY` or `OLLAMA_URL`) are injected at runtime.
*   **Local:** Install via `cargo install` or `pip install .` for local repository auditing.

# Development Workflow

1.  **Environment:** Ensure `rustc` (latest stable) and `maturin` are installed.
2.  **Testing:** Run `cargo test` for core logic and `pytest` for the Python bindings.
3.  **Adding Languages:** Implement the `LanguageAnalyzer` trait in `core/src/dependency/languages/` and register it in `default_analyzers()`.
4.  **Adding LLM Providers:** Implement the `LlmProvider` trait in `cli/src/llm/provider.rs` and register the new provider in `cli/src/llm/providers.rs`.

# Contributing

We welcome contributions to improve the analysis engine or add new language support.

*   **Improvement Areas:**
    *   Expanding language support (e.g., Go, TypeScript).
    *   Adding more sophisticated graph analysis metrics (e.g., cycle detection).
    *   Enhancing the `IntelligenceOrchestrator` with more specialized agents.
*   **Guidelines:** Please ensure all new code includes unit tests and follows the existing trait-based patterns. Submit pull requests against the `main` branch.