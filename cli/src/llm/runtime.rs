use anyhow::{Result, anyhow};

use crate::config::AppConfig;

use super::provider::{LlmProvider, LlmRequest};
use super::registry::registry;

#[derive(Debug, Clone)]
pub struct ResolvedModels {
    pub scout: String,
    pub scholar: String,
    pub scribe: String,
}

pub struct LlmRuntime {
    provider_key: String,
    provider: Box<dyn LlmProvider>,
    models: ResolvedModels,
    env_hint: &'static str,
}

impl LlmRuntime {
    pub async fn from_config(cfg: &AppConfig) -> Result<Self> {
        let provider_key = cfg.provider.trim().to_string();

        let entry = registry().get(&provider_key).ok_or_else(|| {
            let available = registry().keys().join(", ");
            anyhow!(
                "No provider registered for '{}'. Available providers: {}",
                provider_key,
                available
            )
        })?;

        let provider = (entry.factory)().await?;

        let models = ResolvedModels {
            scout: cfg
                .scout_model
                .clone()
                .unwrap_or_else(|| entry.defaults.scout.to_string()),
            scholar: cfg
                .scholar_model
                .clone()
                .unwrap_or_else(|| entry.defaults.scholar.to_string()),
            scribe: cfg
                .scribe_model
                .clone()
                .unwrap_or_else(|| entry.defaults.scribe.to_string()),
        };

        Ok(Self {
            provider_key,
            provider,
            models,
            env_hint: entry.env_hint,
        })
    }

    pub fn provider_key(&self) -> &str {
        &self.provider_key
    }

    pub fn env_hint(&self) -> &'static str {
        self.env_hint
    }

    pub fn models(&self) -> &ResolvedModels {
        &self.models
    }

    pub async fn complete(
        &self,
        model: &str,
        preamble: &str,
        prompt: &str,
        temperature: Option<f64>,
    ) -> Result<String> {
        self.provider
            .complete(LlmRequest {
                model,
                preamble,
                prompt,
                temperature,
            })
            .await
    }
}
