use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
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

    // #[arg(long, default_value = "gemini-3-flash-preview")]
    #[arg(long, default_value = "gemini-3.1-flash-lite-preview")]
    pub scout_model: String,

    #[arg(long, default_value = "gemini-3-flash-preview")]
    // #[arg(long, default_value = "gemini-2.5-flash")]
    // #[arg(long, default_value = "gemini-3.1-flash-lite-preview")]
    pub scholar_model: String,

    // #[arg(long, default_value = "gemini-3-flash-preview")]
    #[arg(long, default_value = "gemini-2.5-flash")]
    // #[arg(long, default_value = "gemini-3.1-flash-lite-preview")]
    pub scribe_model: String,

    #[arg(long)]
    pub inspect: Option<PathBuf>,
}
