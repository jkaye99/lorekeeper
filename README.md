# Lorekeeper

**Lorekeeper** is an autonomous documentation engine designed to bridge the gap between evolving codebases and technical documentation. By leveraging structural code analysis and large language models (LLMs), Lorekeeper generates high-fidelity, human-readable documentation that stays in sync with your architectural intent.

---

## Table of Contents
1. [Overview](#overview)
2. [Architecture](#architecture)
3. [Technology Stack](#technology-stack)
4. [Usage & Deployment](#usage--deployment)
5. [Contributing](#contributing)

---

## Overview

In rapidly iterating environments, READMEs and architectural docs often become stale or drift from the implementation. Lorekeeper solves this by treating documentation as a **derived artifact** of the codebase. It performs a multi-stage analysis:
* **Discovery:** Maps the project structure and fingerprints the current state.
* **Structural Analysis:** Identifies critical entry points and core logic using semantic parsing.
* **Contextual Synthesis:** Compresses file content into architectural "skeletons" for the LLM.
* **Documentation Generation:** Produces professional, GFM-compliant documentation.

---

## Architecture

The Lorekeeper pipeline is designed to be deterministic where possible and intelligent where necessary.

### 1. The Pipeline
* **Discovery Engine:** Uses `tree-sitter` to perform incremental parsing. It creates an abstract skeleton of your code, focusing on function signatures and structural items rather than implementation details. This minimizes token consumption while maximizing semantic context.
* **Intelligence Orchestrator:** Manages two distinct LLM roles:
    * *The Scout:* Determines the "critical path" of the code (entry points, interfaces).
    * *The Scribe:* Synthesizes the provided context into structured technical documentation.
* **Cache Layer:** A SHA-256 fingerprinting mechanism ensures that we only re-analyze code if the project structure or contents have drifted.

### 2. Design Philosophy
We intentionally choose **Skeletonization over Full-text Injection**. By stripping function bodies and focusing on public APIs, we ensure the LLM focuses on the *contract* of the software rather than the *mechanics* of the implementation.

---

## Technology Stack

| Component | Choice | Rationale |
| :--- | :--- | :--- |
| **Language** | Rust | Memory safety, zero-cost abstractions, and robust concurrency via `tokio`. |
| **Parsing** | `tree-sitter` | Language-agnostic, incremental parsing, and highly efficient. |
| **LLM Orchestration** | `rig-core` | Provides a clean abstraction for complex multi-model prompts. |
| **Transport** | `gRPC` | Low-latency, strongly-typed communication with Gemini endpoints. |
| **Fingerprinting** | `sha2` | Fast, collision-resistant hashing for cache invalidation. |

---

## Usage & Deployment

### Prerequisites
* Rust 2024 Edition installed.
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```
* `GEMINI_API_KEY` environment variable set.

### Running Lorekeeper
You can run Lorekeeper directly from the root of any target repository:

```bash
# Basic usage
cargo run -- ./my-project --output DOCS.md

# Forced regeneration (bypassing cache)
cargo run -- --force ./my-project

# help
cargo run -- --help 
```

### Configuration
Lorekeeper uses `clap` for command-line arguments. You can tune the model behavior:

```bash
cargo run -- \
  --scout-model gemini-3.1-flash-lite-preview \
  --scribe-model gemini-3.1-flash-lite-preview \
  .
```

---

## Contributing

Lorekeeper is an early-stage project. We are looking for contributors to help improve the following areas:

* **Parser Support:** We currently support Rust and Python. We need `tree-sitter` queries for Go, TypeScript, and Java.
* **Semantic Context:** Improve the `extract_signature` logic to better handle complex trait bounds or generic constraints.
* **Output Templates:** Extend the system to support `LaTeX` or `Wiki-ready` outputs beyond standard Markdown.

### How to contribute
1. Fork the repository.
2. Ensure your changes pass `cargo fmt` and `cargo clippy`.
3. If adding a new language, ensure you add the corresponding `tree-sitter` language parser to `Cargo.toml`.
4. Submit a Merge Request.