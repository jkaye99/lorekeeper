mod config;
mod orchestrator;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::config::AppConfig;
use crate::orchestrator::{ArchitectureReport, IntelligenceOrchestrator};
use lorekeeper_core::{CacheEntry, DiscoveryEngine, FileCacheEntry};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let _ = rustls::crypto::ring::default_provider().install_default();

    let config = AppConfig::parse();
    let cache_path = ".lorekeeper_cache.json";

    println!("Searching for a codebase...");

    let root = fs::canonicalize(&config.path)
        .with_context(|| format!("Path not found: {}", config.path.display()))?;

    let existing_cache: Option<CacheEntry<ArchitectureReport>> = Path::new(cache_path)
        .exists()
        .then(|| fs::read_to_string(cache_path).ok())
        .flatten()
        .and_then(|data| serde_json::from_str(&data).ok());

    let cached_file_hashes: HashMap<String, FileCacheEntry> = existing_cache
        .as_ref()
        .map(|c| c.file_hashes.clone())
        .unwrap_or_default();

    let (project_hash, current_file_hashes) =
        DiscoveryEngine::compute_file_hashes(&root, &cached_file_hashes)?;

    let diff = DiscoveryEngine::diff_file_hashes(&current_file_hashes, &cached_file_hashes);

    if !config.force && !diff.has_changes() {
        let output_valid = Path::new(&config.output)
            .metadata()
            .map(|m| m.len() > 0)
            .unwrap_or(false);

        if output_valid {
            println!("The lore has not changed since the last run. Use --force to regenerate.");
            return Ok(());
        }
    }

    println!(
        "Detected {} changed, {} deleted, {} unchanged files.",
        diff.changed.len(),
        diff.deleted.len(),
        diff.unchanged.len()
    );

    let ai = IntelligenceOrchestrator::new(
        &config.scout_model,
        &config.architect_model,
        &config.scribe_model,
    )
    .await?;

    let (tree, total_files) = DiscoveryEngine::build_directory_tree(&root);

    if tree.trim().is_empty() {
        eprintln!("The file tree is empty. Bypassing the AI, nothing to see here.");
        return Ok(());
    }

    println!(
        "The scout is exploring the code... ({} files found!)",
        total_files
    );

    let scout_report = ai.scout_repository(&tree).await?;

    println!(
        "Scout identified {} critical files.",
        scout_report.critical_files.len()
    );

    println!(
        "Gathering context from {} critical files...",
        scout_report.critical_files.len()
    );

    let gathered = DiscoveryEngine::gather_context(&root, &scout_report.critical_files);

    for (path, reason) in &gathered.failed {
        eprintln!("Could not process {}: {}", path, reason);
    }

    if gathered.context.trim().is_empty() {
        eprintln!(
            "No file content could be gathered. Check that the scout's file paths are correct."
        );
        return Ok(());
    }

    for path in &gathered.processed {
        println!(" . {}", path);
    }

    println!("The architect is analyzing the system...");

    let architecture = ai.analyze_architecture(&gathered.context).await?;

    println!("Architecture summary:");
    println!("{}", architecture.summary);

    println!("Recording the lore...");

    let readme = ai
        .generate_documentation(&architecture, &gathered.context)
        .await?;

    fs::write(&config.output, readme)
        .with_context(|| format!("Failed to transcribe to {}", config.output))?;

    let cache = CacheEntry {
        project_hash,
        file_hashes: current_file_hashes,
        metadata: Some(architecture),
    };

    fs::write(cache_path, serde_json::to_string_pretty(&cache)?)
        .context("Failed to write cache file")?;

    println!(
        "Record Complete! A report of my findings have been generated at {}",
        config.output
    );

    Ok(())
}
