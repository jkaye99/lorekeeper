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
            "(use_declaration argument: (_) @import)
             (mod_item name: (identifier) @mod)",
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

                if capture.index == c.mod_idx {
                    let is_inline = capture
                        .node
                        .parent()
                        .map(|p| p.child_by_field_name("body").is_some())
                        .unwrap_or(false);
                    if !is_inline {
                        imports.push(RawImport {
                            path: format!("mod::{}", text),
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

        let candidates = match segments.first()? {
            &"mod" => {
                let dir = parent_dir(importer_rel);
                candidates_from_segments(&segments[1..], &dir)
            }
            &"crate" => {
                let src = crate_src_dir(importer_rel);
                candidates_from_segments(&segments[1..], &src)
            }
            &"super" => {
                let dir = parent_dir(importer_rel);
                let up = parent_dir(&dir);
                candidates_from_segments(&segments[1..], &up)
            }
            &"self" => {
                let dir = parent_dir(importer_rel);
                candidates_from_segments(&segments[1..], &dir)
            }
            _ => return None, // External crate.
        };

        candidates
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .find(|c| known_files.contains(c))
    }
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

        candidates.push(dir.join(format!("{}.rs", file_seg)));
        candidates.push(dir.join(file_seg).join("mod.rs"));
    }

    candidates
}

fn parent_dir(file_rel: &str) -> String {
    Path::new(file_rel)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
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
