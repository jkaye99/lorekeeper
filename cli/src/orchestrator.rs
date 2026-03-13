use anyhow::{Context, Result, anyhow};
use rig::completion::Prompt;
use rig::prelude::*;
use rig_gemini_grpc::Client;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, schemars::JsonSchema, Debug, Clone)]
pub struct AnalysisReport {
    pub critical_files: Vec<String>,
    pub summary: String,
}

pub struct IntelligenceOrchestrator {
    client: Client,
    scout_model: String,
    scribe_model: String,
}

impl IntelligenceOrchestrator {
    pub async fn new(scout_model: &str, scribe_model: &str) -> Result<Self> {
        let api_key = std::env::var("GEMINI_API_KEY")
            .context("GEMINI_API_KEY environment variable not set")?;

        let client = Client::new(api_key)
            .await
            .map_err(|e| anyhow!("Failed to connect to Gemini gRPC: {}", e))?;

        Ok(Self {
            client,
            scout_model: scout_model.to_string(),
            scribe_model: scribe_model.to_string(),
        })
    }

    pub async fn run_structural_analysis(&self, tree: &str) -> Result<AnalysisReport> {
        let preamble = "You are a specialized code analysis tool. \
                        You must ONLY output structured JSON. \
                        Do not include any conversational text, markdown \
                        formatting, or explanations. \
                        Target schema: \
                        {\"critical_files\": [\"path\"], \"summary\": \"string\"}";

        let scout = self
            .client
            .agent(&self.scout_model)
            .preamble(preamble)
            .build();

        let prompt_text = format!(
            "Analyze the following directory tree and identify the files most \
             foundational to understanding the architecture and functionality \
             of the project. Prefer entry points, core logic modules, data \
             models, and configuration over tests or generated files. \
             For large projects (hundreds of files) aim to collect 40 to 50 \
             critical files for analysis.\n\n\
             <tree>\n{}\n</tree>\n\n\
             Output ONLY the JSON object. Do not use markdown blocks.",
            tree
        );

        let raw_response = scout.prompt(&prompt_text).await?;
        Self::parse_analysis_response(&raw_response)
    }

    pub async fn run_incremental_analysis(
        &self,
        existing_report: &AnalysisReport,
        changed_files: &[String],
        deleted_files: &[String],
    ) -> Result<AnalysisReport> {
        let preamble = "You are a specialized code analysis tool. \
                        You must ONLY output structured JSON. \
                        Do not include any conversational text, markdown \
                        formatting, or explanations. \
                        Target schema: \
                        {\"critical_files\": [\"path\"], \"summary\": \"string\"}";

        let scout = self
            .client
            .agent(&self.scout_model)
            .preamble(preamble)
            .build();

        let prompt_text = format!(
            "You previously analyzed a codebase and produced the following report:\n\
             <existing_report>\n{}\n</existing_report>\n\n\
             The following files have changed or been added since that analysis:\n\
             <changed_files>\n{}\n</changed_files>\n\n\
             The following files have been deleted:\n\
             <deleted_files>\n{}\n</deleted_files>\n\n\
             Update the report to reflect these changes. Remove deleted files from \
             critical_files if present. Add changed files if they introduce new \
             architectural significance. Update the summary to reflect the current \
             state of the project. \
             Output ONLY the updated JSON object. Do not use markdown blocks.",
            serde_json::to_string_pretty(existing_report).unwrap_or_default(),
            changed_files.join("\n"),
            deleted_files.join("\n"),
        );

        let raw_response = scout.prompt(&prompt_text).await?;
        Self::parse_analysis_response(&raw_response)
    }

    fn parse_analysis_response(raw: &str) -> Result<AnalysisReport> {
        let mut cleaned = raw
            .trim()
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim()
            .to_string();

        if !cleaned.starts_with('{') {
            if let (Some(start), Some(end)) = (cleaned.find('{'), cleaned.rfind('}')) {
                cleaned = cleaned[start..=end].to_string();
            }
        }

        serde_json::from_str::<AnalysisReport>(&cleaned).map_err(|e| {
            anyhow!(
                "Failed to parse scout analysis response.\nError: {}\nRaw output:\n{}",
                e,
                raw
            )
        })
    }

    pub async fn generate_documentation(
        &self,
        context: &str,
        scout_summary: &str,
    ) -> Result<String> {
        let preamble = "You are a Staff Software Engineer and master technical writer. \
                        Draft a professional, high-quality README fully compatible with \
                        GitLab Flavored Markdown (GFM). Focus on technical accuracy, \
                        architecture, usage, and deployment. Go in depth on the design \
                        philosophy — the How and the Why matter as much as the What. \
                        Include a table of contents. \
                        The primary audience is developers who may contribute to the \
                        project and project managers who need to understand the software.";

        let agent = self
            .client
            .agent(&self.scribe_model)
            .preamble(preamble)
            .build();

        let prompt = format!(
            "Generate a high-quality, professional README.md fully compatible with GitLab.\n\n\
             The following architectural summary was produced by a scout analysis pass \
             and should inform the narrative framing of the document:\n\
             <scout_summary>\n{}\n</scout_summary>\n\n\
             Source context (skeletonized for brevity — full implementations \
             are hidden but all public APIs are shown):\n\
             <source_context>\n{}\n</source_context>\n\n\
             Requirements:\n\
             - Table of contents\n\
             - Technology stack section explaining choices and tradeoffs\n\
             - Architecture section covering the pipeline and design decisions\n\
             - Usage and deployment section with concrete CLI examples\n\
             - Contribution section with honest improvement areas\n\
             - Code examples where they aid understanding",
            scout_summary, context
        );

        agent
            .prompt(&prompt)
            .await
            .context("Failed to generate documentation from scribe model")
    }
}
