use std::collections::BTreeMap;

use lorekeeper_core::{GatheredFile, ItemKind, Skeleton, StructuredGatherResult};

pub fn render_prompt_context(result: &StructuredGatherResult) -> String {
    render_context(result.files.iter().map(render_prompt_file))
}

pub fn render_compact_context(result: &StructuredGatherResult) -> String {
    render_context(result.files.iter().map(render_compact_file))
}

pub fn render_skeleton_prompt(skeleton: &Skeleton) -> String {
    let mut out = String::with_capacity(
        skeleton
            .items
            .iter()
            .map(|item| item.signature.len() + item.children.len() * 32 + 64)
            .sum::<usize>()
            + skeleton.path.len()
            + 64,
    );

    out.push_str("// [SKETCH] Architectural skeleton of ");
    out.push_str(&skeleton.path);
    out.push_str(" (implementation hidden)\n");

    for item in &skeleton.items {
        if item.children.is_empty() {
            out.push_str(&item.signature);
            out.push('\n');
            continue;
        }

        out.push_str(&item.signature);
        out.push_str(container_open(&item.kind));
        out.push('\n');

        for child in &item.children {
            out.push_str("    ");
            out.push_str(&child.signature);
            out.push('\n');
        }

        if let Some(close) = container_close(&item.kind) {
            out.push_str(close);
            out.push('\n');
        }
    }

    out
}

pub fn render_skeleton_compact(skeleton: &Skeleton) -> String {
    let mut by_kind: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

    for item in &skeleton.items {
        by_kind
            .entry(kind_label(&item.kind))
            .or_default()
            .push(item.name.as_str());
    }

    let mut out = String::with_capacity(skeleton.path.len() + 64);
    out.push_str("// [COMPACT] ");
    out.push_str(&skeleton.path);
    out.push('\n');

    for (kind, names) in &by_kind {
        let named: Vec<&str> = names
            .iter()
            .copied()
            .filter(|name| !name.is_empty())
            .collect();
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

fn render_prompt_file(file: &GatheredFile) -> Option<String> {
    let body = match file.skeleton.as_ref() {
        Some(skeleton) if skeleton.is_skeletonized() => render_skeleton_prompt(skeleton),
        _ => file.content.clone(),
    };

    Some(render_file_block(&file.path, &body))
}

fn render_compact_file(file: &GatheredFile) -> Option<String> {
    let body = match file.skeleton.as_ref() {
        Some(skeleton) if skeleton.is_skeletonized() => render_skeleton_compact(skeleton),
        _ => file.content.clone(),
    };

    Some(render_file_block(&file.path, &body))
}

fn render_context<I>(blocks: I) -> String
where
    I: Iterator<Item = Option<String>>,
{
    let blocks: Vec<String> = blocks.flatten().collect();
    let total_capacity: usize = blocks.iter().map(String::len).sum();

    let mut out = String::with_capacity(total_capacity);
    for block in blocks {
        out.push_str(&block);
    }

    out
}

fn render_file_block(path: &str, body: &str) -> String {
    let mut out = String::with_capacity(path.len() + body.len() + 24);
    out.push_str("\n--- FILE: ");
    out.push_str(path);
    out.push_str(" ---\n");
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn kind_label(kind: &ItemKind) -> &'static str {
    match kind {
        ItemKind::Function => "fn",
        ItemKind::Struct => "struct",
        ItemKind::Enum => "enum",
        ItemKind::Trait => "trait",
        ItemKind::Impl => "impl",
        ItemKind::Const => "const",
        ItemKind::Static => "static",
        ItemKind::TypeAlias => "type",
        ItemKind::Class => "class",
    }
}

fn container_open(kind: &ItemKind) -> &'static str {
    match kind {
        ItemKind::Impl | ItemKind::Trait => " {",
        ItemKind::Class => ":",
        _ => "",
    }
}

fn container_close(kind: &ItemKind) -> Option<&'static str> {
    match kind {
        ItemKind::Impl | ItemKind::Trait => Some("}"),
        ItemKind::Class => None,
        _ => None,
    }
}
