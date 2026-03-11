# Lorekeeper

![Lorekeeper Logo](https://raw.githubusercontent.com/username/repository/main/assets/lorekeeper_logo.svg) <!-- Replace with actual logo URL -->

**Autonomous documentation engine for evolving codebases.**

Lorekeeper is a powerful Rust-based command-line tool designed to automatically generate high-quality, professional `README.md` files for your projects. Leveraging advanced AI models and sophisticated code analysis techniques, Lorekeeper understands the structure and core logic of a codebase, then synthesizes this understanding into comprehensive documentation tailored for both developers and project managers.

It acts as an intelligent "scribe" for your projects, ensuring your documentation remains current and insightful, even as your codebase evolves.

## Table of Contents

*   [1. Overview](#1-overview)
*   [2. Technology Stack](#2-technology-stack)
*   [3. Architecture and Design Philosophy](#3-architecture-and-design-philosophy)
    *   [3.1. Core Pipeline](#31-core-pipeline)
    *   [3.2. Modular Design](#32-modular-design)
    *   [3.3. The Power of Skeletonization](#33-the-power-of-skeletonization)
*   [4. Getting Started](#4-getting-started)
    *   [4.1. Prerequisites](#41-prerequisites)
    *   [4.2. Installation](#42-installation)
    *   [4.3. API Key Configuration](#43-api-key-configuration)
*   [5. Usage](#5-usage)
    *   [5.1. Command-Line Options](#51-command-line-options)
    *   [5.2. Examples](#52-examples)
*   [6. Contributing](#6-contributing)
    *   [6.1. Reporting Issues](#61-reporting-issues)
    *   [6.2. Development Setup](#62-development-setup)
    *   [6.3. Areas for Improvement](#63-areas-for-improvement)
*   [7. License](#7-license)

## 1. Overview

In the fast-paced world of software development, documentation often falls behind code changes, leading to outdated or missing information that hinders onboarding and collaboration. Lorekeeper addresses this challenge head-on by providing an automated solution to keep your project's `README.md` up-to-date and comprehensive.

By combining an intelligent "Scout" AI for structural analysis and a "Scribe" AI for narrative generation, Lorekeeper identifies critical components of your project, extracts relevant context, and drafts a human-quality document. This process is optimized for efficiency and accuracy, ensuring the generated `README` is technically precise, architecturally sound, and easy to understand.

## 2. Technology Stack

Lorekeeper is built with a carefully selected set of modern technologies, chosen for their performance, reliability, and suitability for the task of autonomous code analysis and documentation.

*   **Rust**: The core language of Lorekeeper.
    *   **Why**: Chosen for its unparalleled performance, memory safety guarantees, and robust concurrency model. Rust enables Lorekeeper to process large codebases efficiently and reliably, making it an ideal choice for a system-level tool. Its strong type system and modern tooling also contribute to a stable and maintainable codebase.
*   **Clap**: For command-line argument parsing.
    *   **Why**: Provides a declarative, ergonomic, and powerful way to define and parse CLI arguments, ensuring a user-friendly experience for configuring Lorekeeper's behavior.
*   **Anyhow**: Simplifies error handling.
    *   **Why**: Offers a straightforward approach to propagating and adding context to errors throughout the application, crucial for debugging and understanding failures in complex asynchronous operations.
*   **Tokio**: The asynchronous runtime.
    *   **Why**: Essential for handling I/O-bound tasks, particularly network requests to AI models via gRPC. Tokio enables efficient, non-blocking operations, ensuring Lorekeeper remains responsive.
*   **Rig-Gemini-gRPC**: Google Gemini AI client.
    *   **Why**: This library facilitates efficient communication with Google's Gemini models over gRPC. It's the backbone for Lorekeeper's AI capabilities, enabling the "Scout" and "Scribe" to perform their respective analysis and generation tasks.
*   **Tree-sitter** (with `tree-sitter-rust` and `tree-sitter-python`): For language-aware code parsing.
    *   **Why**: A crucial component for "skeletonizing" code. Tree-sitter provides a universal parsing framework that understands the syntactic structure of various programming languages. This allows Lorekeeper to accurately extract function signatures, struct definitions, and other architectural elements without relying on fragile regex or simple line parsing.
*   **Ignore**: For efficient file system traversal and `.gitignore` integration.
    *   **Why**: Ensures that Lorekeeper respects project-specific exclusion rules (e.g., `target/`, `node_modules/`, hidden files), improving performance and focusing analysis only on relevant source code.
*   **Sha2 / Hex**: For cryptographic hashing.
    *   **Why**: Used to compute a unique "fingerprint" of the codebase. This allows Lorekeeper to detect changes and leverage its caching mechanism, avoiding redundant and costly AI analysis when the project remains unchanged.
*   **Serde / Serde_json**: For data serialization and deserialization.
    *   **Why**: Handles the structured data interchange for AI model responses (which are expected in JSON) and for managing Lorekeeper's internal cache state.
*   **Dotenvy**: For loading environment variables.
    *   **Why**: Enables secure configuration by loading sensitive information, such as AI API keys, from `.env` files, keeping them out of source control.
*   **Rustls**: For TLS security.
    *   **Why**: Provides a modern, secure, and performant TLS implementation, essential for encrypted communication with external services like AI model APIs.

## 3. Architecture and Design Philosophy

Lorekeeper is designed as a multi-stage pipeline, mimicking a human's approach to understanding and documenting a complex system. Its core philosophy revolves around efficiency, accuracy, and the judicious use of AI to perform specific, well-defined tasks.

### 3.1. Core Pipeline

The process begins with configuration and proceeds through several intelligent stages:

```mermaid
graph TD
    A[Start: Lorekeeper CLI] --> B{Configuration (config.rs)};
    B --> C{Detect Changes? (Cache / Fingerprint)};
    C -- No Changes --> D[Exit: No Changes Detected];
    C -- Changes / Force --> E[Discovery (DiscoveryEngine)];
    E -- File Tree & Count --> F[Structural Analysis (Scout AI)];
    F -- AnalysisReport (Critical Files, Summary) --> G[Context Gathering (DiscoveryEngine)];
    G -- Skeletonized Code --> H[Documentation Generation (Scribe AI)];
    H -- README.md --> I[Write Output File];
    I --> J[Update Cache];
    J --> K[End: README Generated];

    subgraph "Core Components (lib.rs)"
        E
        F
        G
        H
    end

    subgraph "Application Entry (main.rs)"
        A
        B
        C
        D
        I
        J
        K
    end
```

1.  **Configuration (`src/config.rs`)**:
    *   The application starts by parsing command-line arguments using `clap`. This defines the project path, output file, AI models to use, and whether to force regeneration.
2.  **Fingerprinting & Caching (`DiscoveryEngine::compute_fingerprint`)**:
    *   Lorekeeper computes a SHA256 hash (fingerprint) of all relevant files in the target project.
    *   **Design Philosophy**: This is a crucial optimization. If a `.lorekeeper_cache.json` file exists with the same project fingerprint and the output `README_AI.md` is valid (not empty), Lorekeeper can exit early, saving significant time and AI model costs. This ensures idempotency and efficiency for stable codebases.
3.  **Project Discovery (`DiscoveryEngine::build_directory_tree`)**:
    *   If changes are detected or `force` is enabled, Lorekeeper traverses the project directory (respecting `.gitignore` rules via `ignore`).
    *   It builds a clean, relative list of all source files, forming a "directory tree" string.
    *   **Design Philosophy**: The "tree" is a simple, flat list of relative paths. This structured input is ideal for the Scout AI to quickly grasp the project's layout without needing to read file contents yet.
4.  **Structural Analysis (Scout AI - `IntelligenceOrchestrator::run_structural_analysis`)**:
    *   The "Scout" AI model (`scout_model`) receives the directory tree.
    *   Its task is to identify the `critical_files` that are most foundational to understanding the architecture and functionality, and to provide a high-level `summary` of the project.
    *   **Design Philosophy**: The Scout's prompt strictly enforces JSON output (`AnalysisReport`). This ensures a structured and parseable response, preventing conversational filler and allowing Lorekeeper to programmatically use its output. The Scout focuses on architectural significance, not implementation details, keeping this initial AI interaction lean.
5.  **Context Gathering (`DiscoveryEngine::gather_context` & `ParserEngine::skeletonize`)**:
    *   Lorekeeper reads the contents of the `critical_files` identified by the Scout.
    *   Crucially, for each file, `ParserEngine::skeletonize` uses **Tree-sitter** to parse the code and extract only the public API signatures (e.g., function definitions, struct/class declarations). The actual implementation bodies are omitted.
    *   **Design Philosophy**: This "skeletonization" is a cornerstone of Lorekeeper's design:
        *   **Token Efficiency**: Dramatically reduces the amount of text sent to the Scribe AI, lowering cost and speeding up processing.
        *   **Focus**: Guides the Scribe AI to concentrate on the project's public interfaces and architectural design, rather than getting lost in specific implementation details.
        *   **Privacy & Security**: Prevents sensitive or proprietary full code implementations from being transmitted to external AI services.
6.  **Documentation Generation (Scribe AI - `IntelligenceOrchestrator::generate_documentation`)**:
    *   The "Scribe" AI model (`scribe_model`) receives the skeletonized source context and the high-level summary from the Scout.
    *   It is instructed to act as a "Staff Software Engineer and master technical writer," generating a professional `README.md` compliant with GitLab Flavored Markdown (GFM).
    *   **Design Philosophy**: The Scribe's prompt is highly detailed, specifying the desired tone, format (GFM, ToC), and required sections (Tech Stack, Architecture, Usage, etc.). This careful prompt engineering ensures the output meets high standards for technical accuracy and documentation quality.
7.  **Output & Cache Update**:
    *   The generated `README.md` is written to the specified output file.
    *   The cache is updated with the new project fingerprint and the `AnalysisReport` for future runs.

### 3.2. Modular Design

The project structure emphasizes modularity and separation of concerns:

*   `src/main.rs`: Serves as the application's entry point, orchestrating the entire pipeline. It handles CLI parsing, error management, and file I/O.
*   `src/lib.rs`: Contains the core logic components, including `DiscoveryEngine` for file system interactions, `IntelligenceOrchestrator` for AI model interactions, and `ParserEngine` for code skeletonization. Data structures like `AnalysisReport` and `CacheEntry` are also defined here. This design promotes reusability and maintainability.
*   `src/config.rs`: Centralizes the application's configuration settings, making it easy to understand and modify command-line arguments and their default values.

### 3.3. The Power of Skeletonization

The `ParserEngine::skeletonize` function is a critical innovation in Lorekeeper. By using Tree-sitter, it can accurately extract the "essence" of a file's structure.

Consider the following Rust example:

```rust
// Full implementation in a file
pub fn some_public_function(arg1: &str, arg2: u32) -> Result<String> {
    // ... complex logic ...
    Ok("result".to_string())
}

struct InternalHelper {
    // ... fields ...
}

impl InternalHelper {
    fn process_data(&self, data: &[u8]) -> Vec<u8> {
        // ... more complex logic ...
        data.to_vec()
    }
}
```

Lorekeeper's `ParserEngine::skeletonize` would transform this into:

```rust
// [SKETCH] Architechtural skeleton of src/my_module.rs (Implementation hidden)
pub fn some_public_function(arg1: &str, arg2: u32) -> Result<String> { ... }
struct InternalHelper { ... }
impl InternalHelper { ... }
```

Similarly, for Python:

```python
# Full implementation in a file
class MyAPIHandler:
    def __init__(self, config):
        self.config = config
    
    def handle_request(self, request: dict) -> dict:
        # ... logic ...
        return {"status": "ok"}

def _internal_utility(data):
    # ... more logic ...
    return data * 2
```

Would become:

```python
# [SKETCH] Architechtural skeleton of my_script.py (Implementation hidden)
class MyAPIHandler: ...
def _internal_utility(data): ...
```

This ensures the AI receives a high-level, yet precise, architectural view without being bogged down by or having access to sensitive implementation details.

## 4. Getting Started

Follow these steps to set up and run Lorekeeper on your machine.

### 4.1. Prerequisites

*   **Rust and Cargo**: Ensure you have Rust installed. If not, follow the instructions on [rustup.rs](https://rustup.rs/).
*   **GitLab Account (Optional)**: While Lorekeeper outputs GFM, it doesn't strictly require a GitLab account.
*   **Google Cloud Account & Gemini API Key**: Lorekeeper relies on Google Gemini models. You will need an API key.
    *   Visit the [Google AI Studio](https://aistudio.google.com/) or Google Cloud console to generate one.

### 4.2. Installation

You can build Lorekeeper directly from source:

1.  **Clone the repository**:
    ```bash
    git clone https://gitlab.com/your-username/lorekeeper.git
    cd lorekeeper
    ```
2.  **Build the project**:
    ```bash
    cargo build --release
    ```
    This will create an executable in `target/release/lorekeeper`. You may want to add this path to your system's `PATH` environment variable or copy the executable to a directory already in your `PATH` (e.g., `/usr/local/bin`).

### 4.3. API Key Configuration

Lorekeeper requires your Google Gemini API key to interact with the AI models. It expects this key to be set in the `GEMINI_API_KEY` environment variable.

You can set it temporarily in your terminal:

```bash
export GEMINI_API_KEY="YOUR_GEMINI_API_KEY_HERE"
lorekeeper
```

For a more permanent solution, create a `.env` file in the directory where you run Lorekeeper, or in your shell's profile (e.g., `~/.bashrc`, `~/.zshrc`):

```dotenv
# .env file
GEMINI_API_KEY="YOUR_GEMINI_API_KEY_HERE"
```

Lorekeeper will automatically load the `.env` file using `dotenvy`.

## 5. Usage

Lorekeeper is a command-line tool. Navigate to the root of your project and run `lorekeeper` with desired options.

### 5.1. Command-Line Options

```bash
lorekeeper --help
```

```
lorekeeper 0.1.0
Autonomous documentation engine for evolving codebases

Usage: lorekeeper [OPTIONS] [PATH]

Arguments:
  [PATH]  [default: .]

Options:
  -o, --output <OUTPUT>
          [default: README_AI.md]
  -f, --force
          Bypass cache
      --scout-model <SCOUT_MODEL>
          [default: gemini-3.1-flash-lite-preview]
      --scribe-model <SCRIBE_MODEL>
          [default: gemini-2.5-flash]
  -h, --help
          Print help (see a summary with '-h')
  -V, --version
          Print version
```

### 5.2. Examples

1.  **Generate a README for the current directory using default settings**:
    ```bash
    lorekeeper
    ```
    This will generate `README_AI.md` in the current directory, using `gemini-3.1-flash-lite-preview` for scouting and `gemini-2.5-flash` for scribing.

2.  **Generate a README for a specific project path**:
    ```bash
    lorekeeper --path /path/to/my/awesome-project
    ```

3.  **Specify a custom output filename**:
    ```bash
    lorekeeper --output MY_PROJECT_DOCS.md
    ```

4.  **Force regeneration, bypassing the cache**:
    ```bash
    lorekeeper --force
    ```
    Useful if you believe the cache is stale or if you want to experiment with different AI models.

5.  **Use different AI models for scouting and scribing**:
    ```bash
    lorekeeper --scout-model gemini-1.5-flash --scribe-model gemini-1.5-pro
    ```
    You might use a faster, cheaper model for scouting and a more capable, potentially more expensive model for the final documentation generation. Refer to Google Gemini model documentation for available models and pricing.

## 6. Contributing

Lorekeeper is an evolving project, and contributions are highly welcome! Whether it's bug reports, feature suggestions, or direct code contributions, your input helps make Lorekeeper better.

### 6.1. Reporting Issues

Please use the GitLab issue tracker to report any bugs, unexpected behavior, or feature requests. When reporting bugs, please include:

*   A clear and concise description of the issue.
*   Steps to reproduce the behavior.
*   Your operating system and Rust version.
*   Any relevant output or error messages.

### 6.2. Development Setup

1.  **Fork and Clone**: Fork the Lorekeeper repository on GitLab and clone your fork.
2.  **Install Rust**: Ensure you have Rust and Cargo installed (see [Prerequisites](#41-prerequisites)).
3.  **Run Tests**: Verify your setup by running the tests:
    ```bash
    cargo test
    ```
4.  **Code Style**: Adhere to Rust's standard formatting by running `cargo fmt`.
5.  **Linting**: Check for common issues with `cargo clippy`.

### 6.3. Areas for Improvement

Lorekeeper is a functional tool, but there are many avenues for further development and enhancement:

*   **Expanded Language Support for Skeletonization**: Currently, `ParserEngine` supports Rust and Python. Adding Tree-sitter grammars for more languages (e.g., Go, Java, JavaScript/TypeScript, C#, C++) would significantly broaden Lorekeeper's applicability.
*   **Richer Context Gathering**: Beyond skeletonization, exploring methods to provide the Scribe AI with even deeper, yet still token-efficient, context. This could include dependency graphs, module-level summaries, or focused extracts for very complex functions.
*   **Advanced Caching Strategies**: The current caching is project-wide. Implementing more granular caching (e.g., per-file, per-module) could reduce AI calls even further when only small parts of a large codebase change.
*   **Customizable Output Templates**: Allowing users to define their own `README` structure or stylistic preferences through configurable templates would enhance flexibility.
*   **CI/CD Integration**: Developing tooling or guidance for integrating Lorekeeper into continuous integration/continuous deployment pipelines to automatically update documentation on code pushes.
*   **Refined AI Prompts**: Continuous iteration and experimentation with prompt engineering for both Scout and Scribe models to improve the quality, accuracy, and nuance of the generated documentation.
*   **Robust AI Response Handling**: Implementing more sophisticated parsing and error recovery for AI model responses, including retries for malformed JSON or more specific guidance for unexpected outputs.
*   **Performance Optimizations**: Further optimizing file traversal, Tree-sitter parsing, and AI interaction for larger codebases.
