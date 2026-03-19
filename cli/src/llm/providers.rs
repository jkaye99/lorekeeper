pub(crate) mod gemini_grpc;
pub(crate) mod ollama;

use std::sync::Arc;

use rig::client::{CompletionClient, ProviderClient};
use rig::providers::{anthropic, gemini, openai};

use super::provider::LlmProvider;
use super::registry::{BoxedProvider, ProviderDefaults, ProviderRegistration, ProviderRegistry};
use super::standard::StandardProvider;

fn standard<C>(
    env_hint: &'static str,
    defaults: ProviderDefaults,
    build: fn() -> C,
) -> ProviderRegistration
where
    C: CompletionClient + Send + Sync + 'static,
{
    ProviderRegistration {
        env_hint,
        defaults,
        factory: Arc::new(move || {
            Box::pin(async move { Ok(Box::new(StandardProvider::new(build())) as BoxedProvider) })
        }),
    }
}

pub(crate) fn register_all(registry: ProviderRegistry) -> ProviderRegistry {
    registry
        .register(
            "gemini-grpc",
            ProviderRegistration {
                env_hint: "GEMINI_API_KEY",
                defaults: ProviderDefaults {
                    scout: "gemini-3.1-flash-lite-preview",
                    scholar: "gemini-3.1-flash-lite-preview",
                    scribe: "gemini-3.1-flash-lite-preview",
                },
                factory: Arc::new(|| {
                    Box::pin(async {
                        Ok(Box::new(gemini_grpc::GeminiGrpcProvider::new().await?)
                            as Box<dyn LlmProvider>)
                    })
                }),
            },
        )
        .register(
            "openai",
            standard(
                "OPENAI_API_KEY",
                ProviderDefaults {
                    scout: "",
                    scholar: "",
                    scribe: "",
                },
                openai::Client::from_env,
            ),
        )
        .register(
            "gemini",
            standard(
                "GEMINI_API_KEY",
                ProviderDefaults {
                    scout: "",
                    scholar: "",
                    scribe: "",
                },
                gemini::Client::from_env,
            ),
        )
        .register(
            "anthropic",
            standard(
                "ANTHROPIC_API_KEY",
                ProviderDefaults {
                    scout: "",
                    scholar: "",
                    scribe: "",
                },
                anthropic::Client::from_env,
            ),
        )
        .register(
            "ollama",
            ProviderRegistration {
                env_hint: "OLLAMA_HOST (optional)",
                defaults: ProviderDefaults {
                    scout: "",
                    scholar: "",
                    scribe: "",
                },
                factory: Arc::new(|| {
                    Box::pin(async {
                        Ok(Box::new(ollama::build_ollama_provider()?) as Box<dyn LlmProvider>)
                    })
                }),
            },
        )
}
