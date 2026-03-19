use clap::Parser;
use std::path::PathBuf;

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
}
