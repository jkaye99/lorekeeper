use anyhow::{Result, anyhow};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceLanguage {
    Rust,
    Python,
    Unknown,
}

impl SourceLanguage {
    fn item_suffix(self) -> &'static str {
        match self {
            SourceLanguage::Rust => " { ... }",
            SourceLanguage::Python => ": ...",
            SourceLanguage::Unknown => "",
        }
    }

    fn container_open(self) -> &'static str {
        match self {
            SourceLanguage::Rust => " {",
            SourceLanguage::Python => ":",
            SourceLanguage::Unknown => "",
        }
    }

    fn container_close(self) -> Option<&'static str> {
        match self {
            SourceLanguage::Rust => Some("}"),
            SourceLanguage::Python => None,
            SourceLanguage::Unknown => None,
        }
    }

    fn is_container(self, node_kind: &str) -> bool {
        match self {
            SourceLanguage::Rust => matches!(node_kind, "impl_item" | "trait_item"),
            SourceLanguage::Python => node_kind == "class_definition",
            SourceLanguage::Unknown => false,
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
            SourceLanguage::Unknown => false,
        }
    }

    fn sig_end_byte(self, body: Node) -> usize {
        match self {
            SourceLanguage::Rust => body.start_byte(),
            SourceLanguage::Python => body
                .prev_sibling()
                .map(|n| n.start_byte())
                .unwrap_or(body.start_byte()),
            SourceLanguage::Unknown => body.start_byte(),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    // Rust
    Function,
    Struct,
    Enum,
    Trait,
    Impl,
    Const,
    Static,
    TypeAlias,
    // Python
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

#[derive(Debug, Clone)]
pub struct SkeletonItem {
    pub name: String,
    pub signature: String,
    pub kind: ItemKind,
    pub range: (usize, usize),
    pub children: Vec<SkeletonItem>,
}

#[derive(Debug)]
pub struct Skeleton {
    pub path: String,
    pub items: Vec<SkeletonItem>,
    is_skeletonized: bool,
    lang: SourceLanguage,
}

impl Skeleton {
    pub fn is_skeletonized(&self) -> bool {
        self.is_skeletonized
    }

    pub fn to_prompt_string(&self) -> String {
        let mut out = String::with_capacity(
            self.items
                .iter()
                .map(|i| i.signature.len() + 64)
                .sum::<usize>()
                + 80,
        );

        out.push_str("// [SKETCH] Architectural skeleton of ");
        out.push_str(&self.path);
        out.push_str(" (implementation hidden)\n");

        for item in &self.items {
            if item.children.is_empty() {
                out.push_str(&item.signature);
                out.push('\n');
            } else {
                out.push_str(&item.signature);
                out.push_str(self.lang.container_open());
                out.push('\n');

                for child in &item.children {
                    out.push_str("    ");
                    out.push_str(&child.signature);
                    out.push('\n');
                }

                if let Some(close) = self.lang.container_close() {
                    out.push_str(close);
                    out.push('\n');
                }
            }
        }

        out
    }

    pub fn to_compact_string(&self) -> String {
        if !self.is_skeletonized {
            return format!("// [UNSUPPORTED] {}\n", self.path);
        }

        let mut by_kind: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();

        for item in &self.items {
            let kind_label = match item.kind {
                ItemKind::Function => "fn",
                ItemKind::Struct => "struct",
                ItemKind::Enum => "enum",
                ItemKind::Trait => "trait",
                ItemKind::Impl => "impl",
                ItemKind::Const => "const",
                ItemKind::Static => "static",
                ItemKind::TypeAlias => "type",
                ItemKind::Class => "class",
            };
            by_kind
                .entry(kind_label)
                .or_default()
                .push(item.name.as_str());
        }

        let mut out = String::with_capacity(self.path.len() + 64);
        out.push_str("// [COMPACT] ");
        out.push_str(&self.path);
        out.push('\n');

        for (kind, names) in &by_kind {
            let named: Vec<&str> = names.iter().copied().filter(|n| !n.is_empty()).collect();
            if named.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "//   {:<8} {}\n",
                format!("{}:", kind),
                named.join(", ")
            ));
        }

        out
    }

    fn empty(path: &Path, lang: SourceLanguage) -> Self {
        Self {
            path: path.to_string_lossy().to_string(),
            items: Vec::new(),
            is_skeletonized: false,
            lang,
        }
    }
}

pub fn skeletonize(path: &Path, content: &str) -> Result<Skeleton> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

    let cache = match extension {
        "rs" => rust_cache(),
        "py" => py_cache(),
        _ => return Ok(Skeleton::empty(path, SourceLanguage::Unknown)),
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
    let mut items: Vec<SkeletonItem> = Vec::new();

    while let Some(m) = matches.next() {
        for capture in m.captures {
            let node = capture.node;
            let range = (node.start_byte(), node.end_byte());

            if !seen.insert(range) {
                continue;
            }

            if let Some(item) = build_item(node, text_bytes, cache.lang) {
                items.push(item);
            }
        }
    }

    if items.is_empty() {
        return Ok(Skeleton::empty(path, cache.lang));
    }

    Ok(Skeleton {
        path: path.to_string_lossy().to_string(),
        items,
        is_skeletonized: true,
        lang: cache.lang,
    })
}

fn build_item(node: Node, source: &[u8], lang: SourceLanguage) -> Option<SkeletonItem> {
    if node.kind() == "decorated_definition" {
        let inner = node.child_by_field_name("definition")?;
        return build_item(inner, source, lang);
    }

    let kind = ItemKind::from_node_kind(node.kind());
    let range = (node.start_byte(), node.end_byte());

    let name = node
        .child_by_field_name("name")
        .or_else(|| node.child_by_field_name("type"))
        .and_then(|n| n.utf8_text(source).ok())
        .unwrap_or("")
        .to_string();

    if lang.is_container(node.kind()) {
        let body = find_body(node)?;
        let sig_end = lang.sig_end_byte(body);
        let header_raw = std::str::from_utf8(&source[node.start_byte()..sig_end]).ok()?;
        let signature = collapse_lines(header_raw.trim_end());

        let mut children = Vec::new();
        let mut walk = body.walk();
        for child in body.children(&mut walk) {
            if lang.is_function(child.kind()) {
                if let Some(method) = build_item(child, source, lang) {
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
        })
    } else {
        let signature = node_signature(node, source, lang)?;
        Some(SkeletonItem {
            name,
            signature,
            kind,
            range,
            children: Vec::new(),
        })
    }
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

fn collapse_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut first = true;
    for line in s.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            if !first {
                out.push(' ');
            }
            out.push_str(trimmed);
            first = false;
        }
    }
    out
}

#[inline]
fn collapse_and_format(sig: &str, suffix: &str) -> String {
    let mut collapsed = collapse_lines(sig);
    collapsed.push_str(suffix);
    collapsed
}
