use anyhow::{Context, Result, anyhow};
use ignore::WalkBuilder;
use rayon::prelude::*;
use rig::completion::Prompt;
use rig::prelude::*;
use rig_gemini_grpc::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

pub mod skeletonizer;
use skeletonizer::Skeletonizer;

#[derive(Deserialize, Serialize, schemars::JsonSchema, Debug, Clone)]
pub struct AnalysisReport {
    pub critical_files: Vec<String>,
    pub summary: String,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct FileCacheEntry {
    pub hash: String,
    pub mtime: u64,
}

#[derive(Deserialize, Serialize)]
pub struct CacheEntry {
    pub project_hash: String,
    pub file_hashes: HashMap<String, FileCacheEntry>,
    pub analysis_report: Option<AnalysisReport>,
}

pub struct FileDiff {
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: Vec<String>,
}

impl FileDiff {
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty() || !self.deleted.is_empty()
    }
}

pub fn skeletonize(path: &Path, content: &str) -> Result<String> {
    Skeletonizer::skeletonize(path, content)
}

pub struct DiscoveryEngine;

impl DiscoveryEngine {
    #[inline(always)]
    fn hash_file(path: &Path) -> Result<String> {
        let contents = fs::read(path)
            .with_context(|| format!("Failed to read file for hashing: {}", path.display()))?;
        let mut hasher = Sha256::new();
        hasher.update(&contents);
        Ok(hex::encode(hasher.finalize()))
    }

    pub fn compute_file_hashes(
        root: &Path,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> Result<(String, HashMap<String, FileCacheEntry>)> {
        let entries: Vec<_> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            // Use file_type() to avoid an expensive secondary OS syscall
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .collect();

        let file_hashes: HashMap<String, FileCacheEntry> = entries
            .into_par_iter()
            .filter_map(|entry| {
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .to_string();

                let current_mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);

                let hash = if let Some(cached_entry) = cached.get(&rel) {
                    if cached_entry.mtime == current_mtime {
                        cached_entry.hash.clone()
                    } else {
                        Self::hash_file(path).unwrap_or_default()
                    }
                } else {
                    Self::hash_file(path).unwrap_or_default()
                };

                Some((
                    rel,
                    FileCacheEntry {
                        hash,
                        mtime: current_mtime,
                    },
                ))
            })
            .collect();

        let mut project_hasher = Sha256::new();
        let mut sorted_keys: Vec<&String> = file_hashes.keys().collect();
        sorted_keys.sort_unstable();

        for key in sorted_keys {
            project_hasher.update(key.as_bytes());
            project_hasher.update(file_hashes[key].hash.as_bytes());
        }

        let project_hash = hex::encode(project_hasher.finalize());
        Ok((project_hash, file_hashes))
    }

    pub fn diff_file_hashes(
        current: &HashMap<String, FileCacheEntry>,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> FileDiff {
        let mut changed: Vec<String> = Vec::new();
        let mut unchanged: Vec<String> = Vec::with_capacity(current.len());

        for (path, entry) in current {
            match cached.get(path) {
                Some(cached_entry) if cached_entry.hash == entry.hash => {
                    unchanged.push(path.clone());
                }
                _ => changed.push(path.clone()),
            }
        }

        let deleted: Vec<String> = cached
            .keys()
            .filter(|path| !current.contains_key(*path))
            .cloned()
            .collect();

        FileDiff {
            changed,
            deleted,
            unchanged,
        }
    }

    pub fn build_directory_tree(root: &Path) -> (String, usize) {
        let mut entries: Vec<String> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
            .filter_map(|e| {
                e.path().strip_prefix(root).ok().map(|rel| {
                    let mut s = String::with_capacity(rel.as_os_str().len() + 2);
                    s.push_str("./");
                    s.push_str(&rel.to_string_lossy());
                    s
                })
            })
            .collect();

        entries.sort_unstable();

        let count = entries.len();
        let tree = entries.join("\n");
        (tree, count)
    }

    pub fn gather_context(root: &Path, files: &[String]) -> String {
        let parsed_blocks: Vec<String> = files
            .par_iter()
            .map(|file_path_str| {
                let rel: std::path::PathBuf = std::path::Path::new(file_path_str)
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s),
                        _ => None,
                    })
                    .collect();

                let final_path = root.join(&rel);
                if !final_path.starts_with(root) {
                    eprintln!(
                        "[WARN] Skipping path outside of project root: {}",
                        file_path_str
                    );
                    return String::new();
                }

                match fs::read_to_string(&final_path) {
                    Ok(content) => {
                        let body = Skeletonizer::skeletonize(&final_path, &content)
                            .unwrap_or_else(|_| content);

                        println!("  . {}", file_path_str);

                        let capacity = file_path_str.len() + body.len() + 25;
                        let mut block = String::with_capacity(capacity);
                        block.push_str("\n--- FILE: ");
                        block.push_str(file_path_str);
                        block.push_str(" ---\n");
                        block.push_str(&body);
                        block.push('\n');
                        block
                    }
                    Err(e) => {
                        eprintln!("[WARN] Could not read {}: {}", final_path.display(), e);
                        String::new()
                    }
                }
            })
            .collect();

        parsed_blocks.join("")
    }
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
             models, and configuration over tests or generated files.\n\n\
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
