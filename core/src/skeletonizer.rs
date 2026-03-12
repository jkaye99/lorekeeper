use anyhow::{Result, anyhow};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor};

struct QueryCache {
    language: Language,
    query: Query,
}

fn rust_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_rust::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(function_item) @cap (struct_item) @cap (enum_item) @cap (trait_item) @cap (impl_item) @cap",
        ).expect("Rust query failed to compile");
        QueryCache { language, query }
    })
}

fn py_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_python::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(class_definition) @cap (function_definition) @cap",
        )
        .expect("Python query failed to compile");
        QueryCache { language, query }
    })
}

pub struct Skeletonizer;

impl Skeletonizer {
    pub fn skeletonize(path: &Path, content: &str) -> Result<String> {
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

        let cache = match extension {
            "rs" => rust_cache(),
            "py" => py_cache(),
            _ => return Ok(content.to_string()),
        };

        let mut parser = Parser::new();
        parser
            .set_language(&cache.language)
            .map_err(|_| anyhow!("Tree-sitter language mismatch for .{}", extension))?;

        let tree = parser
            .parse(content, None)
            .ok_or_else(|| anyhow!("Failed to parse file: {:?}", path))?;

        let mut cursor = QueryCursor::new();
        cursor.set_max_start_depth(Some(1));

        let text_bytes = content.as_bytes();
        let mut matches = cursor.matches(&cache.query, tree.root_node(), text_bytes);

        let mut seen: HashSet<(usize, usize)> = HashSet::with_capacity(64);
        let mut skeleton = String::with_capacity(content.len() / 5);

        skeleton.push_str("// [SKETCH] Architectural skeleton of ");
        skeleton.push_str(&path.to_string_lossy());
        skeleton.push_str(" (implementation hidden)\n");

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
            let mut angle_depth = 0;
            let mut paren_depth = 0;
            let mut bracket_depth = 0;

            let mut in_string = false;
            let mut in_char = false;
            let mut escape = false;
            let mut in_line_comment = false;
            let mut in_block_comment = false;
            let mut ignore_until = 0;

            let mut body_brace_pos: Option<usize> = None;

            for (i, &b) in bytes.iter().enumerate() {
                if i < ignore_until {
                    continue;
                }

                if in_line_comment {
                    if b == b'\n' {
                        in_line_comment = false;
                    }
                    continue;
                }
                if in_block_comment {
                    if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                        in_block_comment = false;
                    }
                    continue;
                }
                if escape {
                    escape = false;
                    continue;
                }

                match b {
                    b'\\' => escape = true,
                    b'"' if !in_char => in_string = !in_string,
                    b'\'' if !in_string => {
                        // Lookahead to distinguish Rust lifetimes ('static) from char literals ('{')
                        for j in (i + 1)..std::cmp::min(i + 8, bytes.len()) {
                            if bytes[j] == b'\n' {
                                break;
                            }
                            if bytes[j] == b'\'' {
                                ignore_until = j + 1;
                                break;
                            }
                        }
                    }
                    b'/' if !in_string && !in_char => {
                        if i + 1 < bytes.len() {
                            if bytes[i + 1] == b'/' {
                                in_line_comment = true;
                            } else if bytes[i + 1] == b'*' {
                                in_block_comment = true;
                            }
                        }
                    }
                    b'<' if !in_string && !in_char => angle_depth += 1,
                    b'>' if !in_string && !in_char => angle_depth = (angle_depth - 1).max(0),
                    b'(' if !in_string && !in_char => paren_depth += 1,
                    b')' if !in_string && !in_char => paren_depth = (paren_depth - 1).max(0),
                    b'[' if !in_string && !in_char => bracket_depth += 1,
                    b']' if !in_string && !in_char => bracket_depth = (bracket_depth - 1).max(0),

                    b'{' if !in_string
                        && !in_char
                        && angle_depth == 0
                        && paren_depth == 0
                        && bracket_depth == 0 =>
                    {
                        body_brace_pos = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match body_brace_pos {
                Some(pos) => &node_text[..pos],
                None => node_text,
            };
            collapse_whitespace_and_format(sig.trim_end().trim_end_matches(';'), " { ... }")
        }

        "py" => {
            let mut paren_depth = 0;
            let mut bracket_depth = 0;
            let mut brace_depth = 0;
            let mut in_string = false;
            let mut string_char = '\0';
            let mut escape = false;
            let mut in_comment = false;
            let mut sig_end: Option<usize> = None;

            for (i, ch) in node_text.char_indices() {
                if in_comment {
                    if ch == '\n' {
                        in_comment = false;
                    }
                    continue;
                }
                if escape {
                    escape = false;
                    continue;
                }

                match ch {
                    '\\' => escape = true,
                    '#' if !in_string => in_comment = true,
                    '"' | '\'' => {
                        if !in_string {
                            in_string = true;
                            string_char = ch;
                        } else if string_char == ch {
                            in_string = false;
                        }
                    }
                    '(' if !in_string => paren_depth += 1,
                    ')' if !in_string => paren_depth -= 1,
                    '[' if !in_string => bracket_depth += 1,
                    ']' if !in_string => bracket_depth -= 1,
                    '{' if !in_string => brace_depth += 1,
                    '}' if !in_string => brace_depth -= 1,

                    ':' if !in_string
                        && paren_depth <= 0
                        && bracket_depth <= 0
                        && brace_depth <= 0 =>
                    {
                        sig_end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }

            let sig = match sig_end {
                Some(pos) => &node_text[..pos],
                None => node_text.lines().next().unwrap_or(""),
            };
            collapse_whitespace_and_format(sig, ": ...")
        }

        _ => String::new(),
    }
}

#[inline]
fn collapse_whitespace_and_format(sig: &str, suffix: &str) -> String {
    let mut collapsed = String::with_capacity(sig.len() + suffix.len() + 1);
    let mut first = true;

    for line in sig.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            if !first {
                collapsed.push(' ');
            }
            collapsed.push_str(trimmed);
            first = false;
        }
    }

    collapsed.push_str(suffix);
    collapsed
}
