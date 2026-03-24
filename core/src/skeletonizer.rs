use anyhow::{Result, anyhow};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

use crate::diagnostics::{Diagnostic, DiagnosticCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceLanguage {
    Rust,
    Python,
}

impl SourceLanguage {
    fn item_suffix(self) -> &'static str {
        match self {
            SourceLanguage::Rust => " { ... }",
            SourceLanguage::Python => ": ...",
        }
    }

    fn is_container(self, node_kind: &str) -> bool {
        match self {
            SourceLanguage::Rust => matches!(node_kind, "impl_item" | "trait_item"),
            SourceLanguage::Python => node_kind == "class_definition",
        }
    }

    fn is_function(self, node_kind: &str) -> bool {
        match self {
            SourceLanguage::Rust => {
                matches!(node_kind, "function_item" | "function_signature_item")
            }
            SourceLanguage::Python => {
                matches!(node_kind, "function_definition" | "decorated_definition")
            }
        }
    }

    fn sig_end_byte(self, body: Node) -> usize {
        match self {
            SourceLanguage::Rust => body.start_byte(),
            SourceLanguage::Python => body
                .prev_sibling()
                .map(|n| n.start_byte())
                .unwrap_or(body.start_byte()),
        }
    }
}

struct QueryCache {
    language: Language,
    query: Query,
    lang: SourceLanguage,
}

fn rust_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_rust::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(function_item) @cap
             (struct_item) @cap
             (enum_item) @cap
             (trait_item) @cap
             (impl_item) @cap
             (const_item) @cap
             (static_item) @cap
             (type_item) @cap",
        )
        .expect("Rust query failed to compile");
        QueryCache {
            language,
            query,
            lang: SourceLanguage::Rust,
        }
    })
}

fn py_cache() -> &'static QueryCache {
    static CACHE: OnceLock<QueryCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let language = tree_sitter_python::LANGUAGE.into();
        let query = Query::new(
            &language,
            "(class_definition) @cap
             (function_definition) @cap
             (decorated_definition) @cap",
        )
        .expect("Python query failed to compile");
        QueryCache {
            language,
            query,
            lang: SourceLanguage::Python,
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkeletonStatus {
    Unsupported,
    ParseFailed,
    NoItems,
    Skeletonized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Const,
    Static,
    TypeAlias,
    Class,
}

impl ItemKind {
    fn from_node_kind(kind: &str) -> Self {
        match kind {
            "function_item" | "function_definition" | "function_signature_item" => {
                ItemKind::Function
            }
            "struct_item" => ItemKind::Struct,
            "enum_item" => ItemKind::Enum,
            "trait_item" => ItemKind::Trait,
            "impl_item" => ItemKind::Impl,
            "const_item" => ItemKind::Const,
            "static_item" => ItemKind::Static,
            "type_item" => ItemKind::TypeAlias,
            "class_definition" => ItemKind::Class,
            _ => ItemKind::Function,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterInfo {
    pub name: String,
    pub annotation: Option<String>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkeletonItem {
    pub name: String,
    pub signature: String,
    pub kind: ItemKind,
    pub range: (usize, usize),
    pub children: Vec<SkeletonItem>,
    pub decorators: Vec<String>,

    pub qualified_name: Option<String>,
    pub parameters: Vec<ParameterInfo>,
    pub return_annotation: Option<String>,
    pub bases: Vec<String>,
    pub visibility: Option<String>,
    pub is_async: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skeleton {
    pub path: String,
    pub items: Vec<SkeletonItem>,
    pub status: SkeletonStatus,
}

impl Skeleton {
    pub fn is_skeletonized(&self) -> bool {
        self.status == SkeletonStatus::Skeletonized
    }

    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        match self.status {
            SkeletonStatus::Skeletonized => Vec::new(),
            SkeletonStatus::Unsupported => vec![
                Diagnostic::warning(DiagnosticCode::UnsupportedLanguage, "Unsupported skeleton")
                    .with_path(self.path.clone()),
            ],
            SkeletonStatus::ParseFailed => vec![
                Diagnostic::error(DiagnosticCode::ParseFailed, "Skeleton parse failed")
                    .with_path(self.path.clone()),
            ],
            SkeletonStatus::NoItems => vec![
                Diagnostic::warning(DiagnosticCode::NoItems, "No structural items found")
                    .with_path(self.path.clone()),
            ],
        }
    }

    fn empty(path: &Path, status: SkeletonStatus) -> Self {
        Self {
            path: path.to_string_lossy().to_string(),
            items: Vec::new(),
            status,
        }
    }
}

pub fn skeletonize(path: &Path, content: &str) -> Result<Skeleton> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

    let cache = match extension {
        "rs" => rust_cache(),
        "py" => py_cache(),
        _ => return Ok(Skeleton::empty(path, SkeletonStatus::Unsupported)),
    };

    let mut parser = Parser::new();
    parser
        .set_language(&cache.language)
        .map_err(|_| anyhow!("Tree-sitter language mismatch for .{}", extension))?;

    let tree = match parser.parse(content, None) {
        Some(t) => t,
        None => return Ok(Skeleton::empty(path, SkeletonStatus::ParseFailed)),
    };

    let mut cursor = QueryCursor::new();
    cursor.set_max_start_depth(Some(1));

    let text_bytes = content.as_bytes();
    let mut matches = cursor.matches(&cache.query, tree.root_node(), text_bytes);

    let mut seen: HashSet<(usize, usize)> = HashSet::with_capacity(64);
    let mut items: Vec<SkeletonItem> = Vec::new();

    while let Some(m) = matches.next() {
        for capture in m.captures {
            let node = capture.node;
            let range = if node.kind() == "decorated_definition" {
                match node.child_by_field_name("definition") {
                    Some(inner) => (inner.start_byte(), inner.end_byte()),
                    None => (node.start_byte(), node.end_byte()),
                }
            } else {
                (node.start_byte(), node.end_byte())
            };

            if !seen.insert(range) {
                continue;
            }

            if let Some(item) = build_item(node, text_bytes, cache.lang, None) {
                items.push(item);
            }
        }
    }

    if items.is_empty() {
        return Ok(Skeleton::empty(path, SkeletonStatus::NoItems));
    }

    Ok(Skeleton {
        path: path.to_string_lossy().to_string(),
        items,
        status: SkeletonStatus::Skeletonized,
    })
}

fn build_item(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    parent_qualified_name: Option<&str>,
) -> Option<SkeletonItem> {
    build_item_with_decorators(node, source, lang, Vec::new(), parent_qualified_name)
}

fn build_item_with_decorators(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    inherited_decorators: Vec<String>,
    parent_qualified_name: Option<&str>,
) -> Option<SkeletonItem> {
    if node.kind() == "decorated_definition" {
        let mut decorators = inherited_decorators;
        decorators.extend(extract_decorators(node, source));

        let inner = node.child_by_field_name("definition")?;
        return build_item_with_decorators(inner, source, lang, decorators, parent_qualified_name);
    }

    let kind = ItemKind::from_node_kind(node.kind());
    let range = (node.start_byte(), node.end_byte());

    let name = node
        .child_by_field_name("name")
        .or_else(|| node.child_by_field_name("type"))
        .and_then(|n| n.utf8_text(source).ok())
        .unwrap_or("")
        .trim()
        .to_string();

    let raw_header = header_text(node, source, lang)?;
    let qualified_name = compute_qualified_name(parent_qualified_name, &name);
    let parameters = extract_parameters(node, source, lang, &kind, &raw_header);
    let return_annotation = extract_return_annotation(node, source, lang, &kind, &raw_header);
    let bases = extract_bases(node, source, lang, &kind, &raw_header);
    let visibility = infer_visibility(&name, &raw_header, lang);
    let is_async = infer_is_async(node, &raw_header, lang);

    if lang.is_container(node.kind()) {
        let body = find_body(node)?;
        let sig_end = lang.sig_end_byte(body);
        let header_raw = std::str::from_utf8(&source[node.start_byte()..sig_end]).ok()?;
        let signature = collapse_lines(header_raw.trim_end());

        let mut children = Vec::new();
        let mut walk = body.walk();
        for child in body.children(&mut walk) {
            if lang.is_function(child.kind()) {
                if let Some(method) = build_item(child, source, lang, qualified_name.as_deref()) {
                    children.push(method);
                }
            }
        }

        Some(SkeletonItem {
            name,
            signature,
            kind,
            range,
            children,
            decorators: inherited_decorators,
            qualified_name,
            parameters,
            return_annotation,
            bases,
            visibility,
            is_async,
        })
    } else {
        let signature = node_signature(node, source, lang)?;
        Some(SkeletonItem {
            name,
            signature,
            kind,
            range,
            children: Vec::new(),
            decorators: inherited_decorators,
            qualified_name,
            parameters,
            return_annotation,
            bases,
            visibility,
            is_async,
        })
    }
}

fn extract_decorators(node: Node, source: &[u8]) -> Vec<String> {
    let mut decorators = Vec::new();
    let mut cursor = node.walk();

    for child in node.children(&mut cursor) {
        if child.kind() == "decorator" {
            if let Ok(text) = child.utf8_text(source) {
                decorators.push(text.trim().to_string());
            }
        }
    }

    decorators
}

fn node_signature(node: Node, source: &[u8], lang: SourceLanguage) -> Option<String> {
    if let Some(body) = find_body(node) {
        let sig_end = lang.sig_end_byte(body);
        let raw = std::str::from_utf8(&source[node.start_byte()..sig_end]).ok()?;
        let sig = collapse_lines(raw.trim_end());

        if lang == SourceLanguage::Python {
            if let Some(doc) = extract_docstring(body, source) {
                return Some(format!("{}:\n    {}\n    ...", sig, doc));
            }
        }

        Some(collapse_and_format(&sig, lang.item_suffix()))
    } else {
        let full = node.utf8_text(source).ok()?;
        Some(collapse_lines(full.trim()))
    }
}

fn extract_docstring(body: Node, source: &[u8]) -> Option<String> {
    let mut cursor = body.walk();
    let first_stmt = body.children(&mut cursor).next()?;

    if first_stmt.kind() != "expression_statement" {
        return None;
    }

    let string_node = {
        let mut c = first_stmt.walk();
        first_stmt.children(&mut c).find(|n| n.kind() == "string")?
    };

    let raw = string_node.utf8_text(source).ok()?;

    let inner = raw
        .trim_start_matches("\"\"\"")
        .trim_start_matches("'''")
        .trim_start_matches('"')
        .trim_start_matches('\'');

    let first_line = inner.lines().map(|l| l.trim()).find(|l| !l.is_empty())?;

    let quote = if raw.starts_with("\"\"\"") || raw.starts_with("'''") {
        "\"\"\""
    } else {
        "\""
    };

    let clean = first_line
        .trim_end_matches("\"\"\"")
        .trim_end_matches("'''")
        .trim_end_matches('"')
        .trim_end_matches('\'')
        .trim_end_matches('.')
        .trim();

    if clean.is_empty() {
        return None;
    }

    Some(format!("{}{}...{}", quote, clean, quote))
}

fn find_body(node: Node) -> Option<Node> {
    if let Some(body) = node.child_by_field_name("body") {
        return Some(body);
    }

    let mut cursor = node.walk();
    node.children(&mut cursor).find(|c| {
        matches!(
            c.kind(),
            "field_declaration_list" | "ordered_field_declaration_list" | "enum_variant_list"
        )
    })
}

fn header_text(node: Node, source: &[u8], lang: SourceLanguage) -> Option<String> {
    if let Some(body) = find_body(node) {
        let sig_end = lang.sig_end_byte(body);
        let raw = std::str::from_utf8(&source[node.start_byte()..sig_end]).ok()?;
        return Some(raw.trim_end().to_string());
    }

    let full = node.utf8_text(source).ok()?;
    Some(full.trim().to_string())
}

fn compute_qualified_name(parent: Option<&str>, name: &str) -> Option<String> {
    if name.is_empty() {
        return parent.map(str::to_string);
    }

    match parent {
        Some(prefix) if !prefix.is_empty() => Some(format!("{prefix}.{name}")),
        _ => Some(name.to_string()),
    }
}

fn infer_visibility(name: &str, raw_header: &str, lang: SourceLanguage) -> Option<String> {
    match lang {
        SourceLanguage::Rust => {
            let trimmed = raw_header.trim_start();
            if trimmed.starts_with("pub ") || trimmed.starts_with("pub(") {
                Some("public".to_string())
            } else {
                Some("private".to_string())
            }
        }
        SourceLanguage::Python => {
            if name.is_empty() {
                None
            } else if name.starts_with('_') {
                Some("private".to_string())
            } else {
                Some("public".to_string())
            }
        }
    }
}

fn infer_is_async(node: Node, raw_header: &str, lang: SourceLanguage) -> bool {
    match lang {
        SourceLanguage::Python => {
            let trimmed = raw_header.trim_start();
            trimmed.starts_with("async def ")
        }
        SourceLanguage::Rust => {
            if has_named_descendant(node, "async") {
                return true;
            }

            let trimmed = raw_header.trim_start();
            if trimmed.starts_with("async fn ") {
                return true;
            }

            if let Some(rest) = trimmed.strip_prefix("pub ") {
                return rest.starts_with("async fn ");
            }

            if let Some(rest) = trimmed.strip_prefix("pub(") {
                if let Some(after_visibility) =
                    rest.split_once(')').map(|(_, tail)| tail.trim_start())
                {
                    return after_visibility.starts_with("async fn ");
                }
            }

            false
        }
    }
}

fn extract_parameters(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    kind: &ItemKind,
    raw_header: &str,
) -> Vec<ParameterInfo> {
    if !matches!(kind, ItemKind::Function) {
        return Vec::new();
    }

    let params = match lang {
        SourceLanguage::Rust => extract_rust_parameters(node, source),
        SourceLanguage::Python => extract_python_parameters(node, source),
    };

    if params.is_empty() {
        extract_parameters_from_header(raw_header, lang, kind)
    } else {
        params
    }
}

fn extract_rust_parameters(node: Node, source: &[u8]) -> Vec<ParameterInfo> {
    let Some(parameters_node) = node.child_by_field_name("parameters") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut cursor = parameters_node.walk();

    for child in parameters_node.named_children(&mut cursor) {
        match child.kind() {
            "self_parameter" => {
                if let Some(raw) = node_text(child, source) {
                    let trimmed = raw.trim().to_string();
                    out.push(ParameterInfo {
                        name: "self".to_string(),
                        annotation: if trimmed == "self" {
                            None
                        } else {
                            Some(trimmed)
                        },
                        default_value: None,
                    });
                }
            }
            "parameter" => {
                let name = child
                    .child_by_field_name("pattern")
                    .and_then(|n| node_text(n, source))
                    .or_else(|| {
                        child
                            .child_by_field_name("name")
                            .and_then(|n| node_text(n, source))
                    })
                    .or_else(|| node_text(child, source));

                if let Some(name) = name {
                    let annotation = child
                        .child_by_field_name("type")
                        .and_then(|n| node_text(n, source));

                    out.push(ParameterInfo {
                        name: name.trim().to_string(),
                        annotation: annotation.map(|s| s.trim().to_string()),
                        default_value: None,
                    });
                }
            }
            _ => {
                if let Some(raw) = node_text(child, source) {
                    if let Some(parsed) = parse_rust_parameter(&raw) {
                        out.push(parsed);
                    }
                }
            }
        }
    }

    out
}

fn extract_python_parameters(node: Node, source: &[u8]) -> Vec<ParameterInfo> {
    let Some(parameters_node) = node.child_by_field_name("parameters") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut cursor = parameters_node.walk();

    for child in parameters_node.named_children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                if let Some(name) = node_text(child, source) {
                    out.push(ParameterInfo {
                        name: name.trim().to_string(),
                        annotation: None,
                        default_value: None,
                    });
                }
            }
            "typed_parameter" => {
                let name = child
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, source))
                    .or_else(|| first_named_child_text(child, source, &["identifier"]));

                if let Some(name) = name {
                    let annotation = child
                        .child_by_field_name("type")
                        .and_then(|n| node_text(n, source));

                    out.push(ParameterInfo {
                        name: name.trim().to_string(),
                        annotation: annotation.map(|s| s.trim().to_string()),
                        default_value: None,
                    });
                }
            }
            "default_parameter" => {
                let name = child
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, source))
                    .or_else(|| first_named_child_text(child, source, &["identifier"]));

                if let Some(name) = name {
                    let default_value = child
                        .child_by_field_name("value")
                        .and_then(|n| node_text(n, source));

                    out.push(ParameterInfo {
                        name: name.trim().to_string(),
                        annotation: None,
                        default_value: default_value.map(|s| s.trim().to_string()),
                    });
                }
            }
            "typed_default_parameter" => {
                let name = child
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, source))
                    .or_else(|| first_named_child_text(child, source, &["identifier"]));

                if let Some(name) = name {
                    let annotation = child
                        .child_by_field_name("type")
                        .and_then(|n| node_text(n, source));
                    let default_value = child
                        .child_by_field_name("value")
                        .and_then(|n| node_text(n, source));

                    out.push(ParameterInfo {
                        name: name.trim().to_string(),
                        annotation: annotation.map(|s| s.trim().to_string()),
                        default_value: default_value.map(|s| s.trim().to_string()),
                    });
                }
            }
            _ => {
                if let Some(raw) = node_text(child, source) {
                    if let Some(parsed) = parse_python_parameter(&raw) {
                        out.push(parsed);
                    }
                }
            }
        }
    }

    out
}

fn extract_return_annotation(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    kind: &ItemKind,
    raw_header: &str,
) -> Option<String> {
    if !matches!(kind, ItemKind::Function) {
        return None;
    }

    if let Some(ret) = node.child_by_field_name("return_type") {
        if let Some(text) = node_text(ret, source) {
            let text = text.trim().to_string();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }

    extract_return_annotation_from_header(raw_header, lang, kind)
}

fn extract_bases(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    kind: &ItemKind,
    raw_header: &str,
) -> Vec<String> {
    match (lang, kind) {
        (SourceLanguage::Python, ItemKind::Class) => {
            if let Some(superclasses) = node.child_by_field_name("superclasses") {
                let mut out = Vec::new();
                let mut cursor = superclasses.walk();

                for child in superclasses.named_children(&mut cursor) {
                    if let Some(text) = node_text(child, source) {
                        let text = text.trim().to_string();
                        if !text.is_empty() {
                            out.push(text);
                        }
                    }
                }

                if !out.is_empty() {
                    return out;
                }
            }

            extract_bases_from_header(raw_header, lang, kind)
        }
        _ => extract_bases_from_header(raw_header, lang, kind),
    }
}

fn node_text(node: Node, source: &[u8]) -> Option<String> {
    node.utf8_text(source).ok().map(|s| s.to_string())
}

fn first_named_child_text(node: Node, source: &[u8], kinds: &[&str]) -> Option<String> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| kinds.contains(&child.kind()))
        .and_then(|child| node_text(child, source))
}

fn has_named_descendant(node: Node, target_kind: &str) -> bool {
    if node.kind() == target_kind {
        return true;
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if has_named_descendant(child, target_kind) {
            return true;
        }
    }

    false
}

fn extract_parenthesized_segment(raw_header: &str) -> Option<&str> {
    let start = raw_header.find('(')?;
    let end = find_matching_paren(raw_header)?;
    if end <= start {
        return None;
    }
    Some(&raw_header[start + 1..end])
}

fn find_matching_paren(raw_header: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut started = false;

    for (idx, ch) in raw_header.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                started = true;
            }
            ')' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if started && depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }

    None
}

fn split_top_level_commas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();

    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut angle = 0usize;

    let mut in_single_quote = false;
    let mut in_double_quote = false;
    let mut escaped = false;

    for ch in s.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }

        match ch {
            '\\' if in_single_quote || in_double_quote => {
                current.push(ch);
                escaped = true;
                continue;
            }
            '\'' if !in_double_quote => {
                in_single_quote = !in_single_quote;
                current.push(ch);
                continue;
            }
            '"' if !in_single_quote => {
                in_double_quote = !in_double_quote;
                current.push(ch);
                continue;
            }
            _ if in_single_quote || in_double_quote => {
                current.push(ch);
                continue;
            }
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '<' => angle += 1,
            '>' => angle = angle.saturating_sub(1),
            ',' if paren == 0 && bracket == 0 && brace == 0 && angle == 0 => {
                let piece = current.trim();
                if !piece.is_empty() {
                    out.push(piece.to_string());
                }
                current.clear();
                continue;
            }
            _ => {}
        }

        current.push(ch);
    }

    let piece = current.trim();
    if !piece.is_empty() {
        out.push(piece.to_string());
    }

    out
}

fn extract_parameters_from_header(
    raw_header: &str,
    lang: SourceLanguage,
    kind: &ItemKind,
) -> Vec<ParameterInfo> {
    if !matches!(kind, ItemKind::Function) {
        return Vec::new();
    }

    let Some(inner) = extract_parenthesized_segment(raw_header) else {
        return Vec::new();
    };

    split_top_level_commas(inner)
        .into_iter()
        .filter_map(|segment| match lang {
            SourceLanguage::Python => parse_python_parameter(&segment),
            SourceLanguage::Rust => parse_rust_parameter(&segment),
        })
        .collect()
}

fn extract_return_annotation_from_header(
    raw_header: &str,
    lang: SourceLanguage,
    kind: &ItemKind,
) -> Option<String> {
    if !matches!(kind, ItemKind::Function) {
        return None;
    }

    let end_paren = find_matching_paren(raw_header)?;
    let tail = raw_header[end_paren + 1..].trim();

    match lang {
        SourceLanguage::Rust | SourceLanguage::Python => tail
            .strip_prefix("->")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

fn extract_bases_from_header(
    raw_header: &str,
    lang: SourceLanguage,
    kind: &ItemKind,
) -> Vec<String> {
    match (lang, kind) {
        (SourceLanguage::Python, ItemKind::Class) => {
            let Some(inner) = extract_parenthesized_segment(raw_header) else {
                return Vec::new();
            };
            split_top_level_commas(inner)
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        }
        (SourceLanguage::Rust, ItemKind::Trait) => {
            let Some((_, bounds)) = raw_header.split_once(':') else {
                return Vec::new();
            };
            bounds
                .split('+')
                .map(|s| s.trim())
                .map(|s| s.trim_end_matches('{').trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        }
        (SourceLanguage::Rust, ItemKind::Impl) => {
            let trimmed = raw_header.trim();
            let Some(rest) = trimmed.strip_prefix("impl ") else {
                return Vec::new();
            };
            let Some((trait_part, _target)) = rest.split_once(" for ") else {
                return Vec::new();
            };
            let trait_name = trait_part.trim();
            if trait_name.is_empty() {
                Vec::new()
            } else {
                vec![trait_name.to_string()]
            }
        }
        _ => Vec::new(),
    }
}

fn parse_python_parameter(segment: &str) -> Option<ParameterInfo> {
    let trimmed = segment.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "/" {
        return None;
    }

    let (before_default, default_value) = match trimmed.split_once('=') {
        Some((lhs, rhs)) => (lhs.trim(), Some(rhs.trim().to_string())),
        None => (trimmed, None),
    };

    let (name, annotation) = match before_default.split_once(':') {
        Some((lhs, rhs)) => (lhs.trim().to_string(), Some(rhs.trim().to_string())),
        None => (before_default.to_string(), None),
    };

    if name.is_empty() {
        return None;
    }

    Some(ParameterInfo {
        name,
        annotation,
        default_value,
    })
}

fn parse_rust_parameter(segment: &str) -> Option<ParameterInfo> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.contains("self") && !trimmed.contains(':') {
        return Some(ParameterInfo {
            name: "self".to_string(),
            annotation: if trimmed == "self" {
                None
            } else {
                Some(trimmed.to_string())
            },
            default_value: None,
        });
    }

    let (name, annotation) = match trimmed.split_once(':') {
        Some((lhs, rhs)) => (lhs.trim().to_string(), Some(rhs.trim().to_string())),
        None => (trimmed.to_string(), None),
    };

    if name.is_empty() {
        return None;
    }

    Some(ParameterInfo {
        name,
        annotation,
        default_value: None,
    })
}

fn collapse_lines(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[inline]
fn collapse_and_format(sig: &str, suffix: &str) -> String {
    let mut collapsed = collapse_lines(sig);
    collapsed.push_str(suffix);
    collapsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn unsupported_extension_returns_empty_unskeletonized_result() {
        let skel = skeletonize(Path::new("notes.txt"), "hello world").unwrap();

        assert_eq!(skel.status, SkeletonStatus::Unsupported);
        assert!(!skel.is_skeletonized());
        assert!(skel.items.is_empty());

        let diagnostics = skel.diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, DiagnosticCode::UnsupportedLanguage);
    }

    #[test]
    fn rust_top_level_items_are_extracted_in_source_order() {
        let src = r#"
pub struct Config {
    value: i32,
}

fn helper() {}

const LIMIT: usize = 10;
"#;

        let skel = skeletonize(Path::new("config.rs"), src).unwrap();

        assert_eq!(skel.status, SkeletonStatus::Skeletonized);
        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 3);

        assert_eq!(skel.items[0].name, "Config");
        assert_eq!(skel.items[1].name, "helper");
        assert_eq!(skel.items[2].name, "LIMIT");

        assert!(matches!(skel.items[0].kind, ItemKind::Struct));
        assert!(matches!(skel.items[1].kind, ItemKind::Function));
        assert!(matches!(skel.items[2].kind, ItemKind::Const));

        assert!(skel.diagnostics().is_empty());
    }

    #[test]
    fn rust_impl_collects_child_methods_and_metadata() {
        let src = r#"
impl Config {
    pub async fn new(name: String) -> Self {
        Self {}
    }

    fn validate(&self, strict: bool) -> bool {
        true
    }
}
"#;

        let skel = skeletonize(Path::new("config.rs"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Impl));
        assert_eq!(item.name, "Config");
        assert_eq!(item.qualified_name.as_deref(), Some("Config"));
        assert_eq!(item.children.len(), 2);

        assert_eq!(item.children[0].name, "new");
        assert_eq!(
            item.children[0].qualified_name.as_deref(),
            Some("Config.new")
        );
        assert_eq!(item.children[0].visibility.as_deref(), Some("public"));
        assert!(item.children[0].is_async);
        assert_eq!(item.children[0].return_annotation.as_deref(), Some("Self"));
        assert_eq!(item.children[0].parameters.len(), 1);
        assert_eq!(item.children[0].parameters[0].name, "name");
        assert_eq!(
            item.children[0].parameters[0].annotation.as_deref(),
            Some("String")
        );

        assert_eq!(item.children[1].name, "validate");
        assert_eq!(
            item.children[1].qualified_name.as_deref(),
            Some("Config.validate")
        );
        assert_eq!(item.children[1].visibility.as_deref(), Some("private"));
        assert_eq!(item.children[1].parameters.len(), 2);
        assert_eq!(item.children[1].parameters[0].name, "self");
        assert_eq!(
            item.children[1].parameters[0].annotation.as_deref(),
            Some("&self")
        );
        assert_eq!(item.children[1].parameters[1].name, "strict");
        assert_eq!(item.children[1].return_annotation.as_deref(), Some("bool"));
    }

    #[test]
    fn rust_trait_collects_child_methods_and_bases() {
        let src = r#"
pub trait Runner: Send + Sync {
    fn run(&self);
    fn stop(&self);
}
"#;

        let skel = skeletonize(Path::new("runner.rs"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Trait));
        assert_eq!(item.name, "Runner");
        assert_eq!(item.visibility.as_deref(), Some("public"));
        assert_eq!(item.bases, vec!["Send".to_string(), "Sync".to_string()]);
        assert_eq!(item.children.len(), 2);
        assert_eq!(
            item.children[0].qualified_name.as_deref(),
            Some("Runner.run")
        );
        assert_eq!(
            item.children[1].qualified_name.as_deref(),
            Some("Runner.stop")
        );
    }

    #[test]
    fn python_class_collects_method_children_and_bases() {
        let src = r#"
class Service(BaseService, LoggingMixin):
    def run(self):
        pass

    def stop(self):
        pass
"#;

        let skel = skeletonize(Path::new("service.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Class));
        assert_eq!(item.name, "Service");
        assert_eq!(item.qualified_name.as_deref(), Some("Service"));
        assert_eq!(
            item.bases,
            vec!["BaseService".to_string(), "LoggingMixin".to_string()]
        );
        assert_eq!(item.children.len(), 2);
        assert_eq!(
            item.children[0].qualified_name.as_deref(),
            Some("Service.run")
        );
        assert_eq!(
            item.children[1].qualified_name.as_deref(),
            Some("Service.stop")
        );
    }

    #[test]
    fn python_decorated_definition_preserves_decorators_and_function_metadata() {
        let src = r#"
@login_required
@cached(ttl=60)
async def endpoint(user_id: int, include_hidden: bool = False) -> Response:
    pass
"#;

        let skel = skeletonize(Path::new("api.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Function));
        assert_eq!(item.name, "endpoint");
        assert_eq!(item.qualified_name.as_deref(), Some("endpoint"));
        assert_eq!(item.visibility.as_deref(), Some("public"));
        assert!(item.is_async);
        assert_eq!(item.return_annotation.as_deref(), Some("Response"));
        assert_eq!(item.parameters.len(), 2);
        assert_eq!(item.parameters[0].name, "user_id");
        assert_eq!(item.parameters[0].annotation.as_deref(), Some("int"));
        assert_eq!(item.parameters[1].name, "include_hidden");
        assert_eq!(item.parameters[1].default_value.as_deref(), Some("False"));

        assert_eq!(
            item.decorators,
            vec!["@login_required".to_string(), "@cached(ttl=60)".to_string()]
        );

        assert!(!item.signature.contains("@"));
    }

    #[test]
    fn python_docstring_first_line_is_included_in_function_signature() {
        let src = r#"
def compute():
    """Compute the current value.

    Extra detail that should not appear in the snippet.
    """
    return 1
"#;

        let skel = skeletonize(Path::new("compute.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let sig = &skel.items[0].signature;
        assert!(sig.contains("def compute()"));
        assert!(sig.contains("\"\"\"Compute the current value...\"\"\""));
        assert!(sig.contains("..."));
    }

    #[test]
    fn python_docstring_is_not_added_when_first_statement_is_not_string() {
        let src = r#"
def compute():
    x = 1
    """not a docstring"""
    return x
"#;

        let skel = skeletonize(Path::new("compute.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let sig = &skel.items[0].signature;
        assert!(sig.contains("def compute()"));
        assert!(!sig.contains("not a docstring"));
    }

    #[test]
    fn items_with_no_name_are_still_captured_in_structured_form() {
        let src = r#"
impl Example {
    fn a(&self) {}
}
"#;

        let skel = skeletonize(Path::new("example.rs"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);
        assert!(matches!(skel.items[0].kind, ItemKind::Impl));
        assert_eq!(skel.items[0].name, "Example");
    }

    #[test]
    fn supported_file_with_no_items_reports_no_items_status() {
        let skel = skeletonize(Path::new("empty.py"), "").unwrap();

        assert_eq!(skel.status, SkeletonStatus::NoItems);
        assert!(!skel.is_skeletonized());
        assert!(skel.items.is_empty());

        let diagnostics = skel.diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, DiagnosticCode::NoItems);
    }
}
