mod config;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::config::AppConfig;
use lorekeeper_core::{CacheEntry, DiscoveryEngine, FileCacheEntry, IntelligenceOrchestrator};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let _ = rustls::crypto::ring::default_provider().install_default();

    let config = AppConfig::parse();
    let cache_path = ".lorekeeper_cache.json";

    println!("Searching for a codebase...");

    let root = fs::canonicalize(&config.path)
        .with_context(|| format!("Path not found: {}", config.path.display()))?;

    let existing_cache: Option<CacheEntry> = Path::new(cache_path)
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

    // if !config.force && Path::new(cache_path).exists() {
    //     if let Ok(data) = fs::read_to_string(cache_path) {
    //         if let Ok(cache) = serde_json::from_str::<CacheEntry>(&data) {
    //             let output_valid = Path::new(&config.output)
    //                 .metadata()
    //                 .map(|m| m.len() > 0)
    //                 .unwrap_or(false);

    //             if cache.project_hash == fingerprint && output_valid {
    //                 println!("No detected changes since last run!");
    //                 return Ok(());
    //             }
    //         }
    //     }
    // }
    //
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

    dbg!(diff.changed);

    let ai = IntelligenceOrchestrator::new(&config.scout_model, &config.scribe_model).await?;
    let (tree, total_files) = DiscoveryEngine::build_directory_tree(&root);

    dbg!(&tree);

    if tree.trim().is_empty() {
        eprintln!("The file tree is empty. Bypassing the AI, nothing to see here.");
        return Ok(());
    }

    println!(
        "The scout is exploring the code... ({} files found!)",
        total_files
    );

    let report = ai.run_structural_analysis(&tree).await?;

    dbg!(&report);
    println!("I have learned something!: {}", report.summary);

    println!(
        "Gathering context from {} critical files...",
        report.critical_files.len()
    );
    let context = DiscoveryEngine::gather_context(&root, &report.critical_files);

    if context.trim().is_empty() {
        eprintln!(
            "No file content could be gathered. Check that the scout's file paths are correct."
        );
        return Ok(());
    }

    println!("recording the lore...");
    let readme = ai.generate_documentation(&context, &report.summary).await?;

    fs::write(&config.output, readme)
        .with_context(|| format!("Failed to transcribe to {}", config.output))?;

    let cache = CacheEntry {
        project_hash,
        file_hashes: current_file_hashes,
        analysis_report: Some(report),
    };
    fs::write(cache_path, serde_json::to_string_pretty(&cache)?)
        .context("Failed to write cache file")?;

    println!(
        "Record Complete! A report of my findings have been generated at {}",
        config.output
    );

    Ok(())
}
