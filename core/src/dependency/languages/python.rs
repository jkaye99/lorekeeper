use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

use crate::dependency::language::LanguageAnalyzer;
use crate::dependency::types::{ImportKind, RawImport};

struct PythonQueryCache {
    language: Language,
    query: Query,
}

fn cache() -> &'static PythonQueryCache {
    static CACHE: OnceLock<PythonQueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language: Language = tree_sitter_python::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(import_statement name: (_) @import)
             (import_from_statement module_name: (_) @import)",
        )
        .expect("Python dependency query failed to compile");
        PythonQueryCache { language, query }
    })
}

pub struct PythonAnalyzer;

impl LanguageAnalyzer for PythonAnalyzer {
    fn extensions(&self) -> &[&str] {
        &["py"]
    }

    fn extract_imports(&self, content: &str) -> Vec<RawImport> {
        let c = cache();
        let mut parser = Parser::new();
        if parser.set_language(&c.language).is_err() {
            return Vec::new();
        }

        let tree = match parser.parse(content, None) {
            Some(t) => t,
            None => return Vec::new(),
        };

        let text_bytes = content.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&c.query, tree.root_node(), text_bytes);

        let mut imports = Vec::new();
        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Ok(text) = capture.node.utf8_text(text_bytes) else {
                    continue;
                };

                let kind = if capture
                    .node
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
        imports
    }

    fn resolve_import(
        &self,
        import: &RawImport,
        importer_rel: &str,
        known_files: &HashSet<String>,
    ) -> Option<String> {
        let path = import.path.trim();

        let leading_dots = path.chars().take_while(|&c| c == '.').count();
        let clean = path.trim_start_matches('.');

        if clean.is_empty() {
            return None;
        }

        let base_dir = if leading_dots > 0 {
            let importer_dir = Path::new(importer_rel)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            let mut dir = PathBuf::from(&importer_dir);
            for _ in 0..leading_dots.saturating_sub(1) {
                dir = dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir);
            }
            dir.to_string_lossy().to_string()
        } else {
            String::new()
        };

        let as_path = clean.replace('.', "/");
        let candidates: &[String] = &if base_dir.is_empty() {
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
            .iter()
            .find(|c| known_files.contains(*c))
            .cloned()
    }
}
