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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkeletonStatus {
    Unsupported,
    ParseFailed,
    NoItems,
    Skeletonized,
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
    pub decorators: Vec<String>,
}

#[derive(Debug)]
pub struct Skeleton {
    pub path: String,
    pub items: Vec<SkeletonItem>,
    pub status: SkeletonStatus,
    lang: SourceLanguage,
}

impl Skeleton {
    pub fn is_skeletonized(&self) -> bool {
        self.status == SkeletonStatus::Skeletonized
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
        if !self.is_skeletonized() {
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

    fn empty(path: &Path, lang: SourceLanguage, status: SkeletonStatus) -> Self {
        Self {
            path: path.to_string_lossy().to_string(),
            items: Vec::new(),
            status,
            lang,
        }
    }
}

pub fn skeletonize(path: &Path, content: &str) -> Result<Skeleton> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");

    let cache = match extension {
        "rs" => rust_cache(),
        "py" => py_cache(),
        _ => {
            return Ok(Skeleton::empty(
                path,
                SourceLanguage::Unknown,
                SkeletonStatus::Unsupported,
            ));
        }
    };

    let mut parser = Parser::new();
    parser
        .set_language(&cache.language)
        .map_err(|_| anyhow!("Tree-sitter language mismatch for .{}", extension))?;

    let tree = match parser.parse(content, None) {
        Some(t) => t,
        None => {
            return Ok(Skeleton::empty(
                path,
                cache.lang,
                SkeletonStatus::ParseFailed,
            ));
        }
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

            if let Some(item) = build_item(node, text_bytes, cache.lang) {
                items.push(item);
            }
        }
    }

    if items.is_empty() {
        return Ok(Skeleton::empty(path, cache.lang, SkeletonStatus::NoItems));
    }

    Ok(Skeleton {
        path: path.to_string_lossy().to_string(),
        items,
        status: SkeletonStatus::Skeletonized,
        lang: cache.lang,
    })
}

fn build_item(node: Node, source: &[u8], lang: SourceLanguage) -> Option<SkeletonItem> {
    build_item_with_decorators(node, source, lang, Vec::new())
}

fn build_item_with_decorators(
    node: Node,
    source: &[u8],
    lang: SourceLanguage,
    inherited_decorators: Vec<String>,
) -> Option<SkeletonItem> {
    if node.kind() == "decorated_definition" {
        let mut decorators = inherited_decorators;
        decorators.extend(extract_decorators(node, source));

        let inner = node.child_by_field_name("definition")?;
        return build_item_with_decorators(inner, source, lang, decorators);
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
            decorators: inherited_decorators,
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
        assert!(skel.to_compact_string().contains("[UNSUPPORTED]"));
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
    }

    #[test]
    fn rust_impl_collects_child_methods() {
        let src = r#"
impl Config {
    pub fn new() -> Self {
        Self {}
    }

    fn validate(&self) -> bool {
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
        assert_eq!(item.children.len(), 2);

        let child_names: Vec<_> = item.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(child_names, vec!["new", "validate"]);

        let child_sigs: Vec<_> = item.children.iter().map(|c| c.signature.as_str()).collect();
        assert!(child_sigs.iter().any(|s| s.contains("fn new")));
        assert!(child_sigs.iter().any(|s| s.contains("fn validate")));
    }

    #[test]
    fn rust_trait_collects_child_methods() {
        let src = r#"
pub trait Runner {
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
        assert_eq!(item.children.len(), 2);
        assert_eq!(item.children[0].name, "run");
        assert_eq!(item.children[1].name, "stop");
    }

    #[test]
    fn python_class_collects_method_children() {
        let src = r#"
class Service:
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
        assert_eq!(item.children.len(), 2);
        assert_eq!(item.children[0].name, "run");
        assert_eq!(item.children[1].name, "stop");
    }

    #[test]
    fn python_decorated_definition_preserves_decorators_without_changing_signature() {
        let src = r#"
@login_required
@cached(ttl=60)
def endpoint():
    pass
"#;

        let skel = skeletonize(Path::new("api.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Function));
        assert_eq!(item.name, "endpoint");
        assert_eq!(
            item.decorators,
            vec!["@login_required".to_string(), "@cached(ttl=60)".to_string()]
        );

        assert!(!item.signature.contains("@"));
        assert!(!skel.to_prompt_string().contains("@login_required"));
    }

    #[test]
    fn python_decorated_class_method_preserves_child_decorators() {
        let src = r#"
class Service:
    @retry(times=3)
    def run(self):
        pass
"#;

        let skel = skeletonize(Path::new("service.py"), src).unwrap();

        assert!(skel.is_skeletonized());
        assert_eq!(skel.items.len(), 1);

        let item = &skel.items[0];
        assert!(matches!(item.kind, ItemKind::Class));
        assert_eq!(item.name, "Service");
        assert_eq!(item.children.len(), 1);
        assert_eq!(item.children[0].name, "run");
        assert_eq!(
            item.children[0].decorators,
            vec!["@retry(times=3)".to_string()]
        );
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
    fn compact_output_groups_named_items_by_kind() {
        let src = r#"
class Service:
    pass

def helper():
    pass
"#;

        let skel = skeletonize(Path::new("service.py"), src).unwrap();
        let compact = skel.to_compact_string();

        assert!(compact.contains("[COMPACT] service.py"));
        assert!(compact.contains("class:"));
        assert!(compact.contains("Service"));
        assert!(compact.contains("fn:"));
        assert!(compact.contains("helper"));
    }

    #[test]
    fn prompt_output_renders_container_children() {
        let src = r#"
class Service:
    def run(self):
        pass
"#;

        let skel = skeletonize(Path::new("service.py"), src).unwrap();
        let prompt = skel.to_prompt_string();

        assert!(prompt.contains("[SKETCH] Architectural skeleton of service.py"));
        assert!(prompt.contains("class Service"));
        assert!(prompt.contains("def run"));
    }

    #[test]
    fn items_with_no_name_are_excluded_from_compact_listing() {
        let src = r#"
impl Example {
    fn a(&self) {}
}
"#;

        let skel = skeletonize(Path::new("example.rs"), src).unwrap();
        let compact = skel.to_compact_string();

        assert!(compact.contains("impl:"));
        assert!(compact.contains("Example"));
    }

    #[test]
    fn supported_file_with_no_items_reports_no_items_status() {
        let skel = skeletonize(Path::new("empty.py"), "").unwrap();

        assert_eq!(skel.status, SkeletonStatus::NoItems);
        assert!(!skel.is_skeletonized());
        assert!(skel.items.is_empty());
    }
}
