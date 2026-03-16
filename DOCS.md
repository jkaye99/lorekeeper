# Lorekeeper

Lorekeeper is an advanced, AI-powered architectural analysis and documentation generation system. It automates the process of understanding complex codebases, mapping their architecture, and generating high-quality, up-to-date documentation. By combining robust code analysis with intelligent AI agents, Lorekeeper helps developers maintain clarity and insight into their projects.

## Table of Contents

*   [Project Overview](#project-overview)
*   [Table of Contents](#table-of-contents)
*   [Architecture](#architecture)
*   [Technology Stack](#technology-stack)
*   [Code Structure](#code-structure)
*   [Usage](#usage)
*   [Deployment](#deployment)
*   [Development Workflow](#development-workflow)
*   [Contributing](#contributing)

## Architecture

Lorekeeper is designed as a modular system, separating its core analytical capabilities from its consumer interfaces. The architecture is primarily divided into a high-performance Rust `core` library and multiple interfaces, including a Command-Line Interface (CLI) and a Python Foreign Function Interface (FFI).

At its heart, Lorekeeper features two primary functional engines:

1.  **Skeletonization Engine**: This component is responsible for parsing source code and stripping it down to its essential API signatures. It identifies functions, classes, structs, and other key architectural elements, providing a high-level "skeleton" view of the codebase without delving into implementation details.
2.  **Dependency Analysis Engine**: This engine builds a weighted graph of file and module relationships by analyzing imports and dependencies across the codebase. It identifies critical components, inter-module communication, and potential architectural hotspots.

Supporting these core engines is the **Repository Discovery** component, which handles file-system traversal, efficient change detection (via hashing), and context gathering across the project.

These structural insights are then leveraged by the CLI layer's **Intelligence Orchestrator**. This orchestrator coordinates specialized AI agents to perform higher-level tasks:

*   **Scout Agent**: Gathers initial architectural insights and identifies key areas of interest.
*   **Scholar Agent**: Performs in-depth architectural mapping and analysis based on the skeletonized code and dependency graph.
*   **Scribe Agent**: Generates and refines documentation, translating architectural insights into human-readable formats.

The system employs a trait-based plugin model for language-specific analysis, currently supporting Rust and Python, allowing for easy extension to new programming languages. A Python FFI layer ensures seamless integration of Lorekeeper's powerful Rust core into Python-based workflows and tools.

```mermaid
graph TD
    subgraph core [Core Library - Rust]
        A[Repository Discovery] --> B(Skeletonization Engine)
        A --> C(Dependency Analysis Engine)
        C --> C1(Language Analyzers: Rust, Python)
    end

    subgraph cli [CLI Interface]
        D[Intelligence Orchestrator] --> E(Scout Agent)
        D --> F(Scholar Agent)
        D --> G(Scribe Agent)
    end

    subgraph python [Python Interface]
        H[Python FFI Layer]
    end

    B --> D
    C --> D
    A --> D
    H -->|Binds to| B
    H -->|Binds to| C
    H -->|Binds to| A
```

## Technology Stack

Lorekeeper is built with a focus on performance, extensibility, and seamless integration with modern development workflows.

*   **Rust**: The core library is implemented in Rust, chosen for its unparalleled performance, memory safety, and robust concurrency features. This ensures that code analysis, even for large repositories, is fast and reliable. Rust's strong type system and ownership model contribute to the stability of the analytical engines.
*   **Python**: The project provides a Python FFI layer, allowing Python applications to easily consume the high-performance Rust core. This choice facilitates integration with the broader AI/ML ecosystem, where Python is dominant, enabling flexible scripting and advanced AI agent development.
*   **Tree-sitter (Inferred)**: While not explicitly stated, the `skeletonizer` and `LanguageAnalyzer` components likely leverage Tree-sitter for robust, language-agnostic parsing. This allows for accurate syntax tree generation and extraction of API signatures and import statements across different languages.
*   **AI/LLM Integration**: The `IntelligenceOrchestrator` and its agents (Scout, Scholar, Scribe) are designed to interact with Large Language Models (LLMs) to perform complex reasoning, architectural mapping, and documentation generation tasks. This allows Lorekeeper to go beyond static analysis and provide intelligent, context-aware insights.

**Design Tradeoffs:**

*   **Rust Core vs. Pure Python**: Opting for a Rust core provides significant performance benefits for computationally intensive tasks like parsing and dependency graph construction, which would be slower in pure Python. The FFI bridges this gap, offering the best of both worlds: speed where it matters and flexibility for AI integration.
*   **Trait-based Plugin Model**: The `LanguageAnalyzer` trait allows for easy extension to new programming languages without modifying the core logic of the Dependency Analysis Engine. This promotes modularity and maintainability but requires implementing the trait for each new language.
*   **Hashing for Change Detection**: Implementing file hashing in the `DiscoveryEngine` optimizes analysis by only processing changed files, significantly speeding up subsequent runs. This adds a small overhead for initial hashing but pays off in efficiency for incremental updates.
*   **AI Agent Orchestration**: The use of specialized AI agents allows for a clear separation of concerns in the intelligent analysis pipeline. This modularity makes it easier to develop, test, and improve individual agent capabilities, though it adds complexity to the orchestration layer.

## Code Structure

The Lorekeeper codebase is organized into several crates, reflecting its modular architecture:

*   **`core` crate**: Contains the fundamental analysis engines and utilities.
    *   `core/src/lib.rs`: The main entry point for the core library, re-exporting key modules.
    *   `core/src/skeletonizer.rs`: Implements the **Skeletonization Engine**. Defines `Skeleton`, `SkeletonItem`, `ItemKind`, and the `skeletonize` function to extract API signatures from source code. It uses internal `SourceLanguage` and `QueryCache` for language-specific parsing.
    *   `core/src/dependency/`: Houses the **Dependency Analysis Engine**.
        *   `core/src/dependency/types.rs`: Defines fundamental types like `RawImport` and `ImportKind`.
        *   `core/src/dependency/language.rs`: Defines the `LanguageAnalyzer` trait, which is the plugin interface for language-specific import extraction and resolution.
        *   `core/src/dependency/languages/python.rs`: Provides the `PythonAnalyzer` implementation for Python code.
        *   `core/src/dependency/languages/rust.rs`: Provides the `RustAnalyzer` implementation for Rust code.
        *   `core/src/dependency.rs`: Contains the `DependencyGraph` structure and its methods for building, querying, and analyzing file relationships, including identifying components and ranking them.
    *   `core/src/discovery.rs`: Implements the **Repository Discovery** component. Provides `DiscoveryEngine` for file system traversal, hashing (`compute_file_hashes`, `diff_file_hashes`), and gathering context (`gather_context`, `gather_compact_context`) from the repository. Manages `FileCacheEntry` and `FileDiff` for change detection.

*   **`cli` crate**: Provides the command-line interface for Lorekeeper.
    *   `cli/src/main.rs`: The main entry point for the CLI application.
    *   `cli/src/config.rs`: Defines `AppConfig` for managing application settings and command-line arguments.
    *   `cli/src/orchestrator.rs`: Contains the `IntelligenceOrchestrator`, which coordinates the AI agents (Scout, Scholar, Scribe) to perform high-level tasks like `scout_repository`, `analyze_architecture`, `generate_documentation`, and `refine_documentation`. It handles interaction with LLMs and parsing their JSON responses.

*   **`python` crate**: Implements the Python FFI layer using `pyo3`.
    *   `python/src/lib.rs`: Exposes core Rust functionalities to Python. It defines Python-friendly wrappers for Rust types (`PyItemKind`, `PySkeletonItem`, `PySkeleton`, `PyFileCacheEntry`, `PyFileDiff`, `PyGatherResult`) and functions (`skeletonize`, `compute_file_hashes`, `diff_file_hashes`, `list_project_files`, `gather_context`), making them accessible from Python scripts.

## Usage

Lorekeeper can be used both as a standalone CLI tool and as a Python library for integration into existing workflows.

### CLI Usage (Example)

```bash
# Analyze the current directory and generate documentation.
# By default, it outputs to 'README_AI.md' and uses default AI models.
lorekeeper .

# Analyze a specific directory and output to a custom file.
lorekeeper /path/to/my_project --output PROJECT_DOCS.md

# Force documentation regeneration even if no changes are detected in the codebase.
lorekeeper . --force

# Generate documentation using a custom template file.
lorekeeper . --template path/to/my_template.md

# Refine existing documentation by providing feedback.
# The document to refine is typically the default 'README_AI.md' in the target path,
# or a specific file if provided as the positional argument (e.g., `lorekeeper my_doc.md --refine ...`).
lorekeeper . --refine "Focus more on the core library's modularity and its performance benefits." --output README_ARCH_V2.md

# Override the default AI models for the Scout, Scholar, and Scribe agents.
lorekeeper . \
  --scout-model "gpt-4o" \
  --scholar-model "gpt-4o" \
  --scribe-model "gpt-4o" \
  --output CUSTOM_MODELS_DOC.md

# Inspect a previously generated architectural report (e.g., a JSON file from a debug run).
lorekeeper . --inspect path/to/architectural_report.json
```

### Python Library Usage (Example)

You can integrate Lorekeeper's core functionalities into your Python scripts:

```python
import lorekeeper
import os

# Example: Skeletonize a single file
file_content = """
def my_function(arg1: int) -> str:
    \"\"\"Docstring for my_function.\"\"\"
    return str(arg1)

class MyClass:
    def __init__(self):
        self.value = 0
"""
skeleton = lorekeeper.skeletonize("my_module.py", file_content)
print(f"Skeleton for my_module.py:\n{skeleton.to_prompt_string()}")

# Example: Gather context for a project
# Assuming 'my_project_root' exists with some files
project_root = "./my_project_root"
files_to_analyze = [
    os.path.join(project_root, "src/main.rs"),
    os.path.join(project_root, "src/utils.py"),
]
gather_result = lorekeeper.gather_context(project_root, files_to_analyze)

print("\nGathered Context:")
for skeleton in gather_result.skeletons:
    print(f"File: {skeleton.path}")
    print(skeleton.to_compact_string())

# Example: Compute file hashes for change detection
# current_hashes, new_cache = lorekeeper.compute_file_hashes(project_root, {})
# print(f"\nComputed hashes: {new_cache}")
```

## Deployment

Lorekeeper is primarily a developer tool and is deployed as follows:

*   **CLI Application**: The `cli` crate compiles into a standalone executable. Users can download pre-built binaries for their operating system or compile it from source using `cargo install`.
*   **Python Library**: The `python` crate, leveraging `pyo3`, is packaged as a Python wheel. It can be installed via `pip` from PyPI or a local build, making it available for import in any Python project.

For production environments where automated architectural analysis is part of a CI/CD pipeline, the CLI tool can be integrated as a step in the pipeline, or the Python library can be used within custom scripts.

## Development Workflow

Contributors should follow standard Rust and Python development practices.

1.  **Clone the repository**:
    ```bash
    git clone https://gitlab.com/your-username/lorekeeper.git
    cd lorekeeper
    ```

2.  **Rust Development**:
    *   Build the core and CLI: `cargo build`
    *   Run tests: `cargo test`
    *   Format code: `cargo fmt`
    *   Lint code: `cargo clippy`

3.  **Python FFI Development**:
    *   Ensure you have `maturin` installed (`pip install maturin`).
    *   Build and install the Python module in a virtual environment:
        ```bash
        python -m venv .venv
        source .venv/bin/activate
        maturin develop --release # For release build
        # or
        maturin develop # For debug build
        ```
    *   Run Python tests: `pytest` (if a Python test suite is present).

4.  **Commit Guidelines**: Follow conventional commits for clear commit history.

5.  **Branching**: Work on feature branches and submit Merge Requests to the `main` branch.

## Contributing

We welcome contributions to Lorekeeper! Whether it's reporting bugs, suggesting new features, or submitting code, your help is invaluable.

### How to Contribute

1.  **Report Issues**: If you find a bug or have a feature request, please open an issue on the GitLab issue tracker.
2.  **Fork and Clone**: Fork the repository and clone it to your local machine.
3.  **Create a Branch**: Create a new branch for your feature or bug fix (`git checkout -b feature/my-new-feature`).
4.  **Implement Changes**: Make your changes, ensuring they adhere to the existing code style and pass all tests.
5.  **Test**: Write new tests for your changes if applicable, and ensure all existing tests pass.
6.  **Commit**: Commit your changes with a clear, descriptive commit message.
7.  **Push**: Push your branch to your fork.
8.  **Merge Request**: Open a Merge Request to the `main` branch of the Lorekeeper repository.

### Potential Improvement Areas

*   **Language Support**: Extend `LanguageAnalyzer` implementations to support more programming languages (e.g., Go, Java, TypeScript, C++).
*   **AI Agent Enhancements**: Improve the intelligence and capabilities of the Scout, Scholar, and Scribe agents for more nuanced analysis and sophisticated documentation generation. This could include better context management, more complex reasoning, or integration with different LLM providers.
*   **Dependency Resolution**: Enhance language-specific dependency resolution logic to handle more complex package management scenarios and monorepos.
*   **Output Formats**: Add support for generating documentation in various formats (e.g., Markdown, AsciiDoc, HTML, Confluence Wiki Markup).
*   **Performance Optimizations**: Further optimize the core analysis engines for extremely large codebases, potentially exploring distributed analysis or more aggressive caching strategies.
*   **IDE Integration**: Explore possibilities for integrating Lorekeeper's analysis capabilities directly into popular IDEs (e.g., VS Code, IntelliJ).
*   **Configuration Flexibility**: Provide more granular configuration options for analysis depth, AI model selection, and output customization.