# Lorekeeper

Lorekeeper is an advanced architectural analysis and documentation system designed to understand and articulate the structure of complex codebases. By leveraging the power of Large Language Models (LLMs) and a high-performance Rust core, Lorekeeper automates the process of extracting architectural insights, identifying key components, and generating comprehensive documentation, including READMEs. It aims to provide developers with an intelligent assistant for maintaining clarity and consistency in their projects' architectural understanding.

# Table of Contents

- [Project Overview](#project-overview)
- [Table of Contents](#table-of-contents)
- [Architecture](#architecture)
- [Technology Stack](#technology-stack)
- [Code Structure](#code-structure)
- [Usage](#usage)
  - [Command Line Interface (CLI)](#command-line-interface-cli)
  - [Python Bindings](#python-bindings)
- [Deployment](#deployment)
- [Development Workflow](#development-workflow)
- [Contributing](#contributing)

# Architecture

Lorekeeper's architecture is built around a robust Rust core that provides foundational analysis capabilities, complemented by an intelligent LLM orchestration layer.

The system comprises three main pillars in its Rust core:

1.  **Discovery Engine:** Responsible for file system interaction, managing codebase snapshots, and efficiently identifying changes. It computes file hashes, builds directory trees, and gathers various forms of context (e.g., compact or full code skeletons) from specified files.
2.  **Dependency Analysis Subsystem:** Constructs a comprehensive cross-file relationship graph. This subsystem utilizes language-specific analyzers (currently supporting Rust and Python) to extract raw imports and resolve them into concrete file dependencies. It can then provide insights like file in/out degrees, most imported files, and strongly connected components.
3.  **Skeletonizer:** Extracts high-level API signatures and structural outlines from source code, stripping away implementation details. This process generates "code skeletons" that represent the architectural essence of files, providing crucial context for LLMs without exposing full code.

These core components feed their analytical output—such as dependency rankings and code skeletons—into the **Intelligence Orchestrator**. The Orchestrator manages a sophisticated, multi-stage AI workflow:

*   **Scout:** An initial LLM stage that surveys the codebase context to identify key areas or potential architectural patterns.
*   **Scholar:** A deeper analysis stage where LLMs interpret the provided skeletons and dependency graphs to articulate the system's architecture.
*   **Scribe:** The final stage where LLMs generate human-readable documentation, such as READMEs, based on the architectural insights.

The Orchestrator interacts with LLMs through a flexible **Pluggable LLM Abstraction Layer**. This layer provides a unified interface for various LLM providers, supporting both cloud-based services (e.g., Gemini) and local models (e.g., Ollama), allowing for easy integration and interchangeability of AI backends.

Finally, Lorekeeper exposes its powerful capabilities through two primary interfaces: a **Command Line Interface (CLI)** for direct user interaction and automation, and **Native Python Bindings** for seamless integration into existing Python-based development workflows, scripting, and data science environments.

```mermaid
graph TD
    A[Codebase Files] --> B{Discovery Engine};
    B --> C[File Hashes & Context];
    B --> D{Dependency Analysis};
    D --> E[Dependency Graph & Rankings];
    B --> F{Skeletonizer};
    F --> G[Code Skeletons];

    C & E & G --> H[Intelligence Orchestrator];
    H --> I{LLM Abstraction Layer};
    I --> J[LLM Providers (e.g., Gemini, Ollama)];

    H --> K[CLI];
    H --> L[Python Bindings];
    K & L --> M[Architectural Reports & Documentation];

    subgraph Rust Core
        B
        D
        F
    end

    subgraph AI Workflow
        H
        I
        J
    end

    subgraph Interfaces
        K
        L
    end
```

# Technology Stack

Lorekeeper is built with a focus on performance, flexibility, and ease of integration.

*   **Rust:** The core of Lorekeeper is implemented in Rust, chosen for its unparalleled performance, memory safety, and concurrency features. This allows for efficient processing of large codebases and complex dependency graphs.
*   **Tree-sitter:** The `Skeletonizer` and `LanguageAnalyzer` components, particularly their use of `QueryCache` and `node_kind` analysis, strongly imply the use of a robust parsing library like Tree-sitter for language-agnostic syntax tree generation and querying. This enables accurate extraction of API signatures and import statements across different programming languages.
*   **PyO3:** The native Python bindings are facilitated by PyO3, a Rust library for creating Python modules. This enables seamless interoperability, allowing Python users to leverage Lorekeeper's high-performance Rust core directly.
*   **LLM Providers:** The system is designed with a pluggable LLM abstraction layer, currently supporting:
    *   **Google Gemini (via gRPC):** For high-performance, scalable cloud-based LLM interactions.
    *   **Ollama:** For local, self-hosted LLM inference, offering privacy and cost-effectiveness.
*   **Asynchronous Programming:** Extensive use of Rust's `async`/`await` for efficient handling of I/O-bound operations, particularly LLM API calls and file system interactions.

**Design Tradeoffs:**

*   **Rust Core for Performance:** The decision to build the core in Rust prioritizes speed and resource efficiency, which is critical for analyzing large codebases. This comes with a higher initial development complexity compared to a pure Python solution.
*   **Pluggable LLM Abstraction:** This design ensures flexibility, allowing users to choose their preferred LLM provider based on cost, performance, privacy, or specific model capabilities. It abstracts away provider-specific API details, simplifying the orchestration logic.
*   **Native Python Bindings:** Providing Python bindings makes Lorekeeper accessible to a broader audience, especially those in data science, machine learning, and automation scripting, without sacrificing the performance benefits of the Rust core.
*   **Skeletonization vs. Full Code Analysis:** The `Skeletonizer` focuses on extracting API signatures rather than full code. This reduces the token count for LLMs, making interactions faster and cheaper, while still providing sufficient architectural context. The tradeoff is that LLMs don't see the full implementation details, which is intentional for architectural analysis but might limit certain types of deep code understanding.

# Code Structure

The Lorekeeper project is organized into several crates and modules, reflecting its core functionalities and interfaces.

*   **`core/`**: Contains the fundamental Rust logic for codebase analysis.
    *   **`core/src/discovery.rs`**: Implements the `DiscoveryEngine` for file system scanning, hashing, and gathering various forms of code context (e.g., `GatherResult`, `FileDiff`).
    *   **`core/src/dependency/`**: Manages dependency analysis.
        *   **`core/src/dependency/types.rs`**: Defines core types like `RawImport` and `ImportKind`.
        *   **`core/src/dependency/language.rs`**: Defines the `LanguageAnalyzer` trait, which language-specific analyzers must implement to extract and resolve imports.
        *   **`core/src/dependency/languages/`**: Contains concrete implementations of `LanguageAnalyzer` for different languages.
            *   **`core/src/dependency/languages/rust.rs`**: Rust-specific import extraction and resolution.
            *   **`core/src/dependency/languages/python.rs`**: Python-specific import extraction and resolution.
        *   **`core/src/dependency.rs`**: Implements the `DependencyGraph` structure and its methods for building and querying the codebase's dependency relationships (`in_degree`, `out_degree`, `most_imported`, `ranked_components`).
    *   **`core/src/skeletonizer.rs`**: Provides the `skeletonize` function and related structures (`Skeleton`, `SkeletonItem`) for extracting API signatures and structural outlines from source files.
    *   **`core/src/lib.rs`**: Re-exports key components from `discovery`, `dependency`, and `skeletonizer` for external use.

*   **`cli/`**: Houses the command-line interface application.
    *   **`cli/src/main.rs`**: The main entry point for the CLI application, handling argument parsing and orchestrating the workflow.
    *   **`cli/src/config.rs`**: Defines the `AppConfig` structure for application-wide settings.
    *   **`cli/src/orchestrator.rs`**: Contains the `IntelligenceOrchestrator`, which manages the multi-stage LLM workflow (Scout, Scholar, Scribe) and interacts with the LLM runtime.
    *   **`cli/src/llm/`**: The LLM abstraction layer and provider implementations.
        *   **`cli/src/llm/provider.rs`**: Defines the `LlmProvider` trait and `LlmRequest` for generic LLM interaction.
        *   **`cli/src/llm/runtime.rs`**: The `LlmRuntime` manages the active LLM provider and model configuration.
        *   **`cli/src/llm/registry.rs`**: A `ProviderRegistry` for dynamically registering and retrieving LLM providers.
        *   **`cli/src/llm/providers.rs`**: Registers all available LLM providers.
        *   **`cli/src/llm/providers/gemini_grpc.rs`**: Implements `LlmProvider` for Google Gemini via gRPC.
        *   **`cli/src/llm/providers/ollama.rs`**: Implements `LlmProvider` for Ollama.

*   **`python/`**: Contains the Python bindings for the Rust core.
    *   **`python/src/lib.rs`**: Uses PyO3 to expose Rust types and functions (e.g., `PySkeleton`, `PyDependencyGraph`, `skeletonize`, `build_dependency_graph`) to Python.
    *   **`python/example.py`**: Provides example usage of the Python bindings, demonstrating how to interact with Lorekeeper's core functionalities from Python.

# Usage

Lorekeeper can be used via its command-line interface or integrated into Python projects using its native bindings.

## Command Line Interface (CLI)

The Lorekeeper CLI provides a powerful interface for analyzing codebases and generating documentation.

**Basic Usage:**

```bash
# Analyze the current directory and generate documentation.
# By default, it outputs to 'README_AI.md'.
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

# Override the default LLM provider (default is 'gemini-grpc').
lorekeeper . --provider ollama

# Override the default AI models for the Scout, Scholar, and Scribe agents.
lorekeeper . \
  --scout-model "gpt-4o" \
  --scholar-model "gpt-4o" \
  --scribe-model "gpt-4o" \
  --output CUSTOM_MODELS_DOC.md

# Inspect a previously generated architectural report (e.g., a JSON file from a debug run).
lorekeeper . --inspect path/to/architectural_report.json
```

**Available Flags:**

*   `<PATH>` (positional, default: current directory `.`): The path to the codebase to analyze.
*   `-o`, `--output <FILE_PATH>` (default: `README_AI.md`): Specifies the output file path for the generated documentation.
*   `-f`, `--force`: Forces documentation regeneration, even if no changes are detected in the codebase.
*   `--template <FILE_PATH>`: Provides a path to a custom Markdown template file to use for documentation generation.
*   `--refine <FEEDBACK_STRING>`: Provides natural language feedback to refine existing documentation.
*   `--provider <PROVIDER_NAME>` (default: `gemini-grpc`): Specifies the LLM provider to use (e.g., `gemini-grpc`, `ollama`).
*   `--scout-model <MODEL_NAME>`: Overrides the default LLM model used by the Scout agent.
*   `--scholar-model <MODEL_NAME>`: Overrides the default LLM model used by the Scholar agent.
*   `--scribe-model <MODEL_NAME>`: Overrides the default LLM model used by the Scribe agent.
*   `--inspect <FILE_PATH>`: Specifies a path to a previously generated architectural report (e.g., JSON) to inspect.

## Python Bindings

The Python bindings allow you to integrate Lorekeeper's powerful analysis capabilities directly into your Python scripts and applications.

First, ensure the Python package is installed (typically from a built wheel or by installing from source).

```python
import lorekeeper

# Example: Build a dependency graph for a project
project_root = "./my_project"
files_to_analyze = ["src/main.rs", "src/utils.rs", "src/models.rs"] # Or discover them

print(f"Building dependency graph for {project_root}...")
dependency_graph = lorekeeper.build_dependency_graph(project_root, files_to_analyze)

print("\nMost imported files:")
for file, count in dependency_graph.most_imported(5):
    print(f"- {file}: {count} imports")

print(f"\nDependencies of src/main.rs: {dependency_graph.dependencies_of('src/main.rs')}")
print(f"Dependents of src/utils.rs: {dependency_graph.dependents_of('src/utils.rs')}")

# Example: Skeletonize a file
file_path = "src/models.rs"
file_content = """
// src/models.rs
pub struct User {
    id: u32,
    name: String,
}

impl User {
    pub fn new(id: u32, name: String) -> Self {
        User { id, name }
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }
}
"""
skeleton = lorekeeper.skeletonize(file_path, file_content)
print(f"\nSkeleton for {file_path}:\n{skeleton.to_prompt_string()}")

# Example: Using the Discovery Engine
root = "./my_project"
files = ["src/main.rs", "src/lib.rs"]
gather_result = lorekeeper.gather_context(root, files)
print(f"\nGathered context for {len(gather_result.skeletons)} skeletons.")
```

For more detailed examples, refer to `python/example.py`.

# Deployment

Lorekeeper is primarily designed to be run as a local tool or integrated as a library within development environments.

*   **Local Execution (CLI):** The `lorekeeper` CLI tool can be compiled and run directly on a developer's machine. This is the most common deployment model for architectural analysis.
*   **Python Library Integration:** The `lorekeeper` Python package can be installed into any Python environment, allowing its functionalities to be embedded into CI/CD pipelines, custom scripts, or larger development tools.
*   **LLM Provider Configuration:**
    *   **Cloud LLMs (e.g., Gemini):** Requires appropriate API keys and network access to the respective cloud services. These keys are typically configured via environment variables (e.g., `GOOGLE_API_KEY`) or a configuration file.
    *   **Local LLMs (e.g., Ollama):** Requires an Ollama server to be running locally or accessible on the network. The `LOREKEEPER_OLLAMA_HOST` environment variable can be used to specify the Ollama server address.

There is no specific server-side deployment for Lorekeeper itself, as its core function is client-side analysis. However, it can be part of a larger CI/CD pipeline that triggers analysis and documentation generation on code changes.

# Development Workflow

Lorekeeper follows standard Rust and Python development practices.

1.  **Clone the Repository:**
    ```bash
    git clone https://gitlab.com/your-org/lorekeeper.git
    cd lorekeeper
    ```

2.  **Rust Development:**
    *   The core logic resides in the `core/` crate, and the CLI in the `cli/` crate.
    *   Build the project: `cargo build`
    *   Run tests: `cargo test`
    *   Run the CLI: `cargo run --bin lorekeeper -- [args]`
    *   Format code: `cargo fmt`
    *   Lint code: `cargo clippy`

3.  **Python Bindings Development:**
    *   The Python bindings are in `python/src/lib.rs`.
    *   To build the Python wheel:
        ```bash
        cd python
        maturin develop # For development mode, installs directly into current env
        # OR
        maturin build --release # To build a release wheel
        ```
    *   After building, you can import `lorekeeper` in your Python environment.
    *   Run Python examples: `python python/example.py`

4.  **LLM Integration:**
    *   When adding new LLM providers or modifying existing ones, ensure thorough testing of API interactions and response parsing.
    *   Consider mocking LLM responses for unit tests to avoid external API calls during development.

5.  **Contribution Flow:**
    *   Fork the repository.
    *   Create a new branch for your feature or bug fix.
    *   Implement your changes, including tests.
    *   Ensure all tests pass and code is formatted/linted.
    *   Commit your changes with clear, descriptive messages.
    *   Push your branch and open a Merge Request.

# Contributing

We welcome contributions to Lorekeeper! Whether it's bug reports, feature requests, or code contributions, your input is valuable.

**How to Contribute:**

1.  **Reporting Bugs:** If you find a bug, please open an issue on the GitLab issue tracker, providing a clear description, steps to reproduce, and expected behavior.
2.  **Feature Requests:** For new features or enhancements, open an issue to discuss your ideas. This helps ensure alignment with the project's vision.
3.  **Code Contributions:**
    *   Fork the repository and create a new branch for your changes.
    *   Follow the [Development Workflow](#development-workflow) guidelines.
    *   Ensure your code adheres to the existing style and passes all tests.
    *   Submit a Merge Request to the `main` branch. Provide a detailed description of your changes.

**Potential Improvement Areas:**

*   **New Language Analyzers:** Extend the `dependency` and `skeletonizer` modules to support more programming languages (e.g., Go, Java, TypeScript, C++).
*   **Advanced AI Workflows:** Develop more sophisticated multi-stage LLM prompts and orchestration logic for deeper architectural insights, security analysis, or performance bottleneck identification.
*   **More LLM Providers:** Integrate additional LLM APIs (e.g., OpenAI, Anthropic, Azure OpenAI) into the `cli/src/llm/providers` module.
*   **Interactive UI:** Explore building a web-based or desktop UI to visualize dependency graphs, code skeletons, and generated documentation.
*   **Caching and Incremental Analysis:** Enhance the `DiscoveryEngine` to more intelligently cache analysis results and perform incremental updates for faster processing of large, frequently changing codebases.
*   **Configuration Management:** Improve the flexibility and robustness of configuration loading for LLM models and project settings.
*   **Documentation Refinement:** Enhance the quality and detail of the generated documentation, potentially by allowing custom templates or more granular control over output.