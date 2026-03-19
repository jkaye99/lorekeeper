use anyhow::{Context, Result};
use rig::client::Nothing;
use rig::providers::ollama;

use crate::llm::standard::StandardProvider;

pub type OllamaProvider = StandardProvider<ollama::Client>;

pub fn build_ollama_provider() -> Result<OllamaProvider> {
    let client = ollama::Client::new(Nothing).context("Ollama not running?")?;

    Ok(StandardProvider::new(client))
}
