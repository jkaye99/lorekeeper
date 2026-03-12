use anyhow::{Result, anyhow};
use std::collections::HashSet;
use std::path::Path;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor};

pub(crate) struct ParserEngine;

impl ParserEngine {
    pub fn skeletonize(path: &Path, content: &str) -> Result<String> {
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

        let (language, query_str): (Language, &str) = match extension {
            "rs" => (
                tree_sitter_rust::LANGUAGE.into(),
                "(function_item) @cap
                 (struct_item) @cap
                 (enum_item) @cap
                 (trait_item) @cap
                 (impl_item) @cap",
            ),
            "py" => (
                tree_sitter_python::LANGUAGE.into(),
                "(class_definition) @cap
                 (function_definition) @cap",
            ),
            _ => return Ok(content.to_string()),
        };

        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|_| anyhow!("Tree-sitter language version mismatch for .{}", extension))?;

        let tree = parser
            .parse(content, None)
            .ok_or_else(|| anyhow!("Failed to parse file: {:?}", path))?;

        let query = Query::new(&language, query_str)
            .map_err(|_| anyhow!("Invalid tree-sitter query for .{}", extension))?;

        let mut cursor = QueryCursor::new();
        cursor.set_max_start_depth(Some(1));

        let text_bytes = content.as_bytes();
        let mut matches = cursor.matches(&query, tree.root_node(), text_bytes);

        let mut seen: HashSet<(usize, usize)> = HashSet::new();

        let mut skeleton = String::new();
        skeleton.push_str(&format!(
            "// [SKETCH] Architectural skeleton of {} (implementation hidden)\n",
            path.display()
        ));

        matches.advance();
        while let Some(m) = matches.get() {
            for capture in m.captures.iter() {
                let node = capture.node;
                let range = (node.start_byte(), node.end_byte());

                if !seen.insert(range) {
                    continue;
                }

                if let Ok(node_text) = node.utf8_text(text_bytes) {
                    let sig = extract_signature(node_text, extension);
                    if !sig.is_empty() {
                        skeleton.push_str(&sig);
                        skeleton.push('\n');
                    }
                }
            }
            matches.advance();
        }

        if skeleton.lines().count() <= 1 {
            Ok(content.to_string())
        } else {
            Ok(skeleton)
        }
    }
}

fn extract_signature(node_text: &str, extension: &str) -> String {
    match extension {
        "rs" => {
            let bytes = node_text.as_bytes();
            let mut angle_depth: i32 = 0;
            let mut body_brace_pos: Option<usize> = None;

            for (i, &b) in bytes.iter().enumerate() {
                match b {
                    b'<' => angle_depth += 1,
                    b'>' => angle_depth = (angle_depth - 1).max(0),
                    b'{' if angle_depth == 0 => {
                        body_brace_pos = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match body_brace_pos {
                Some(pos) => node_text[..pos].trim_end(),
                // No brace — unit struct or type alias terminated with `;`
                None => node_text.trim_end().trim_end_matches(';'),
            };

            let collapsed = sig
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");

            format!("{} {{ ... }}", collapsed)
        }

        "py" => {
            let mut paren_depth: i32 = 0;
            let mut sig_end: Option<usize> = None;

            for (i, ch) in node_text.char_indices() {
                match ch {
                    '(' => paren_depth += 1,
                    ')' => paren_depth -= 1,
                    ':' if paren_depth == 0 => {
                        sig_end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match sig_end {
                Some(pos) => node_text[..pos].trim_end(),
                None => node_text.lines().next().unwrap_or("").trim_end(),
            };

            let collapsed = sig
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");

            format!("{}: ...", collapsed)
        }

        _ => String::new(),
    }
}
