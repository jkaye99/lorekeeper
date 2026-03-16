pub mod language;
pub mod languages;
pub mod types;

use std::collections::HashMap;
use std::path::Path;

use crate::dependency::language::{LanguageAnalyzer, default_analyzers};
pub use crate::dependency::types::{ImportKind, RawImport};

#[derive(Debug, Clone)]
pub struct FileDependencies {
    pub file: String,
    pub raw_imports: Vec<RawImport>,
    pub resolved: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ComponentInfo {
    pub members: Vec<String>,
    pub total_in_degree: usize,
    pub size: usize,
    pub score: usize,
}

#[derive(Debug, Clone)]
pub struct DependencyGraph {
    pub edges: HashMap<String, Vec<String>>,
    pub details: HashMap<String, FileDependencies>,
}

impl DependencyGraph {
    pub fn build(root: &Path, files: &[String]) -> Self {
        let analyzers = default_analyzers();
        Self::build_with(root, files, &analyzers)
    }

    pub fn build_with(
        root: &Path,
        files: &[String],
        analyzers: &[Box<dyn LanguageAnalyzer>],
    ) -> Self {
        use rayon::prelude::*;

        let known_files: std::collections::HashSet<String> = files
            .iter()
            .map(|f| f.trim_start_matches("./").to_string())
            .collect();

        let results: Vec<(String, FileDependencies)> = files
            .par_iter()
            .filter_map(|file_str| {
                let rel = file_str.trim_start_matches("./");
                let abs = root.join(rel);

                let ext = abs.extension().and_then(|s| s.to_str()).unwrap_or("");

                let analyzer = analyzers.iter().find(|a| a.extensions().contains(&ext))?;

                let content = std::fs::read_to_string(&abs).ok()?;
                let raw_imports = analyzer.extract_imports(&content);

                let resolved = raw_imports
                    .iter()
                    .filter_map(|imp| analyzer.resolve_import(imp, rel, &known_files))
                    .collect::<Vec<_>>();

                Some((
                    rel.to_string(),
                    FileDependencies {
                        file: rel.to_string(),
                        raw_imports,
                        resolved,
                    },
                ))
            })
            .collect();

        let mut edges = HashMap::with_capacity(results.len());
        let mut details = HashMap::with_capacity(results.len());

        for (rel, file_deps) in results {
            edges.insert(rel.clone(), file_deps.resolved.clone());
            details.insert(rel, file_deps);
        }

        Self { edges, details }
    }

    pub fn in_degree(&self, file: &str) -> usize {
        let norm = file.trim_start_matches("./");
        self.edges
            .values()
            .filter(|deps| deps.iter().any(|d| d == norm))
            .count()
    }

    pub fn out_degree(&self, file: &str) -> usize {
        let norm = file.trim_start_matches("./");
        self.edges.get(norm).map(|d| d.len()).unwrap_or(0)
    }

    pub fn most_imported(&self, top_n: usize) -> Vec<(String, usize)> {
        let mut scored: Vec<(String, usize)> = self
            .edges
            .keys()
            .map(|f| (f.clone(), self.in_degree(f)))
            .collect();
        scored.sort_by(|a, b| b.1.cmp(&a.1));
        scored.truncate(top_n);
        scored
    }

    pub fn dependencies_of(&self, file: &str) -> &[String] {
        let norm = file.trim_start_matches("./");
        self.edges.get(norm).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn dependents_of(&self, file: &str) -> Vec<String> {
        let norm = file.trim_start_matches("./");
        self.edges
            .iter()
            .filter(|(_, deps)| deps.iter().any(|d| d == norm))
            .map(|(f, _)| f.clone())
            .collect()
    }

    pub fn leaf_files(&self) -> Vec<String> {
        self.edges
            .iter()
            .filter(|(_, deps)| deps.is_empty())
            .filter(|(file, _)| self.in_degree(file) > 0)
            .map(|(f, _)| f.clone())
            .collect()
    }

    pub fn isolated_files(&self) -> Vec<String> {
        self.edges
            .iter()
            .filter(|(file, deps)| deps.is_empty() && self.in_degree(file) == 0)
            .map(|(f, _)| f.clone())
            .collect()
    }

    pub fn strongly_connected_components(&self) -> Vec<Vec<String>> {
        let nodes: Vec<&String> = {
            let mut v: Vec<&String> = self.edges.keys().collect();
            v.sort();
            v
        };

        let node_index: HashMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .map(|(i, &name)| (name.as_str(), i))
            .collect();

        let n = nodes.len();
        let mut index_counter = 0usize;
        let mut stack: Vec<usize> = Vec::new();
        let mut on_stack = vec![false; n];
        let mut indices: Vec<Option<usize>> = vec![None; n];
        let mut lowlinks = vec![0usize; n];
        let mut sccs: Vec<Vec<String>> = Vec::new();

        for start in 0..n {
            if indices[start].is_some() {
                continue;
            }

            let mut call_stack: Vec<(usize, usize)> = vec![(start, 0)];

            while let Some((v, neighbour_idx)) = call_stack.last_mut() {
                let v = *v;

                if indices[v].is_none() {
                    indices[v] = Some(index_counter);
                    lowlinks[v] = index_counter;
                    index_counter += 1;
                    stack.push(v);
                    on_stack[v] = true;
                }

                let neighbors: Vec<usize> = self
                    .edges
                    .get(nodes[v].as_str())
                    .map(|deps| {
                        deps.iter()
                            .filter_map(|d| node_index.get(d.as_str()).copied())
                            .collect()
                    })
                    .unwrap_or_default();

                if *neighbor_idx < neighbors.len() {
                    let w = neighbors[*neighbor_idx];
                    *neighbor_idx += 1;

                    if indices[w].is_none() {
                        call_stack.push((w, 0));
                    } else if on_stack[w] {
                        lowlinks[v] = lowlinks[v].min(indices[w].unwrap());
                    }
                } else {
                    call_stack.pop();

                    if let Some(&(parent, _)) = call_stack.last() {
                        lowlinks[parent] = lowlinks[parent].min(lowlinks[v]);
                    }

                    if lowlinks[v] == indices[v].unwrap() {
                        let mut component = Vec::new();
                        loop {
                            let w = stack.pop().unwrap();
                            on_stack[w] = false;
                            component.push(nodes[w].clone());
                            if w == v {
                                break;
                            }
                        }
                        sccs.push(component);
                    }
                }
            }
        }

        sccs
    }

    pub fn ranked_components(&self, top_n: usize) -> Vec<ComponentInfo> {
        let mut components: Vec<ComponentInfo> = self
            .strongly_connected_components()
            .into_iter()
            .map(|members| {
                let total_in_degree = members.iter().map(|f| self.in_degree(f)).sum();
                let size = members.len();
                ComponentInfo {
                    members,
                    total_in_degree,
                    size,
                    score: total_in_degree + size,
                }
            })
            .collect();

        components.sort_by(|a, b| b.score.cmp(&a.score));
        components.truncate(top_n);
        components
    }
}
