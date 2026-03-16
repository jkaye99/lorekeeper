mod config;
mod orchestrator;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::config::AppConfig;
use crate::orchestrator::{IntelligenceOrchestrator, ScholarReport};
use lorekeeper_core::{
    CacheEntry, ComponentInfo, DependencyGraph, DiscoveryEngine, FileCacheEntry,
};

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

        let root = fs::canonicalize(&config.path)
            .with_context(|| format!("Path not found: {}", config.path.display()))?;

        let (listing, _) = DiscoveryEngine::build_directory_tree(&root);
        let all_files: Vec<String> = listing.lines().map(|l| l.to_string()).collect();
        let dep_graph = DependencyGraph::build(&root, &all_files);

        let inspect_rel = fs::canonicalize(inspect_path)
            .ok()
            .and_then(|abs| {
                abs.strip_prefix(&root)
                    .ok()
                    .map(|r| r.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| inspect_path.to_string_lossy().to_string());

        println!("\n--- DEPENDENCIES ---");

        let deps = dep_graph.dependencies_of(&inspect_rel);
        if deps.is_empty() {
            println!("Imports:   (none resolved within project)");
        } else {
            println!("Imports ({}):", deps.len());
            for d in deps {
                println!("  → {}", d);
            }
        }

        let dependents = dep_graph.dependents_of(&inspect_rel);
        if dependents.is_empty() {
            println!("Imported by: (none within project)");
        } else {
            println!("Imported by ({}):", dependents.len());
            for d in &dependents {
                println!("  ← {}", d);
            }
        }

        println!("In-degree:  {}", dep_graph.in_degree(&inspect_rel));
        println!("Out-degree: {}", dep_graph.out_degree(&inspect_rel));

        return Ok(());
    }

    if let Some(feedback) = &config.refine {
        let root = fs::canonicalize(&config.path)
            .with_context(|| format!("Path not found: {}", config.path.display()))?;

        let cache_path = ".lorekeeper_cache.json";

        let cached: CacheEntry<ScholarReport> = Path::new(cache_path)
            .exists()
            .then(|| fs::read_to_string(cache_path).ok())
            .flatten()
            .and_then(|data| serde_json::from_str(&data).ok())
            .ok_or_else(|| {
                anyhow::anyhow!("No cached analysis found. Run lorekeeper without --refine first.")
            })?;

        let architecture = cached.metadata.ok_or_else(|| {
            anyhow::anyhow!("Cache exists but contains no architectural analysis. Run lorekeeper without --refine first.")
        })?;

        let existing_readme = fs::read_to_string(&config.output)
            .with_context(|| format!("Could not read existing output file: {}", config.output))?;

        let all_files: Vec<String> = {
            let (listing, _) = DiscoveryEngine::build_directory_tree(&root);
            listing.lines().map(|l| l.to_string()).collect()
        };
        let gathered = DiscoveryEngine::gather_context(&root, &all_files);

        let template = config
            .template
            .as_ref()
            .map(|p| fs::read_to_string(p))
            .transpose()
            .context("Failed to read template file")?;

        let ai = IntelligenceOrchestrator::new(
            &config.scout_model,
            &config.scholar_model,
            &config.scribe_model,
        )
        .await?;

        println!("Refining documentation with feedback...");

        let readme = ai
            .refine_documentation(
                &existing_readme,
                &architecture,
                &gathered.context,
                feedback,
                template.as_deref(),
            )
            .await?;

        fs::write(&config.output, readme)
            .with_context(|| format!("Failed to write output to {}", config.output))?;

        println!("Refinement complete. Updated {}", config.output);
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

    let compact_gathered = DiscoveryEngine::gather_compact_context(&root, &all_files);

    for (path, reason) in &compact_gathered.failed {
        eprintln!("[WARN] Could not process {}: {}", path, reason);
    }

    if compact_gathered.context.trim().is_empty() {
        eprintln!("No file content could be gathered.");
        return Ok(());
    }

    println!("  Processed {} files.", compact_gathered.processed.len());

    println!("Building dependency graph...");
    let dep_graph = DependencyGraph::build(&root, &all_files);
    let components = dep_graph.ranked_components(30);

    let ranking_summary = if components.is_empty() {
        String::from("No intra-project imports detected.")
    } else {
        let mut s = String::from(
            "Architectural components ranked by importance (score = total_in_degree + size).\n\
             Multi-file components are cyclic subsystems that should be selected together:\n\n",
        );
        for component in &components {
            if component.size == 1 {
                s.push_str(&format!(
                    "  {} — score {}, imported by {} file(s)\n",
                    component.members[0], component.score, component.total_in_degree
                ));
            } else {
                s.push_str(&format!(
                    "  [subsystem, {} files, score {}] imported by {} file(s):\n",
                    component.size, component.score, component.total_in_degree
                ));
                for member in &component.members {
                    s.push_str(&format!("    - {}\n", member));
                }
            }
        }
        s
    };

    let ai = IntelligenceOrchestrator::new(
        &config.scout_model,
        &config.scholar_model,
        &config.scribe_model,
    )
    .await?;

    println!("The scout is reading the code...");

    let scout_report = ai
        .scout_repository(&compact_gathered.context, &ranking_summary)
        .await?;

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

    let critical_set: std::collections::HashSet<&str> = scout_report
        .critical_files
        .iter()
        .map(|f| f.trim_start_matches("./"))
        .collect();

    let critical_components: Vec<&ComponentInfo> = components
        .iter()
        .filter(|c| c.members.iter().any(|m| critical_set.contains(m.as_str())))
        .collect();

    let critical_ranking_summary = if critical_components.is_empty() {
        String::from("No intra-project imports detected among critical files.")
    } else {
        let mut s = String::from("Critical file components ranked by importance:\n\n");
        for component in &critical_components {
            let critical_members: Vec<&String> = component
                .members
                .iter()
                .filter(|m| critical_set.contains(m.as_str()))
                .collect();

            if critical_members.len() == 1 {
                s.push_str(&format!(
                    "  {} — score {}, imported by {} file(s)\n",
                    critical_members[0], component.score, component.total_in_degree
                ));
            } else {
                s.push_str(&format!(
                    "  [subsystem, {} files, score {}]:\n",
                    critical_members.len(),
                    component.score
                ));
                for member in &critical_members {
                    s.push_str(&format!("    - {}\n", member));
                }
            }
        }
        s
    };

    println!("The scholar is analyzing the system...");

    let architecture = ai
        .analyze_architecture(&critical_gathered.context, &critical_ranking_summary)
        .await?;

    println!("Scholar summary:");
    println!("{}", architecture.summary);

    let template = config
        .template
        .as_ref()
        .map(|p| fs::read_to_string(p))
        .transpose()
        .context("Failed to read template file")?;

    println!("Recording the lore...");

    let readme = ai
        .generate_documentation(
            &architecture,
            &critical_gathered.context,
            template.as_deref(),
        )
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
