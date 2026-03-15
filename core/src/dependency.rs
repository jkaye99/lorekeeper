use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

struct QueryCache {
    language: Language,
    query: Query,
}

fn rust_dep_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_rust::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(use_declaration argument: (_) @import)
             (mod_item name: (identifier) @mod)",
        )
        .expect("Rust dependency query failed to compile");
        QueryCache { language, query }
    })
}

fn py_dep_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_python::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(import_statement name: (_) @import)
             (import_from_statement module_name: (_) @import)",
        )
        .expect("Python dependency query failed to compile");
        QueryCache { language, query }
    })
}

#[derive(Debug, Clone)]
pub struct RawImport {
    pub path: String,
    pub kind: ImportKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    Use,
    Import,
    FromImport,
}

#[derive(Debug, Clone)]
pub struct FileDependencies {
    pub file: String,
    pub raw_imports: Vec<RawImport>,
    pub resolved: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DependencyGraph {
    pub edges: HashMap<String, Vec<String>>,

    pub details: HashMap<String, FileDependencies>,
}

impl DependencyGraph {
    pub fn build(root: &Path, files: &[String]) -> Self {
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

                let content = std::fs::read_to_string(&abs).ok()?;
                let ext = abs.extension().and_then(|s| s.to_str()).unwrap_or("");

                let raw_imports = match ext {
                    "rs" => extract_rust_imports(&content),
                    "py" => extract_python_imports(&content),
                    _ => return None,
                };

                let resolved = raw_imports
                    .iter()
                    .filter_map(|imp| resolve_import(imp, rel, root, &known_files))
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

        let mut edges: HashMap<String, Vec<String>> = HashMap::with_capacity(results.len());
        let mut details: HashMap<String, FileDependencies> = HashMap::with_capacity(results.len());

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
        let mut all_files: Vec<String> = self.edges.keys().cloned().collect();
        all_files.sort();

        let mut scored: Vec<(String, usize)> = all_files
            .into_iter()
            .map(|f| {
                let deg = self.in_degree(&f);
                (f, deg)
            })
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
}

fn extract_rust_imports(content: &str) -> Vec<RawImport> {
    let cache = rust_dep_cache();
    let mut parser = Parser::new();
    if parser.set_language(&cache.language).is_err() {
        return Vec::new();
    }

    let tree = match parser.parse(content, None) {
        Some(t) => t,
        None => return Vec::new(),
    };

    let text_bytes = content.as_bytes();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&cache.query, tree.root_node(), text_bytes);

    let import_idx = cache.query.capture_index_for_name("import").unwrap_or(0);
    let mod_idx = cache.query.capture_index_for_name("mod").unwrap_or(1);

    let mut imports = Vec::new();
    while let Some(m) = matches.next() {
        for capture in m.captures {
            if let Ok(text) = capture.node.utf8_text(text_bytes) {
                if capture.index == mod_idx {
                    let is_inline = capture
                        .node
                        .parent()
                        .map(|p| p.child_by_field_name("body").is_some())
                        .unwrap_or(false);
                    if is_inline {
                        continue;
                    }
                    imports.push(RawImport {
                        path: format!("mod::{}", text),
                        kind: ImportKind::Use,
                    });
                } else if capture.index == import_idx {
                    imports.push(RawImport {
                        path: text.to_string(),
                        kind: ImportKind::Use,
                    });
                }
            }
        }
    }
    imports
}

fn extract_python_imports(content: &str) -> Vec<RawImport> {
    let cache = py_dep_cache();
    let mut parser = Parser::new();
    if parser.set_language(&cache.language).is_err() {
        return Vec::new();
    }

    let tree = match parser.parse(content, None) {
        Some(t) => t,
        None => return Vec::new(),
    };

    let text_bytes = content.as_bytes();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&cache.query, tree.root_node(), text_bytes);

    let mut imports = Vec::new();
    while let Some(m) = matches.next() {
        for capture in m.captures {
            let node = capture.node;
            if let Ok(text) = node.utf8_text(text_bytes) {
                let kind = if node
                    .parent()
                    .map(|p| p.kind() == "import_from_statement")
                    .unwrap_or(false)
                {
                    ImportKind::FromImport
                } else {
                    ImportKind::Import
                };
                imports.push(RawImport {
                    path: text.to_string(),
                    kind,
                });
            }
        }
    }
    imports
}

fn resolve_import(
    import: &RawImport,
    importer_rel: &str,
    root: &Path,
    known_files: &std::collections::HashSet<String>,
) -> Option<String> {
    match import.kind {
        ImportKind::Use => resolve_rust_import(&import.path, importer_rel, root, known_files),
        ImportKind::Import | ImportKind::FromImport => {
            resolve_python_import(&import.path, importer_rel, root, known_files)
        }
    }
}

fn resolve_rust_import(
    path: &str,
    importer_rel: &str,
    _root: &Path,
    known_files: &std::collections::HashSet<String>,
) -> Option<String> {
    let clean = path
        .split(" as ")
        .next()
        .unwrap_or(path)
        .trim_end_matches("::*")
        .trim();

    let segments: Vec<&str> = clean.split("::").collect();

    let candidates: Vec<PathBuf> = match segments.first()? {
        &"mod" => {
            let importer_dir = Path::new(importer_rel)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let rest: Vec<&str> = segments[1..].to_vec();
            rust_candidates_from_segments(&rest, &importer_dir)
        }
        &"crate" => {
            let crate_src = crate_src_dir(importer_rel);
            let rest: Vec<&str> = segments[1..].to_vec();
            rust_candidates_from_segments(&rest, &crate_src)
        }
        &"super" => {
            let importer_dir = Path::new(importer_rel)
                .parent()
                .and_then(|p| p.parent())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let rest: Vec<&str> = segments[1..].to_vec();
            rust_candidates_from_segments(&rest, &importer_dir)
        }
        &"self" => {
            let importer_dir = Path::new(importer_rel)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let rest: Vec<&str> = segments[1..].to_vec();
            rust_candidates_from_segments(&rest, &importer_dir)
        }
        _ => return None,
    };

    candidates
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .find(|c| known_files.contains(c))
}

fn crate_src_dir(importer_rel: &str) -> String {
    let path = Path::new(importer_rel);
    let mut components: Vec<&str> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();

    if components.len() > 1 {
        components.pop();
    }

    if let Some(src_pos) = components.iter().rposition(|&c| c == "src") {
        return components[..=src_pos].join("/");
    }

    "src".to_string()
}

fn rust_candidates_from_segments(segments: &[&str], base: &str) -> Vec<PathBuf> {
    if segments.is_empty() {
        return Vec::new();
    }

    let base_path = PathBuf::from(base);
    let mut candidates = Vec::new();

    for end in (1..=segments.len()).rev() {
        let dir_segments = &segments[..end.saturating_sub(1)];
        let file_segment = segments[end - 1];

        let mut dir = base_path.clone();
        for seg in dir_segments {
            dir = dir.join(seg);
        }

        candidates.push(dir.join(format!("{}.rs", file_segment)));
        candidates.push(dir.join(file_segment).join("mod.rs")); // legacy
    }

    candidates
}

fn resolve_python_import(
    path: &str,
    importer_rel: &str,
    _root: &Path,
    known_files: &std::collections::HashSet<String>,
) -> Option<String> {
    let importer_dir = Path::new(importer_rel)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let leading_dots = path.chars().take_while(|&c| c == '.').count();
    let clean = path.trim_start_matches('.');

    let base_dir = if leading_dots > 0 {
        let mut dir = PathBuf::from(&importer_dir);
        for _ in 0..leading_dots.saturating_sub(1) {
            dir = dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir);
        }
        dir.to_string_lossy().to_string()
    } else {
        String::new()
    };

    if clean.is_empty() {
        return None;
    }

    let as_path = clean.replace('.', "/");
    let candidates = if base_dir.is_empty() {
        vec![
            format!("{}.py", as_path),
            format!("{}/__init__.py", as_path),
        ]
    } else {
        vec![
            format!("{}/{}.py", base_dir, as_path),
            format!("{}/{}/__init__.py", base_dir, as_path),
        ]
    };

    candidates
        .into_iter()
        .find(|c| known_files.contains(c.as_str()))
}
