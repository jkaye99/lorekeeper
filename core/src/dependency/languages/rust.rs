use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

use crate::dependency::language::LanguageAnalyzer;
use crate::dependency::types::{ImportKind, RawImport};

struct RustQueryCache {
    language: Language,
    query: Query,
    import_idx: u32,
    mod_idx: u32,
}

fn cache() -> &'static RustQueryCache {
    static CACHE: OnceLock<RustQueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language: Language = tree_sitter_rust::LANGUAGE.into();
        let query = Query::new(
            &language,
            r#"
            (use_declaration
              argument: (_) @import)

            (mod_item
              name: (identifier) @mod)
            "#,
        )
        .expect("Rust dependency query failed to compile");

        let import_idx = query.capture_index_for_name("import").unwrap();
        let mod_idx = query.capture_index_for_name("mod").unwrap();

        RustQueryCache {
            language,
            query,
            import_idx,
            mod_idx,
        }
    })
}

pub struct RustAnalyzer;

impl RustAnalyzer {
    fn parent_dir(file_rel: &str) -> String {
        Path::new(file_rel)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    fn module_dir(file_rel: &str) -> String {
        let path = Path::new(file_rel);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");

        if matches!(stem, "mod" | "lib" | "main") {
            path.parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            if parent.is_empty() {
                stem.to_string()
            } else {
                format!("{parent}/{stem}")
            }
        }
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

        if let Some(pos) = components.iter().rposition(|&c| c == "src") {
            return components[..=pos].join("/");
        }

        "src".to_string()
    }

    fn candidates_from_segments(segments: &[&str], base: &str) -> Vec<PathBuf> {
        if segments.is_empty() {
            return Vec::new();
        }

        let base_path = PathBuf::from(base);
        let mut candidates = Vec::new();

        for end in (1..=segments.len()).rev() {
            let dir_segs = &segments[..end.saturating_sub(1)];
            let file_seg = segments[end - 1];

            let mut dir = base_path.clone();
            for seg in dir_segs {
                dir = dir.join(seg);
            }

            candidates.push(dir.join(format!("{file_seg}.rs")));
            candidates.push(dir.join(file_seg).join("mod.rs"));
        }

        candidates
    }
}

impl LanguageAnalyzer for RustAnalyzer {
    fn extensions(&self) -> &[&str] {
        &["rs"]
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

        let mut imports = Vec::new();

        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Ok(text) = capture.node.utf8_text(text_bytes) else {
                    continue;
                };

                if capture.index == c.mod_idx {
                    let is_inline = capture
                        .node
                        .parent()
                        .map(|p| p.child_by_field_name("body").is_some())
                        .unwrap_or(false);

                    if !is_inline {
                        imports.push(RawImport {
                            path: format!("mod::{text}"),
                            kind: ImportKind::Use,
                        });
                    }
                } else if capture.index == c.import_idx {
                    imports.push(RawImport {
                        path: text.to_string(),
                        kind: ImportKind::Use,
                    });
                }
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
        let clean = import
            .path
            .split(" as ")
            .next()
            .unwrap_or(&import.path)
            .trim_end_matches("::*")
            .trim();

        let segments: Vec<&str> = clean.split("::").collect();

        let candidates = match segments.first().copied()? {
            "mod" => {
                let dir = Self::module_dir(importer_rel);
                Self::candidates_from_segments(&segments[1..], &dir)
            }
            "crate" => {
                let src = Self::crate_src_dir(importer_rel);
                Self::candidates_from_segments(&segments[1..], &src)
            }
            "super" => {
                let mod_dir = Self::module_dir(importer_rel);
                let up = Self::parent_dir(&mod_dir);
                Self::candidates_from_segments(&segments[1..], &up)
            }
            "self" => {
                let dir = Self::module_dir(importer_rel);
                Self::candidates_from_segments(&segments[1..], &dir)
            }
            _ => return None, // External crate or unsupported path form.
        };

        candidates
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .find(|candidate| known_files.contains(candidate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_known_files() -> HashSet<String> {
        let mut files = HashSet::new();
        files.insert("src/foo.rs".to_string());
        files.insert("src/foo/mod.rs".to_string());
        files.insert("src/foo/bar.rs".to_string());
        files.insert("src/foo/bar/mod.rs".to_string());
        files.insert("src/pkg/helper.rs".to_string());
        files.insert("src/pkg/util.rs".to_string());
        files.insert("src/pkg/sub/helper.rs".to_string());
        files.insert("src/pkg/sub/mod.rs".to_string());
        files.insert("src/helper.rs".to_string());
        files
    }

    fn analyze_and_resolve(content: &str, importer_rel: &str) -> Vec<String> {
        let analyzer = RustAnalyzer;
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
    fn extract_use_imports() {
        let analyzer = RustAnalyzer;
        let imports = analyzer.extract_imports("use crate::foo::bar;\n");

        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].path, "crate::foo::bar");
        assert!(matches!(imports[0].kind, ImportKind::Use));
    }

    #[test]
    fn extract_external_mod_declaration_as_dependency_candidate() {
        let analyzer = RustAnalyzer;
        let imports = analyzer.extract_imports("mod helper;\n");

        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].path, "mod::helper");
        assert!(matches!(imports[0].kind, ImportKind::Use));
    }

    #[test]
    fn inline_mod_does_not_create_dependency_candidate() {
        let analyzer = RustAnalyzer;
        let imports = analyzer.extract_imports("mod helper { fn run() {} }\n");

        assert!(imports.is_empty());
    }

    #[test]
    fn crate_import_resolves_precisely() {
        let content = "use crate::foo::bar;";
        let resolved = analyze_and_resolve(content, "src/main.rs");
        assert_eq!(resolved, vec!["src/foo/bar.rs"]);
    }

    #[test]
    fn crate_import_falls_back_from_symbol_to_module_file() {
        let content = "use crate::foo::bar::Baz;";
        let resolved = analyze_and_resolve(content, "src/main.rs");
        assert_eq!(resolved, vec!["src/foo/bar.rs"]);
    }

    #[test]
    fn crate_import_can_resolve_to_mod_or_file_preferring_file() {
        let content = "use crate::foo;";
        let resolved = analyze_and_resolve(content, "src/main.rs");

        // Because both src/foo.rs and src/foo/mod.rs are present in this fixture,
        // the candidate order intentionally prefers the file form first.
        assert_eq!(resolved, vec!["src/foo.rs"]);
    }

    #[test]
    fn self_import_in_root_style_module_resolves_relative_to_current_dir() {
        let content = "use self::helper::Thing;";
        let resolved = analyze_and_resolve(content, "src/pkg/mod.rs");
        assert_eq!(resolved, vec!["src/pkg/helper.rs"]);
    }

    #[test]
    fn super_import_in_root_style_module_resolves_relative_to_parent_dir() {
        let content = "use super::helper::Thing;";
        let resolved = analyze_and_resolve(content, "src/pkg/sub/mod.rs");
        assert_eq!(resolved, vec!["src/pkg/helper.rs"]);
    }

    #[test]
    fn mod_declaration_in_root_style_module_resolves_relative_to_current_dir() {
        let content = "mod helper;";
        let resolved = analyze_and_resolve(content, "src/pkg/mod.rs");
        assert_eq!(resolved, vec!["src/pkg/helper.rs"]);
    }

    #[test]
    fn super_import_in_standard_file_resolves_relative_to_parent_dir() {
        let content = "use super::helper::Thing;";
        let resolved = analyze_and_resolve(content, "src/pkg/util.rs");
        assert_eq!(resolved, vec!["src/pkg/helper.rs"]);
    }

    #[test]
    fn mod_declaration_in_standard_file_resolves_to_subdirectory() {
        let analyzer = RustAnalyzer;
        let mut known_files = setup_known_files();
        known_files.insert("src/pkg/util/helper.rs".to_string());

        let raw_imports = analyzer.extract_imports("mod helper;");
        let mut resolved: Vec<_> = raw_imports
            .iter()
            .filter_map(|imp| analyzer.resolve_import(imp, "src/pkg/util.rs", &known_files))
            .collect();

        resolved.sort();
        assert_eq!(resolved, vec!["src/pkg/util/helper.rs"]);
    }

    #[test]
    fn self_import_in_standard_file_resolves_to_subdirectory() {
        let analyzer = RustAnalyzer;
        let mut known_files = setup_known_files();
        known_files.insert("src/pkg/util/helper.rs".to_string());

        let raw_imports = analyzer.extract_imports("use self::helper::Thing;");
        let mut resolved: Vec<_> = raw_imports
            .iter()
            .filter_map(|imp| analyzer.resolve_import(imp, "src/pkg/util.rs", &known_files))
            .collect();

        resolved.sort();
        assert_eq!(resolved, vec!["src/pkg/util/helper.rs"]);
    }

    #[test]
    fn glob_import_resolves_to_base_module() {
        let content = "use crate::foo::bar::*;";
        let resolved = analyze_and_resolve(content, "src/main.rs");
        assert_eq!(resolved, vec!["src/foo/bar.rs"]);
    }

    #[test]
    fn alias_import_resolves_underlying_module() {
        let content = "use crate::foo::bar as baz;";
        let resolved = analyze_and_resolve(content, "src/main.rs");
        assert_eq!(resolved, vec!["src/foo/bar.rs"]);
    }

    #[test]
    fn external_crate_import_is_ignored() {
        let content = "use serde::Serialize;";
        let resolved = analyze_and_resolve(content, "src/main.rs");
        assert!(resolved.is_empty());
    }

    #[test]
    fn module_dir_for_root_style_files_is_parent_directory() {
        assert_eq!(RustAnalyzer::module_dir("src/main.rs"), "src");
        assert_eq!(RustAnalyzer::module_dir("src/lib.rs"), "src");
        assert_eq!(RustAnalyzer::module_dir("src/pkg/mod.rs"), "src/pkg");
    }

    #[test]
    fn module_dir_for_standard_files_is_parent_plus_file_stem() {
        assert_eq!(RustAnalyzer::module_dir("src/pkg/util.rs"), "src/pkg/util");
        assert_eq!(RustAnalyzer::module_dir("util.rs"), "util");
    }

    #[test]
    fn crate_src_dir_uses_nearest_enclosing_src() {
        assert_eq!(RustAnalyzer::crate_src_dir("src/main.rs"), "src");
        assert_eq!(RustAnalyzer::crate_src_dir("src/pkg/mod.rs"), "src");
        assert_eq!(
            RustAnalyzer::crate_src_dir("crates/core/src/lib.rs"),
            "crates/core/src"
        );
    }

    #[test]
    fn crate_src_dir_falls_back_to_src_when_missing() {
        assert_eq!(RustAnalyzer::crate_src_dir("lib.rs"), "src");
        assert_eq!(RustAnalyzer::crate_src_dir("pkg/mod.rs"), "src");
    }

    #[test]
    fn candidates_from_segments_progressively_shortens_paths() {
        let candidates = RustAnalyzer::candidates_from_segments(&["foo", "bar", "Baz"], "src");

        let rendered: Vec<_> = candidates
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();

        assert_eq!(
            rendered,
            vec![
                "src/foo/bar/Baz.rs",
                "src/foo/bar/Baz/mod.rs",
                "src/foo/bar.rs",
                "src/foo/bar/mod.rs",
                "src/foo.rs",
                "src/foo/mod.rs",
            ]
        );
    }

    #[test]
    fn parent_dir_returns_empty_for_root_file() {
        assert_eq!(RustAnalyzer::parent_dir("main.rs"), "");
    }

    #[test]
    fn parent_dir_returns_relative_directory_for_nested_file() {
        assert_eq!(RustAnalyzer::parent_dir("src/pkg/mod.rs"), "src/pkg");
    }
}
