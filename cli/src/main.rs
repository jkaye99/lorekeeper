mod config;
mod llm;
mod orchestrator;
mod render;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::config::AppConfig;
use crate::llm::LlmRuntime;
use crate::orchestrator::{IntelligenceOrchestrator, ScholarReport};
use crate::render::{render_compact_context, render_prompt_context, render_skeleton_prompt};
use lorekeeper_core::{
    CacheEntry, ComponentInfo, DependencyGraph, DiscoveryEngine, FileCacheEntry,
    StructuredGatherResult,
};

fn warn_failures(result: &StructuredGatherResult) {
    for failure in &result.failed {
        eprintln!(
            "[WARN] Could not process {}: {}",
            failure.path, failure.reason
        );
    }
}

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
        println!("{}", render_skeleton_prompt(&skeleton));

        let root = fs::canonicalize(&config.path)
            .with_context(|| format!("Path not found: {}", config.path.display()))?;
        let analysis_config = config.load_analysis_config(&root)?;
        if let Some(path) = config.resolve_analysis_config_path(&root) {
            println!("Using analysis config {}", path.display());
        }

        let all_files =
            DiscoveryEngine::list_project_file_paths_with_config(&root, &analysis_config);
        let dep_graph =
            DependencyGraph::build_with_analysis_config(&root, &all_files, &analysis_config);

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

    let llm = LlmRuntime::from_config(&config).await?;
    println!("Using provider {} ({})", llm.provider_key(), llm.env_hint());

    let ai = IntelligenceOrchestrator::new(llm);

    println!(
        "Models: scout={}, scholar={}, scribe={}",
        ai.scout_model(),
        ai.scholar_model(),
        ai.scribe_model()
    );

    if let Some(feedback) = &config.refine {
        let root = fs::canonicalize(&config.path)
            .with_context(|| format!("Path not found: {}", config.path.display()))?;
        let analysis_config = config.load_analysis_config(&root)?;
        if let Some(path) = config.resolve_analysis_config_path(&root) {
            println!("Using analysis config {}", path.display());
        }

        let cached: CacheEntry<ScholarReport> = Path::new(cache_path)
            .exists()
            .then(|| fs::read_to_string(cache_path).ok())
            .flatten()
            .and_then(|data| serde_json::from_str(&data).ok())
            .ok_or_else(|| {
                anyhow::anyhow!("No cached analysis found. Run lorekeeper without --refine first.")
            })?;

        let architecture = cached.metadata.ok_or_else(|| {
            anyhow::anyhow!(
                "Cache exists but contains no architectural analysis. Run lorekeeper without --refine first."
            )
        })?;

        let existing_readme = fs::read_to_string(&config.output)
            .with_context(|| format!("Could not read existing output file: {}", config.output))?;

        let all_files =
            DiscoveryEngine::list_project_file_paths_with_config(&root, &analysis_config);
        let gathered = DiscoveryEngine::gather_files(&root, &all_files);
        warn_failures(&gathered);
        let gathered_context = render_prompt_context(&gathered);

        let template = config
            .template
            .as_ref()
            .map(fs::read_to_string)
            .transpose()
            .context("Failed to read template file")?;

        println!("Refining documentation with feedback...");

        let readme = ai
            .refine_documentation(
                &existing_readme,
                &architecture,
                &gathered_context,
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
    let analysis_config = config.load_analysis_config(&root)?;
    if let Some(path) = config.resolve_analysis_config_path(&root) {
        println!("Using analysis config {}", path.display());
    }

    let existing_cache: Option<CacheEntry<ScholarReport>> = Path::new(cache_path)
        .exists()
        .then(|| fs::read_to_string(cache_path).ok())
        .flatten()
        .and_then(|data| serde_json::from_str(&data).ok());

    let cached_file_hashes: HashMap<String, FileCacheEntry> = existing_cache
        .as_ref()
        .map(|c| c.file_hashes.clone())
        .unwrap_or_default();

    let (project_hash, current_file_hashes) = DiscoveryEngine::compute_file_hashes_with_config(
        &root,
        &cached_file_hashes,
        &analysis_config,
    )?;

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

    let all_files = DiscoveryEngine::list_project_file_paths_with_config(&root, &analysis_config);
    let total_files = all_files.len();

    if total_files == 0 {
        if config.resolve_analysis_config_path(&root).is_some()
            && analysis_config.has_active_filters()
        {
            eprintln!("No files matched the active analysis config.");
        } else {
            eprintln!("The file tree is empty. Nothing to document.");
        }
        return Ok(());
    }

    println!("Skeletonizing {} files...", total_files);

    let compact_gathered = DiscoveryEngine::gather_files(&root, &all_files);

    warn_failures(&compact_gathered);

    let compact_context = render_compact_context(&compact_gathered);
    if compact_context.trim().is_empty() {
        eprintln!("No file content could be gathered.");
        return Ok(());
    }

    println!("  Processed {} files.", compact_gathered.files.len());

    println!("Building dependency graph...");
    let dep_graph =
        DependencyGraph::build_with_analysis_config(&root, &all_files, &analysis_config);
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

    println!("The scout is reading the code...");

    let scout_report = ai
        .scout_repository(&compact_context, &ranking_summary)
        .await?;

    println!(
        "Scout identified {} critical files.",
        scout_report.critical_files.len()
    );

    let critical_gathered = DiscoveryEngine::gather_files(&root, &scout_report.critical_files);

    warn_failures(&critical_gathered);

    let critical_context = render_prompt_context(&critical_gathered);
    if critical_context.trim().is_empty() {
        eprintln!("No critical file content could be gathered.");
        return Ok(());
    }

    for path in critical_gathered.processed_paths() {
        println!("  . {}", path);
    }

    let critical_set: HashSet<&str> = scout_report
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
        .analyze_architecture(&critical_context, &critical_ranking_summary)
        .await?;

    println!("Scholar summary:");
    println!("{}", architecture.summary);

    let template = config
        .template
        .as_ref()
        .map(fs::read_to_string)
        .transpose()
        .context("Failed to read template file")?;

    println!("Recording the lore...");

    let readme = ai
        .generate_documentation(&architecture, &critical_context, template.as_deref())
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
