use anyhow::Result;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use super::provider::LlmProvider;

pub type BoxedProvider = Box<dyn LlmProvider>;
pub type ProviderFuture = Pin<Box<dyn Future<Output = Result<BoxedProvider>> + Send>>;
pub type ProviderFactory = Arc<dyn Fn() -> ProviderFuture + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct ProviderDefaults {
    pub scout: &'static str,
    pub scholar: &'static str,
    pub scribe: &'static str,
}

#[derive(Clone)]
pub struct ProviderRegistration {
    pub env_hint: &'static str,
    pub defaults: ProviderDefaults,
    pub factory: ProviderFactory,
}

pub struct ProviderRegistry {
    providers: HashMap<&'static str, ProviderRegistration>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
        }
    }

    pub fn register(mut self, key: &'static str, registration: ProviderRegistration) -> Self {
        self.providers.insert(key, registration);
        self
    }

    pub fn get(&self, key: &str) -> Option<&ProviderRegistration> {
        self.providers.get(key)
    }

    pub fn keys(&self) -> Vec<&'static str> {
        let mut keys: Vec<_> = self.providers.keys().copied().collect();
        keys.sort_unstable();
        keys
    }
}

static REGISTRY: OnceLock<ProviderRegistry> = OnceLock::new();

pub fn registry() -> &'static ProviderRegistry {
    REGISTRY.get_or_init(|| super::providers::register_all(ProviderRegistry::new()))
}
