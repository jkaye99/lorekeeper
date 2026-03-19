use anyhow::Result;
use async_trait::async_trait;
use rig::client::CompletionClient;
use rig::completion::Prompt;

use super::provider::{LlmProvider, LlmRequest};

pub struct StandardProvider<C> {
    client: C,
}

impl<C> StandardProvider<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }
}

#[async_trait]
impl<C> LlmProvider for StandardProvider<C>
where
    C: CompletionClient + Send + Sync,
{
    async fn complete(&self, request: LlmRequest<'_>) -> Result<String> {
        let mut agent = self.client.agent(request.model).preamble(request.preamble);

        if let Some(t) = request.temperature {
            agent = agent.temperature(t);
        }

        Ok(agent.build().prompt(request.prompt).await?)
    }
}
