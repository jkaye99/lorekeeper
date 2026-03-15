mod config;
mod orchestrator;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::config::AppConfig;
use crate::orchestrator::{IntelligenceOrchestrator, ScholarReport};
use lorekeeper_core::{CacheEntry, DiscoveryEngine, FileCacheEntry};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let _ = rustls::crypto::ring::default_provider().install_default();

    let config = AppConfig::parse();
    let cache_path = ".lorekeeper_cache.json";

    if let Some(inspect_path) = &config.inspect {
        let content = fs::read_to_string(inspect_path)
            .with_context(|| format!("Could not read file: {}", inspect_path.display()))?;

        let skeleton = lorekeeper_core::skeletonize(inspect_path, &content)?;

        if !skeleton.is_skeletonized() {
            println!("File type not supported or no structural nodes found.");
            println!("Raw content would be passed through unchanged.");
            return Ok(());
        }

        println!("Found {} top-level items:\n", skeleton.items.len());
        for item in &skeleton.items {
            println!(
                "[{:?}] name={:?}  children={}",
                item.kind,
                item.name,
                item.children.len()
            );
            println!("  {}", item.signature);
            for child in &item.children {
                println!("    [{:?}] name={:?}", child.kind, child.name);
                println!("      {}", child.signature);
            }
        }

        println!("\n--- PROMPT STRING ---");
        println!("{}", skeleton.to_prompt_string());

        return Ok(());
    }

    println!("Searching for a codebase...");

    let root = fs::canonicalize(&config.path)
        .with_context(|| format!("Path not found: {}", config.path.display()))?;

    let existing_cache: Option<CacheEntry<ScholarReport>> = Path::new(cache_path)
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

    let (_, total_files) = DiscoveryEngine::build_directory_tree(&root);

    if total_files == 0 {
        eprintln!("The file tree is empty. Nothing to document.");
        return Ok(());
    }

    println!("Skeletonizing {} files...", total_files);

    let all_files: Vec<String> = {
        let (listing, _) = DiscoveryEngine::build_directory_tree(&root);
        listing.lines().map(|l| l.to_string()).collect()
    };

    let gathered = DiscoveryEngine::gather_context(&root, &all_files);

    for (path, reason) in &gathered.failed {
        eprintln!("[WARN] Could not process {}: {}", path, reason);
    }

    if gathered.context.trim().is_empty() {
        eprintln!("No file content could be gathered.");
        return Ok(());
    }

    println!("  Skeletonized {} files.", gathered.processed.len());

    let ai = IntelligenceOrchestrator::new(
        &config.scout_model,
        &config.scholar_model,
        &config.scribe_model,
    )
    .await?;

    println!("The scout is reading the code...");

    let scout_report = ai.scout_repository(&gathered.context).await?;

    println!(
        "Scout identified {} critical files.",
        scout_report.critical_files.len()
    );

    let critical_gathered = DiscoveryEngine::gather_context(&root, &scout_report.critical_files);

    for (path, reason) in &critical_gathered.failed {
        eprintln!("[WARN] Could not process {}: {}", path, reason);
    }

    if critical_gathered.context.trim().is_empty() {
        eprintln!("No critical file content could be gathered.");
        return Ok(());
    }

    for path in &critical_gathered.processed {
        println!("  . {}", path);
    }

    println!("The architect is analyzing the system...");

    let architecture = ai.analyze_architecture(&critical_gathered.context).await?;

    println!("Architecture summary:");
    println!("{}", architecture.summary);

    println!("Recording the lore...");

    let readme = ai
        .generate_documentation(&architecture, &critical_gathered.context)
        .await?;

    fs::write(&config.output, readme)
        .with_context(|| format!("Failed to write output to {}", config.output))?;

    let cache = CacheEntry {
        project_hash,
        file_hashes: current_file_hashes,
        metadata: Some(architecture),
    };

    fs::write(cache_path, serde_json::to_string_pretty(&cache)?)
        .context("Failed to write cache file")?;

    println!(
        "Record complete! Documentation written to {}",
        config.output
    );

    Ok(())
}
