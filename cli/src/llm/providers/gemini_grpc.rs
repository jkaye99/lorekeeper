use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use rig::client::CompletionClient;
use rig::completion::Prompt;

use crate::llm::provider::{LlmProvider, LlmRequest};

pub struct GeminiGrpcProvider {
    client: rig_gemini_grpc::Client,
}

impl GeminiGrpcProvider {
    pub async fn new() -> Result<Self> {
        let key = std::env::var("GEMINI_API_KEY").context("GEMINI_API_KEY not set")?;

        let client = rig_gemini_grpc::Client::new(key)
            .await
            .map_err(|e| anyhow!("Gemini gRPC init failed: {e}"))?;

        Ok(Self { client })
    }
}

#[async_trait]
impl LlmProvider for GeminiGrpcProvider {
    async fn complete(&self, req: LlmRequest<'_>) -> Result<String> {
        let mut agent = self.client.agent(req.model).preamble(req.preamble);

        if let Some(t) = req.temperature {
            agent = agent.temperature(t);
        }

        Ok(agent.build().prompt(req.prompt).await?)
    }
}
