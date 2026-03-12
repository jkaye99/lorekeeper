use anyhow::{Context, Result, anyhow};
use ignore::WalkBuilder;
use rig::completion::Prompt;
use rig::prelude::*;
use rig_gemini_grpc::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor};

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

struct ParserEngine;

impl ParserEngine {
    pub fn skeletonize(path: &Path, content: &str) -> Result<String> {
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

        let (language, query_str): (Language, &str) = match extension {
            "rs" => (
                tree_sitter_rust::LANGUAGE.into(),
                "(function_item) @cap
                 (struct_item) @cap
                 (enum_item) @cap
                 (trait_item) @cap)
                 (impl_item) @cap)",
            ),
            "py" => (
                tree_sitter_python::LANGUAGE.into(),
                "
                    (class_definition name) @cap
                    (function_definition name) @cap
                ",
            ),
            _ => return Ok(content.to_string()),
        };

        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|_| anyhow!("Tree-sitter language version mismatch for .{}", extension))?;

        let tree = parser
            .parse(content, None)
            .ok_or_else(|| anyhow!("Failed to parse file: {:?}", path))?;

        let query = Query::new(&language, query_str)
            .map_err(|_| anyhow!("Invalid Tree-sitter query for .{}", extension))?;

        let mut cursor = QueryCursor::new();
        cursor.set_max_start_depth(Some(1));

        let text_bytes = content.as_bytes();
        let mut matches = cursor.matches(&query, tree.root_node(), text_bytes);

        let mut seen: HashSet<(usize, usize)> = HashSet::new();

        let mut skeleton = String::new();
        skeleton.push_str(&format!(
            "// [SKETCH] Architechtural skeleton of {} (Implementation hidden)\n",
            path.display()
        ));

        matches.advance();
        while let Some(m) = matches.get() {
            for capture in m.captures.iter() {
                let node = capture.node;
                let range = (node.start_byte(), node.end_byte());

                if !seen.insert(range) {
                    continue;
                }

                if let Ok(node_text) = node.utf8_text(text_bytes) {
                    let sig = extract_signature(node_text, extension);
                    if !sig.is_empty() {
                        skeleton.push_str(&sig);
                        skeleton.push('\n');
                    }
                }
            }
            matches.advance();
        }

        if skeleton.lines().count() <= 1 {
            Ok(content.to_string())
        } else {
            Ok(skeleton)
        }
    }
}

fn extract_signature(node_text: &str, extension: &str) -> String {
    match extension {
        "rs" => {
            let bytes = node_text.as_bytes();
            let mut angle_depth: i32 = 0;
            let mut body_brace_pos: Option<usize> = None;

            for (i, &b) in bytes.iter().enumerate() {
                match b {
                    b'<' => angle_depth += 1,
                    b'>' => angle_depth = (angle_depth - 1).max(0),
                    b'{' if angle_depth == 0 => {
                        body_brace_pos = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match body_brace_pos {
                Some(pos) => node_text[..pos].trim_end(),
                None => node_text.trim_end().trim_end_matches(';'),
            };

            let collapsed = sig
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");

            format!("{} {{ ... }}", collapsed)
        }
        "py" => {
            let mut paren_depth: i32 = 0;
            let mut sig_end: Option<usize> = None;

            for (i, ch) in node_text.char_indices() {
                match ch {
                    '(' => paren_depth += 1,
                    ')' => paren_depth -= 1,
                    ':' if paren_depth == 0 => {
                        sig_end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match sig_end {
                Some(pos) => node_text[..pos].trim_end(),
                None => node_text.lines().next().unwrap_or("").trim_end(),
            };

            let collapsed = sig
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");

            format!("{}: ...", collapsed)
        }
        _ => String::new(),
    }
}

pub struct DiscoveryEngine;

impl DiscoveryEngine {
    fn hash_file(path: &Path) -> Result<String> {
        let contents = fs::read(path)
            .with_context(|| format!("Failed to read file for hashing: {}", path.display()))?;
        let mut hasher = Sha256::new();
        hasher.update(&contents);
        Ok(hex::encode(hasher.finalize()))
    }

    fn mtime(path: &Path) -> Result<u64> {
        let metadata = fs::metadata(path)
            .with_context(|| format!("Failed to read metadata for: {}", path.display()))?;
        Ok(metadata.modified()?.duration_since(UNIX_EPOCH)?.as_secs())
    }

    pub fn compute_file_hashes(
        root: &Path,
        cached: &HashMap<String, FileCacheEntry>,
    ) -> Result<(String, HashMap<String, FileCacheEntry>)> {
        let mut entries: Vec<_> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .collect();

        entries.sort_by(|a, b| a.path().cmp(b.path()));

        let mut file_hashes: HashMap<String, FileCacheEntry> = HashMap::new();

        for entry in &entries {
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .to_string();
            let current_mtime = Self::mtime(path).unwrap_or(0);

            let hash = if let Some(cached_entry) = cached.get(&rel) {
                if cached_entry.mtime == current_mtime {
                    cached_entry.hash.clone()
                } else {
                    Self::hash_file(path).unwrap_or_default()
                }
            } else {
                Self::hash_file(path).unwrap_or_default()
            };

            file_hashes.insert(
                rel,
                FileCacheEntry {
                    hash,
                    mtime: current_mtime,
                },
            );
        }

        let mut project_hasher = Sha256::new();
        let mut sorted_keys: Vec<&String> = file_hashes.keys().collect();
        sorted_keys.sort();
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
        let mut unchanged: Vec<String> = Vec::new();

        for (path, entry) in current {
            match cached.get(path) {
                Some(cached_entry) if cached_entry.hash == entry.hash => {
                    unchanged.push(path.clone());
                }
                _ => {
                    changed.push(path.clone());
                }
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

    // pub fn compute_fingerprint(path: &Path) -> Result<String> {
    //     let mut hasher = Sha256::new();
    //     let mut entries: Vec<_> = WalkBuilder::new(path)
    //         .standard_filters(true)
    //         .build()
    //         .filter_map(|e| e.ok())
    //         .collect();

    //     entries.sort_by(|a, b| a.path().cmp(b.path()));

    //     for entry in entries {
    //         if entry.file_type().map_or(false, |f| f.is_file()) {
    //             let file_path = entry.path();
    //             hasher.update(file_path.to_string_lossy().as_bytes());
    //             if let Ok(content) = fs::read(file_path) {
    //                 hasher.update(&content);
    //             }
    //         }
    //     }
    //     Ok(hex::encode(hasher.finalize()))
    // }

    pub fn build_directory_tree(root: &Path) -> (String, usize) {
        let mut entries: Vec<String> = WalkBuilder::new(root)
            .standard_filters(true)
            .build()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .filter_map(|e| {
                e.path()
                    .strip_prefix(root)
                    .ok()
                    .map(|rel| format!("./{}", rel.to_string_lossy()))
            })
            .collect();

        entries.sort();

        let count = entries.len();
        let tree = entries.join("\n");

        (tree, count)
    }

    pub fn gather_context(root: &Path, files: &[String]) -> String {
        let mut context = String::new();

        for file_path_str in files {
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
                continue;
            }

            match fs::read_to_string(&final_path) {
                Ok(content) => {
                    let body = ParserEngine::skeletonize(&final_path, &content)
                        .unwrap_or_else(|_| content.clone());

                    println!("  . {}", file_path_str);
                    context.push_str(&format!("\n--- FILE: {} ---\n{}\n", file_path_str, body));
                }
                Err(e) => {
                    eprintln!("[WARN] Could not read {}: {}", final_path.display(), e);
                }
            }
        }

        context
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
