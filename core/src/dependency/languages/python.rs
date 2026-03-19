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
            r#"
            (import_statement
              name: (_) @import)

            (import_from_statement
              module_name: (_) @module
              name: (_)? @name)
            "#,
        )
        .expect("Python dependency query failed to compile");

        PythonQueryCache { language, query }
    })
}

pub struct PythonAnalyzer;

impl PythonAnalyzer {
    fn clean_import_name(name: &str) -> &str {
        name.split_whitespace().next().unwrap_or(name)
    }

    fn relative_base_prefix(importer_rel: &str, leading_dots: usize) -> Option<String> {
        if leading_dots == 0 {
            return Some(String::new());
        }

        let ancestor = Path::new(importer_rel).ancestors().nth(leading_dots)?;
        let ancestor_str = ancestor.to_string_lossy();

        if ancestor_str.is_empty() {
            Some(String::new())
        } else {
            Some(format!("{ancestor_str}/"))
        }
    }

    fn module_candidates(base_prefix: &str, module_path: &str) -> [String; 2] {
        let as_path = module_path.replace('.', "/");
        [
            format!("{base_prefix}{as_path}.py"),
            format!("{base_prefix}{as_path}/__init__.py"),
        ]
    }

    fn push_from_imports(imports: &mut Vec<RawImport>, module: &str, names: &[&str]) {
        if names.is_empty() {
            imports.push(RawImport {
                path: module.to_string(),
                kind: ImportKind::FromImport,
            });
            return;
        }

        for name in names {
            let clean_name = Self::clean_import_name(name);
            let combined = if module.ends_with('.') {
                format!("{module}{clean_name}")
            } else {
                format!("{module}.{clean_name}")
            };

            imports.push(RawImport {
                path: combined,
                kind: ImportKind::FromImport,
            });
        }
    }
}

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

        let Some(tree) = parser.parse(content, None) else {
            return Vec::new();
        };

        let text_bytes = content.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&c.query, tree.root_node(), text_bytes);
        let capture_names = c.query.capture_names();

        let mut imports = Vec::new();

        while let Some(m) = matches.next() {
            let mut import_text: Option<&str> = None;
            let mut module_text: Option<&str> = None;
            let mut names: Vec<&str> = Vec::new();

            for capture in m.captures {
                let capture_name = capture_names[capture.index as usize];
                let Ok(text) = capture.node.utf8_text(text_bytes) else {
                    continue;
                };

                match capture_name {
                    "import" => import_text = Some(text),
                    "module" => module_text = Some(text),
                    "name" => names.push(text),
                    _ => {}
                }
            }

            if let Some(path) = import_text {
                imports.push(RawImport {
                    path: path.to_string(),
                    kind: ImportKind::Import,
                });
                continue;
            }

            if let Some(module) = module_text {
                Self::push_from_imports(&mut imports, module, &names);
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
        let raw_path = import.path.trim();

        let leading_dots = raw_path.chars().take_while(|&c| c == '.').count();
        let clean = raw_path.trim_start_matches('.');

        if clean.is_empty() {
            return None;
        }

        let base_prefix = Self::relative_base_prefix(importer_rel, leading_dots)?;

        let mut current_module = clean;

        while !current_module.is_empty() {
            for candidate in Self::module_candidates(&base_prefix, current_module) {
                if known_files.contains(&candidate) {
                    return Some(candidate);
                }
            }

            match current_module.rfind('.') {
                Some(idx) => current_module = &current_module[..idx],
                None => break,
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_known_files() -> HashSet<String> {
        let mut files = HashSet::new();
        files.insert("util.py".to_string());
        files.insert("pkg/__init__.py".to_string());
        files.insert("pkg/util.py".to_string());
        files.insert("pkg/models.py".to_string());
        files.insert("pkg/sub/__init__.py".to_string());
        files.insert("pkg/sub/thing.py".to_string());
        files
    }

    fn analyze_and_resolve(content: &str, importer_rel: &str) -> Vec<String> {
        let analyzer = PythonAnalyzer;
        let known_files = setup_known_files();
        let raw_imports = analyzer.extract_imports(content);

        let mut resolved: Vec<_> = raw_imports
            .iter()
            .filter_map(|imp| analyzer.resolve_import(imp, importer_rel, &known_files))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        resolved.sort();
        resolved
    }

    #[test]
    fn relative_base_import_resolves_to_sibling_module() {
        let content = "from . import models";
        let resolved = analyze_and_resolve(content, "pkg/app.py");
        assert_eq!(resolved, vec!["pkg/models.py"]);
    }

    #[test]
    fn absolute_from_import_resolves_precisely() {
        let content = "from pkg import util";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/util.py"]);
    }

    #[test]
    fn nested_absolute_from_import_resolves_precisely() {
        let content = "from pkg.sub import thing";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/sub/thing.py"]);
    }

    #[test]
    fn member_import_falls_back_to_base_module_file() {
        let content = "from pkg.util import MyClass";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/util.py"]);
    }

    #[test]
    fn multi_import_resolves_each_member() {
        let content = "from pkg import models, util";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/models.py", "pkg/util.py"]);
    }

    #[test]
    fn alias_import_resolves_underlying_module() {
        let content = "from pkg import util as u";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/util.py"]);
    }

    #[test]
    fn bare_absolute_import_stays_conservative() {
        let content = "import util";
        let resolved = analyze_and_resolve(content, "pkg/app.py");
        assert_eq!(resolved, vec!["util.py"]);
    }

    #[test]
    fn deep_relative_import_walks_up_package_hierarchy() {
        let content = "from .. import util";
        let resolved = analyze_and_resolve(content, "pkg/sub/app.py");
        assert_eq!(resolved, vec!["pkg/util.py"]);
    }

    #[test]
    fn too_shallow_relative_import_fails_safely() {
        let content = "from ... import util";
        let resolved = analyze_and_resolve(content, "pkg/app.py");
        assert!(resolved.is_empty());
    }

    #[test]
    fn wildcard_import_resolves_to_package_init_when_available() {
        let content = "from pkg.sub import *";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/sub/__init__.py"]);
    }

    #[test]
    fn multiline_parenthesized_import_resolves_all_members() {
        let content = r#"from pkg import (
            models,
            util
        )"#;
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/models.py", "pkg/util.py"]);
    }

    #[test]
    fn plain_multi_import_resolves_each_import_independently() {
        let content = "import util, pkg.util";
        let resolved = analyze_and_resolve(content, "other/app.py");
        assert_eq!(resolved, vec!["pkg/util.py", "util.py"]);
    }

    #[test]
    fn extract_imports_keeps_from_imports_precise() {
        let analyzer = PythonAnalyzer;
        let imports = analyzer.extract_imports("from pkg import util");

        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].path, "pkg.util");
        assert!(matches!(imports[0].kind, ImportKind::FromImport));
    }
}
