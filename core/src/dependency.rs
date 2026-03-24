pub mod language;
pub mod languages;
pub mod types;

use std::collections::HashMap;
use std::path::Path;

use crate::config::AnalysisConfig;
use crate::dependency::language::{LanguageAnalyzer, default_analyzers};
pub use crate::dependency::types::{ImportKind, ImportResolutionStatus, RawImport, ResolvedImport};

#[derive(Debug, Clone)]
pub struct FileDependencies {
    pub file: String,
    pub raw_imports: Vec<RawImport>,
    pub resolved: Vec<String>,
    pub imports: Vec<ResolvedImport>,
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
        Self::build_with_config(root, files, &AnalysisConfig::default(), &analyzers)
    }

    pub fn build_with(
        root: &Path,
        files: &[String],
        analyzers: &[Box<dyn LanguageAnalyzer>],
    ) -> Self {
        Self::build_with_config(root, files, &AnalysisConfig::default(), analyzers)
    }

    pub fn build_with_analysis_config(
        root: &Path,
        files: &[String],
        config: &AnalysisConfig,
    ) -> Self {
        let analyzers = default_analyzers();
        Self::build_with_config(root, files, config, &analyzers)
    }

    pub fn build_with_config(
        root: &Path,
        files: &[String],
        config: &AnalysisConfig,
        analyzers: &[Box<dyn LanguageAnalyzer>],
    ) -> Self {
        use rayon::prelude::*;

        let eligible_files: Vec<String> = files
            .iter()
            .map(|f| f.trim_start_matches("./").to_string())
            .filter(|f| config.includes_path(f))
            .collect();

        let known_files: std::collections::HashSet<String> =
            eligible_files.iter().cloned().collect();

        let results: Vec<(String, FileDependencies)> = eligible_files
            .par_iter()
            .filter_map(|rel| {
                let abs = root.join(rel);

                let ext = abs.extension().and_then(|s| s.to_str()).unwrap_or("");

                let analyzer = analyzers.iter().find(|a| a.extensions().contains(&ext))?;

                let content = std::fs::read_to_string(&abs).ok()?;
                let raw_imports = analyzer.extract_imports(&content);

                let imports = raw_imports
                    .iter()
                    .map(|imp| {
                        let resolved_path = analyzer
                            .resolve_import(imp, rel, &known_files)
                            .filter(|path| config.includes_path(path));

                        let status = if resolved_path.is_some() {
                            ImportResolutionStatus::Resolved
                        } else {
                            ImportResolutionStatus::Unresolved
                        };

                        ResolvedImport {
                            raw_path: imp.path.clone(),
                            kind: imp.kind.clone(),
                            resolved_path,
                            status,
                        }
                    })
                    .collect::<Vec<_>>();

                let resolved = imports
                    .iter()
                    .filter_map(|imp| imp.resolved_path.clone())
                    .collect::<Vec<_>>();

                Some((
                    rel.to_string(),
                    FileDependencies {
                        file: rel.to_string(),
                        raw_imports,
                        resolved,
                        imports,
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

    pub fn details_of(&self, file: &str) -> Option<&FileDependencies> {
        let norm = file.trim_start_matches("./");
        self.details.get(norm)
    }

    pub fn imports_of(&self, file: &str) -> &[ResolvedImport] {
        let norm = file.trim_start_matches("./");
        self.details
            .get(norm)
            .map(|details| details.imports.as_slice())
            .unwrap_or(&[])
    }

    pub fn unresolved_imports_of(&self, file: &str) -> Vec<ResolvedImport> {
        let norm = file.trim_start_matches("./");
        self.details
            .get(norm)
            .map(|details| {
                details
                    .imports
                    .iter()
                    .filter(|imp| imp.status == ImportResolutionStatus::Unresolved)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn all_files(&self) -> Vec<String> {
        let mut files: Vec<String> = self.edges.keys().cloned().collect();
        files.sort();
        files
    }

    pub fn resolved_imports_of(&self, file: &str) -> Vec<ResolvedImport> {
        let norm = file.trim_start_matches("./");
        self.details
            .get(norm)
            .map(|details| {
                details
                    .imports
                    .iter()
                    .filter(|imp| imp.status == ImportResolutionStatus::Resolved)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn has_unresolved_imports(&self, file: &str) -> bool {
        !self.unresolved_imports_of(file).is_empty()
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

            while let Some((v, neighbor_idx)) = call_stack.last_mut() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn build_includes_only_supported_language_files() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("a.rs"), "use crate::b;\nfn a() {}").unwrap();
        fs::write(dir.path().join("b.rs"), "fn b() {}").unwrap();
        fs::write(dir.path().join("notes.txt"), "hello").unwrap();

        let files = vec![
            "a.rs".to_string(),
            "b.rs".to_string(),
            "notes.txt".to_string(),
        ];

        let graph = DependencyGraph::build(dir.path(), &files);

        assert!(graph.edges.contains_key("a.rs"));
        assert!(graph.edges.contains_key("b.rs"));
        assert!(!graph.edges.contains_key("notes.txt"));
    }

    #[test]
    fn rust_crate_use_is_resolved_to_local_file() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src").join("main.rs"),
            "use crate::util;\nfn main() {}\n",
        )
        .unwrap();
        fs::write(dir.path().join("src").join("util.rs"), "pub fn run() {}\n").unwrap();

        let files = vec!["src/main.rs".to_string(), "src/util.rs".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        assert_eq!(graph.out_degree("src/main.rs"), 1);
        assert_eq!(graph.in_degree("src/util.rs"), 1);
        assert_eq!(
            graph.dependencies_of("src/main.rs"),
            &["src/util.rs".to_string()]
        );
        assert_eq!(
            graph.dependents_of("src/util.rs"),
            vec!["src/main.rs".to_string()]
        );

        let imports = graph.imports_of("src/main.rs");
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].raw_path, "crate::util");
        assert_eq!(imports[0].resolved_path.as_deref(), Some("src/util.rs"));
        assert_eq!(imports[0].status, ImportResolutionStatus::Resolved);
    }

    #[test]
    fn rust_mod_item_is_treated_as_dependency_for_external_module_file() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src").join("main.rs"),
            "mod helper;\nfn main() {}\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src").join("helper.rs"),
            "pub fn run() {}\n",
        )
        .unwrap();

        let files = vec!["src/main.rs".to_string(), "src/helper.rs".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let details = graph.details_of("src/main.rs").unwrap();
        assert!(details.raw_imports.iter().any(|i| i.path == "mod::helper"));
        assert!(details.imports.iter().any(|i| {
            i.raw_path == "mod::helper"
                && i.status == ImportResolutionStatus::Resolved
                && i.resolved_path.as_deref() == Some("src/helper.rs")
        }));
        assert_eq!(
            graph.dependencies_of("src/main.rs"),
            &["src/helper.rs".to_string()]
        );
    }

    #[test]
    fn rust_inline_mod_is_not_counted_as_file_dependency() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src").join("main.rs"),
            "mod helper { pub fn run() {} }\nfn main() {}\n",
        )
        .unwrap();

        let files = vec!["src/main.rs".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let details = graph.details_of("src/main.rs").unwrap();
        assert!(details.raw_imports.is_empty());
        assert!(details.imports.is_empty());
        assert_eq!(graph.out_degree("src/main.rs"), 0);
    }

    #[test]
    fn python_relative_import_resolves_to_local_file() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("pkg")).unwrap();
        fs::write(
            dir.path().join("pkg").join("app.py"),
            "from . import models\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("pkg").join("models.py"),
            "class Model: pass\n",
        )
        .unwrap();

        let files = vec!["pkg/app.py".to_string(), "pkg/models.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);
        let deps = graph.dependencies_of("pkg/app.py");

        assert!(deps.contains(&"pkg/models.py".to_string()));

        let details = graph.details_of("pkg/app.py").unwrap();
        assert!(details.raw_imports.iter().any(|i| i.path == ".models"));
        assert!(details.imports.iter().any(|i| {
            i.raw_path == ".models"
                && i.status == ImportResolutionStatus::Resolved
                && i.resolved_path.as_deref() == Some("pkg/models.py")
        }));
    }

    #[test]
    fn python_bare_import_is_currently_not_resolved_package_relative() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("pkg")).unwrap();
        fs::write(dir.path().join("pkg").join("app.py"), "import util\n").unwrap();
        fs::write(dir.path().join("pkg").join("util.py"), "VALUE = 1\n").unwrap();

        let files = vec!["pkg/app.py".to_string(), "pkg/util.py".to_string()];

        let graph = DependencyGraph::build(dir.path(), &files);
        let deps = graph.dependencies_of("pkg/app.py");

        assert!(!deps.contains(&"pkg/util.py".to_string()));

        let details = graph.details_of("pkg/app.py").unwrap();
        assert!(details.raw_imports.iter().any(|i| i.path == "util"));
        assert!(
            details.imports.iter().any(|i| {
                i.raw_path == "util" && i.status == ImportResolutionStatus::Unresolved
            })
        );

        let unresolved = graph.unresolved_imports_of("pkg/app.py");
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].raw_path, "util");
    }

    #[test]
    fn external_imports_are_recorded_as_unresolved_but_dropped_from_resolved_dependencies() {
        let dir = tempdir().unwrap();

        fs::write(
            dir.path().join("app.py"),
            "import requests\nimport local_mod\n",
        )
        .unwrap();
        fs::write(dir.path().join("local_mod.py"), "VALUE = 1\n").unwrap();

        let files = vec!["app.py".to_string(), "local_mod.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let deps = graph.dependencies_of("app.py");
        assert_eq!(deps, &["local_mod.py".to_string()]);

        let unresolved = graph.unresolved_imports_of("app.py");
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].raw_path, "requests");
        assert_eq!(unresolved[0].status, ImportResolutionStatus::Unresolved);

        let imports = graph.imports_of("app.py");
        assert_eq!(imports.len(), 2);
    }

    #[test]
    fn leaf_and_isolated_files_are_reported_correctly() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("a.py"), "import b\n").unwrap();
        fs::write(dir.path().join("b.py"), "VALUE = 1\n").unwrap();
        fs::write(dir.path().join("c.py"), "VALUE = 2\n").unwrap();

        let files = vec!["a.py".to_string(), "b.py".to_string(), "c.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let mut leaf = graph.leaf_files();
        leaf.sort();
        assert_eq!(leaf, vec!["b.py".to_string()]);

        let mut isolated = graph.isolated_files();
        isolated.sort();
        assert_eq!(isolated, vec!["c.py".to_string()]);
    }

    #[test]
    fn strongly_connected_components_detects_cycle() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("x.py"), "import y\n").unwrap();
        fs::write(dir.path().join("y.py"), "import x\n").unwrap();
        fs::write(dir.path().join("z.py"), "VALUE = 1\n").unwrap();

        let files = vec!["x.py".to_string(), "y.py".to_string(), "z.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let mut sccs = graph.strongly_connected_components();
        for scc in &mut sccs {
            scc.sort();
        }
        sccs.sort();

        assert!(sccs.contains(&vec!["x.py".to_string(), "y.py".to_string()]));
        assert!(sccs.contains(&vec!["z.py".to_string()]));
    }

    #[test]
    fn ranked_components_orders_by_score_descending() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("a.py"), "import b\nimport c\n").unwrap();
        fs::write(dir.path().join("b.py"), "VALUE = 1\n").unwrap();
        fs::write(dir.path().join("c.py"), "VALUE = 2\n").unwrap();

        let files = vec!["a.py".to_string(), "b.py".to_string(), "c.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let ranked = graph.ranked_components(10);

        assert!(!ranked.is_empty());
        for window in ranked.windows(2) {
            assert!(window[0].score >= window[1].score);
        }
    }

    #[test]
    fn path_normalization_accepts_leading_dot_slash_for_queries() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("a.py"), "import b\n").unwrap();
        fs::write(dir.path().join("b.py"), "VALUE = 1\n").unwrap();

        let files = vec!["./a.py".to_string(), "./b.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        assert_eq!(graph.out_degree("./a.py"), 1);
        assert_eq!(graph.in_degree("./b.py"), 1);
        assert_eq!(graph.dependencies_of("./a.py"), &["b.py".to_string()]);
        assert_eq!(graph.dependents_of("./b.py"), vec!["a.py".to_string()]);

        let imports = graph.imports_of("./a.py");
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].resolved_path.as_deref(), Some("b.py"));
    }

    #[test]
    fn build_with_analysis_config_filters_out_excluded_paths() {
        let dir = tempdir().unwrap();

        fs::create_dir_all(dir.path().join("vendor")).unwrap();
        fs::write(dir.path().join("main.py"), "import vendor.lib\n").unwrap();
        fs::write(dir.path().join("vendor").join("lib.py"), "VALUE = 1\n").unwrap();

        let files = vec!["main.py".to_string(), "vendor/lib.py".to_string()];
        let config = AnalysisConfig {
            exclude_roots: vec!["vendor".to_string()],
            ..AnalysisConfig::default()
        };

        let graph = DependencyGraph::build_with_analysis_config(dir.path(), &files, &config);

        assert!(graph.edges.contains_key("main.py"));
        assert!(!graph.edges.contains_key("vendor/lib.py"));
        assert!(graph.dependencies_of("main.py").is_empty());
    }

    #[test]
    fn all_files_returns_sorted_file_list() {
        let dir = tempdir().unwrap();

        fs::write(dir.path().join("b.py"), "VALUE = 1\n").unwrap();
        fs::write(dir.path().join("a.py"), "import b\n").unwrap();

        let files = vec!["b.py".to_string(), "a.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        assert_eq!(
            graph.all_files(),
            vec!["a.py".to_string(), "b.py".to_string()]
        );
    }

    #[test]
    fn resolved_imports_of_and_has_unresolved_imports_work() {
        let dir = tempdir().unwrap();

        fs::write(
            dir.path().join("app.py"),
            "import requests\nimport local_mod\n",
        )
        .unwrap();
        fs::write(dir.path().join("local_mod.py"), "VALUE = 1\n").unwrap();

        let files = vec!["app.py".to_string(), "local_mod.py".to_string()];
        let graph = DependencyGraph::build(dir.path(), &files);

        let resolved = graph.resolved_imports_of("app.py");
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].resolved_path.as_deref(), Some("local_mod.py"));

        assert!(graph.has_unresolved_imports("app.py"));
        assert!(!graph.has_unresolved_imports("local_mod.py"));
    }
}
