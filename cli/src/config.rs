use anyhow::{Context, Result};
use clap::Parser;
use lorekeeper_core::AnalysisConfig;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug, Clone)]
#[command(
    name = "lorekeeper",
    about = "Autonomous documentation engine for evolving codebases",
    version
)]
pub struct AppConfig {
    #[arg(default_value = ".")]
    pub path: PathBuf,

    #[arg(short, long, default_value = "README_AI.md")]
    pub output: String,

    #[arg(short, long)]
    pub force: bool,

    #[arg(long)]
    pub template: Option<PathBuf>,

    #[arg(long)]
    pub refine: Option<String>,

    #[arg(long, default_value = "gemini-grpc")]
    pub provider: String,

    #[arg(long)]
    pub scout_model: Option<String>,

    #[arg(long)]
    pub scholar_model: Option<String>,

    #[arg(long)]
    pub scribe_model: Option<String>,

    #[arg(long)]
    pub inspect: Option<PathBuf>,

    #[arg(long)]
    pub analysis_config: Option<PathBuf>,
}

#[derive(Debug, Deserialize, Default)]
struct LorekeeperFileConfig {
    #[serde(default)]
    analysis: AnalysisConfig,
}

impl AppConfig {
    pub fn resolve_analysis_config_path(&self, root: &Path) -> Option<PathBuf> {
        if let Some(path) = &self.analysis_config {
            return Some(path.clone());
        }

        let candidate = root.join("lorekeeper.toml");
        if candidate.exists() {
            Some(candidate)
        } else {
            None
        }
    }

    pub fn load_analysis_config(&self, root: &Path) -> Result<AnalysisConfig> {
        let Some(path) = self.resolve_analysis_config_path(root) else {
            return Ok(AnalysisConfig::default());
        };

        let content = fs::read_to_string(&path)
            .with_context(|| format!("Failed to read analysis config: {}", path.display()))?;

        let parsed: LorekeeperFileConfig = toml::from_str(&content)
            .with_context(|| format!("Failed to parse analysis config: {}", path.display()))?;

        Ok(parsed.analysis)
    }
}
