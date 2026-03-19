use anyhow::Result;
use async_trait::async_trait;

#[derive(Debug, Clone, Copy)]
pub struct LlmRequest<'a> {
    pub model: &'a str,
    pub preamble: &'a str,
    pub prompt: &'a str,
    pub temperature: Option<f64>,
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn complete(&self, request: LlmRequest<'_>) -> Result<String>;
}
