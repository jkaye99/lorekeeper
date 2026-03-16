use anyhow::{Context, Result, anyhow};
use rig::completion::Prompt;
use rig::prelude::*;
use rig_gemini_grpc::Client;
use schemars::schema_for;
use serde::{Deserialize, Serialize};

const MAX_RETRIES: usize = 3;

#[derive(Deserialize, Serialize, schemars::JsonSchema, Debug, Clone)]
pub struct ScoutReport {
    pub critical_files: Vec<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema, Debug, Clone)]
pub struct ScholarReport {
    pub components: Vec<String>,
    pub summary: String,
}

pub struct IntelligenceOrchestrator {
    client: Client,
    scout_model: String,
    scholar_model: String,
    scribe_model: String,
}

impl IntelligenceOrchestrator {
    pub async fn new(scout_model: &str, scholar_model: &str, scribe_model: &str) -> Result<Self> {
        let api_key = std::env::var("GEMINI_API_KEY")
            .context("GEMINI_API_KEY environment variable not set")?;

        let client = Client::new(api_key)
            .await
            .map_err(|e| anyhow!("Failed to connect to Gemini gRPC: {}", e))?;

        Ok(Self {
            client,
            scout_model: scout_model.to_string(),
            scholar_model: scholar_model.to_string(),
            scribe_model: scribe_model.to_string(),
        })
    }

    pub async fn scout_repository(
        &self,
        compact_context: &str,
        dependency_ranking: &str,
    ) -> Result<ScoutReport> {
        let schema = serde_json::to_string_pretty(&schema_for!(ScoutReport))?;

        let prompt = format!(
            r#"You are a repository analysis tool.

The following is a compact structural summary of an entire codebase.
Each file is shown with its item names grouped by kind (fn, struct, enum,
impl, trait, etc.) — signatures and bodies are omitted for brevity.

You also have a dependency ranking showing which components are most imported.
High scores indicate architectural centrality — weight these heavily.

Your task is to identify the files most critical for a deep architectural
analysis. The analyst who follows you will receive full signatures for only
the files you select, so choose files whose API surfaces would reveal the
most about the system design.

Selection priority:

1. Files with high component scores in the dependency ranking
2. Application entrypoints (main.rs, cli.rs, app.py, etc.)
3. Pipeline orchestrators and workflow drivers
4. Core domain models and shared types
5. Service modules with significant public APIs
6. Configuration loaders
7. Infrastructure layers with broad dependencies

Avoid selecting:

- test files
- generated files
- migrations
- vendored dependencies
- build artifacts
- files with only trivial re-exports

For large repositories aim to select roughly 40–50 files.

Dependency Ranking:

<dependency_ranking>
{}
</dependency_ranking>

Compact File Summaries:

<compact_summaries>
{}
</compact_summaries>

Return ONLY valid JSON matching this schema:

<json_schema>
{}
</json_schema>
"#,
            dependency_ranking, compact_context, schema
        );

        self.run_json_agent(&self.scout_model, prompt).await
    }

    pub async fn analyze_architecture(
        &self,
        skeleton_context: &str,
        dependency_ranking: &str,
    ) -> Result<ScholarReport> {
        let schema = serde_json::to_string_pretty(&schema_for!(ScholarReport))?;

        let prompt = format!(
            r#"You are a software architecture analysis engine.

The following code is **skeletonized source code**.
Implementations are intentionally hidden but public APIs remain.

You also have a dependency ranking showing which of these files are most
imported by the other files in this set. Use this to ground your analysis
in actual dependency relationships rather than inference from names alone.

Your task is to infer the architectural structure of the system.

Follow this reasoning process:

STEP 1 — Identify Architectural Components

A component is a subsystem responsible for a specific capability.

Examples:

- CLI interface
- repository discovery
- parsing / analysis engine
- AI orchestration
- documentation generation
- configuration management

List the major components present.

STEP 2 — Map Files to Components

Use the dependency ranking and API structure to determine which modules
belong to each architectural component. Files with high import counts
within this set are likely shared foundations used by multiple components.

STEP 3 — Produce an Architectural Summary

Explain how the components interact and form the overall system.

Focus on:

- subsystem responsibilities
- data flow
- design patterns
- orchestration layers
- which components depend on which

Dependency Ranking:

<dependency_ranking>
{}
</dependency_ranking>

Code Skeletons:

<code_skeletons>
{}
</code_skeletons>

Return ONLY valid JSON matching this schema:

<json_schema>
{}
</json_schema>
"#,
            dependency_ranking, skeleton_context, schema
        );

        self.run_json_agent(&self.scholar_model, prompt).await
    }

    pub async fn generate_documentation(
        &self,
        architecture: &ScholarReport,
        skeleton_context: &str,
        template: Option<&str>,
    ) -> Result<String> {
        let structure = match template {
            Some(t) => format!(
                "Follow this structure defined by the user's template:\n\n{}",
                t
            ),
            None => String::from(
                r#"Follow this structure exactly:

# Project Overview

# Table of Contents

# Architecture

Explain the system design and major components.

# Technology Stack

Explain major dependencies and design tradeoffs.

# Code Structure

Describe the key modules and their responsibilities.

# Usage

Provide example commands or code usage if applicable.

# Deployment

Explain how the software is deployed or run in production.

# Development Workflow

Explain how contributors should work with the repository.

# Contributing

Include contribution guidance and potential improvement areas."#,
            ),
        };

        let prompt = format!(
            r#"Generate a professional README.md for this project.

{}

Architecture Analysis:

{}

Code Skeleton Context:

{}

Important rules:

- Implementations are intentionally hidden
- Focus on architecture and API relationships
- Produce GitLab-compatible Markdown
"#,
            structure, architecture.summary, skeleton_context
        );

        let agent = self
            .client
            .agent(&self.scribe_model)
            .preamble(
                "You are a senior software engineer writing high-quality developer documentation.",
            )
            .temperature(0.2)
            .build();

        agent
            .prompt(&prompt)
            .await
            .context("Failed to generate documentation")
    }

    pub async fn refine_documentation(
        &self,
        existing_readme: &str,
        architecture: &ScholarReport,
        skeleton_context: &str,
        feedback: &str,
        template: Option<&str>,
    ) -> Result<String> {
        let structure = match template {
            Some(t) => format!(
                "Follow this structure defined by the user's template:\n\n{}",
                t
            ),
            None => String::from(
                r#"Preserve the existing document structure unless the feedback
explicitly requests structural changes."#,
            ),
        };

        let prompt = format!(
            r#"You are refining an existing README.md based on user feedback.

User feedback:

<feedback>
{}
</feedback>

{}

Existing README (your starting point — improve it based on the feedback above):

<existing_readme>
{}
</existing_readme>

Architecture Analysis (ground truth for the project):

{}

Code Skeleton Context:

{}

Important rules:

- Apply the feedback precisely — do not change sections unrelated to the feedback
- Preserve all accurate content from the existing README
- Implementations are intentionally hidden in the skeleton context
- Produce GitLab-compatible Markdown
"#,
            feedback, structure, existing_readme, architecture.summary, skeleton_context
        );

        let agent = self
            .client
            .agent(&self.scribe_model)
            .preamble(
                "You are a senior software engineer refining high-quality developer documentation.",
            )
            .temperature(0.2)
            .build();

        agent
            .prompt(&prompt)
            .await
            .context("Failed to refine documentation")
    }

    async fn run_json_agent<T>(&self, model: &str, initial_prompt: String) -> Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        let agent = self.client.agent(model).temperature(0.1).build();

        let mut current_prompt = initial_prompt;

        for attempt in 1..=MAX_RETRIES {
            let raw = agent.prompt(&current_prompt).await?;

            match Self::parse_json::<T>(&raw) {
                Ok(parsed) => return Ok(parsed),
                Err(e) => {
                    if attempt == MAX_RETRIES {
                        return Err(anyhow!(
                            "Model failed to return valid JSON after {} attempts. Last error: {}",
                            MAX_RETRIES,
                            e
                        ));
                    }

                    current_prompt = format!(
                        "{}\n\n[SYSTEM]: Your previous response failed to parse as valid JSON. \
                        Please correct the formatting and ensure your output exactly matches \
                        the provided JSON schema. Error details: {}",
                        current_prompt, e
                    );
                }
            }
        }

        unreachable!()
    }

    fn parse_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
        let json = Self::extract_json(text)
            .ok_or_else(|| anyhow!("No JSON object found in model response"))?;

        serde_json::from_str(&json).map_err(|e| {
            anyhow!(
                "Failed to parse JSON from model response.\nError: {}\nRaw:\n{}",
                e,
                text
            )
        })
    }

    fn extract_json(text: &str) -> Option<String> {
        let start = text.find('{')?;
        let end = text.rfind('}')?;
        Some(text[start..=end].to_string())
    }
}
