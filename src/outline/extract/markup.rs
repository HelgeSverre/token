//! Outline extractors for stylesheet, data, config and template languages.
//! See `super` for the shared pieces (`FlatSymbol`, `flat_sym`, nesting by
//! byte-range containment).
//!
//! Every extractor here is one iterative pre-order walk that skips subtrees
//! which cannot hold symbols, and stops after `MAX_SYMBOLS` so a huge data
//! file cannot flood the panel.

use super::*;

flat_outline!(CSS_OUTLINE, CSS_OUTLINE_IMPL, extract_css_symbols);
flat_outline!(SCSS_OUTLINE, SCSS_OUTLINE_IMPL, extract_css_symbols);
flat_outline!(JSON_OUTLINE, JSON_OUTLINE_IMPL, extract_json_symbols);
flat_outline!(TOML_OUTLINE, TOML_OUTLINE_IMPL, extract_toml_symbols);
flat_outline!(INI_OUTLINE, INI_OUTLINE_IMPL, extract_ini_symbols);
flat_outline!(XML_OUTLINE, XML_OUTLINE_IMPL, extract_xml_symbols);
flat_outline!(KDL_OUTLINE, KDL_OUTLINE_IMPL, extract_kdl_symbols);
flat_outline!(HCL_OUTLINE, HCL_OUTLINE_IMPL, extract_hcl_symbols);
flat_outline!(CUE_OUTLINE, CUE_OUTLINE_IMPL, extract_cue_symbols);
flat_outline!(
    GRAPHQL_OUTLINE,
    GRAPHQL_OUTLINE_IMPL,
    extract_graphql_symbols
);
flat_outline!(PKL_OUTLINE, PKL_OUTLINE_IMPL, extract_pkl_symbols);
flat_outline!(
    DOCKERFILE_OUTLINE,
    DOCKERFILE_OUTLINE_IMPL,
    extract_dockerfile_symbols
);
flat_outline!(HURL_OUTLINE, HURL_OUTLINE_IMPL, extract_hurl_symbols);
flat_outline!(TYPST_OUTLINE, TYPST_OUTLINE_IMPL, extract_typst_symbols);
flat_outline!(TERA_OUTLINE, TERA_OUTLINE_IMPL, extract_tera_symbols);
flat_outline!(ASTRO_OUTLINE, ASTRO_OUTLINE_IMPL, extract_astro_symbols);
flat_outline!(PEST_OUTLINE, PEST_OUTLINE_IMPL, extract_pest_symbols);

// =============================================================================
// Shared helpers
// =============================================================================

/// Upper bound on symbols taken from one file.
const MAX_SYMBOLS: usize = 20_000;

/// Pre-order walk over every node below `root`, without recursion. `visit`
/// records symbols for a node and says whether to descend into its children.
fn walk<'tree>(
    root: Node<'tree>,
    mut visit: impl FnMut(Node<'tree>, &mut Vec<FlatSymbol>) -> bool,
) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    let mut cursor = root.walk();
    loop {
        let descend = visit(cursor.node(), &mut symbols);
        if symbols.len() >= MAX_SYMBOLS {
            break;
        }
        if descend && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return symbols;
            }
        }
    }
    symbols
}

/// Source text of `node`, empty when it is not valid UTF-8 on its own.
fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or("")
}

/// Source text between two byte offsets, empty when they do not fall on
/// character boundaries.
fn between(source: &str, start: usize, end: usize) -> &str {
    source.get(start..end).unwrap_or("")
}

/// The first line of `text`, trimmed. Stays a slice of `text`.
fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

/// First direct child of `node` (named or not) with this kind.
fn child_of_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let child = node.children(&mut cursor).find(|c| c.kind() == kind);
    child
}

/// Record `node` as a symbol labelled from the node's start through `name`.
fn push(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, name: &str, node: Node<'_>) {
    if !name.is_empty() {
        symbols.push(flat_sym(kind, name, &node));
    }
}

/// Record `node` as a symbol whose label starts at byte `start` instead of at
/// the node's own start: past a doc comment, an opening quote or a `<`.
/// `start` must lie inside `node`, so containment nesting is unaffected.
fn push_from(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    name: &str,
    node: Node<'_>,
    start: usize,
) {
    if name.is_empty() {
        return;
    }
    let mut symbol = flat_sym(kind, name, &node);
    if (node.start_byte()..node.end_byte()).contains(&start) {
        symbol.start_byte = start;
    }
    symbols.push(symbol);
}

/// Record `node` as a symbol labelled with exactly `name`, which must be a
/// slice of `source`.
fn push_bare(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    name: &str,
    node: Node<'_>,
    source: &str,
) {
    let offset = (name.as_ptr() as usize).wrapping_sub(source.as_ptr() as usize);
    push_from(symbols, kind, name, node, offset);
}

/// Start byte of the first child of `node` that is not one of the `leading`
/// kinds (doc comments, descriptions, annotations).
fn start_after(node: Node<'_>, leading: &[&str]) -> usize {
    let mut cursor = node.walk();
    let start = node
        .children(&mut cursor)
        .find(|child| !leading.contains(&child.kind()))
        .map_or(node.start_byte(), |child| child.start_byte());
    start
}

// =============================================================================
// CSS and SCSS
// =============================================================================

/// At-rules that only steer evaluation; the rule sets inside them are listed
/// where they stand.
const SCSS_CONTROL: &[&str] = &[
    "@if", "@else", "@each", "@for", "@while", "@include", "@return",
];

fn extract_css_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "rule_set" => {
            if let Some(selectors) = child_of_kind(node, "selectors") {
                let name = first_line(text(selectors, source));
                push(symbols, OutlineKind::Class, name, node);
            }
            true
        }
        "mixin_statement" | "function_statement" => {
            if let Some(name) = node.child_by_field_name("name") {
                push(symbols, OutlineKind::Function, text(name, source), node);
            }
            true
        }
        "declaration" => {
            // Sass variables at the top of the file; ones inside rules are locals.
            if node.parent().is_some_and(|p| p.kind() == "stylesheet") {
                if let Some(property) = child_of_kind(node, "property_name") {
                    let name = text(property, source);
                    if name.starts_with('$') {
                        push(symbols, OutlineKind::Constant, name, node);
                    }
                }
            }
            false
        }
        "keyframes_statement" => {
            if let Some(body) = child_of_kind(node, "keyframe_block_list") {
                let header = first_line(between(source, node.start_byte(), body.start_byte()));
                push(symbols, OutlineKind::Section, header, node);
            }
            false
        }
        "selectors" | "parameters" | "arguments" | "feature_query" | "keyword_query" => false,
        kind if kind == "at_rule" || kind.ends_with("_statement") => {
            if let Some(body) = child_of_kind(node, "block") {
                let header = first_line(between(source, node.start_byte(), body.start_byte()));
                let keyword = header.split([' ', '(']).next().unwrap_or("");
                if header.starts_with('@') && !SCSS_CONTROL.contains(&keyword) {
                    push(symbols, OutlineKind::Section, header, node);
                }
            }
            true
        }
        _ => true,
    })
}

// =============================================================================
// JSON
// =============================================================================

fn extract_json_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "pair" => {
            if let Some(key) = node.child_by_field_name("key") {
                let quoted = text(key, source);
                let name = quoted
                    .strip_prefix('"')
                    .and_then(|rest| rest.strip_suffix('"'))
                    .filter(|inner| !inner.is_empty() && !inner.contains('\n'))
                    .unwrap_or(quoted);
                push_bare(symbols, OutlineKind::Property, name, node, source);
            }
            true
        }
        "string" | "number" | "comment" => false,
        _ => true,
    })
}

// =============================================================================
// TOML
// =============================================================================

fn extract_toml_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        kind @ ("table" | "table_array_element") => {
            let close = if kind == "table" { "]" } else { "]]" };
            if let Some(close) = child_of_kind(node, close) {
                let header = first_line(between(source, node.start_byte(), close.end_byte()));
                push(symbols, OutlineKind::Section, header, node);
            }
            true
        }
        "pair" => {
            if let Some(key) = node.named_child(0) {
                if matches!(key.kind(), "bare_key" | "quoted_key" | "dotted_key") {
                    push(symbols, OutlineKind::Property, text(key, source), node);
                }
            }
            true
        }
        "bare_key" | "quoted_key" | "dotted_key" | "string" | "comment" => false,
        _ => true,
    })
}

// =============================================================================
// INI
// =============================================================================

fn extract_ini_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "section" => {
            if let Some(name) = child_of_kind(node, "section_name") {
                let name = first_line(text(name, source));
                push(symbols, OutlineKind::Section, name, node);
            }
            true
        }
        "setting" => {
            if let Some(name) = child_of_kind(node, "setting_name") {
                let name = text(name, source).trim();
                push(symbols, OutlineKind::Property, name, node);
            }
            false
        }
        "comment" | "section_name" => false,
        _ => true,
    })
}

// =============================================================================
// XML
// =============================================================================

fn extract_xml_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "element" => {
            let tag = child_of_kind(node, "STag").or_else(|| child_of_kind(node, "EmptyElemTag"));
            if let Some(name) = tag.and_then(|tag| child_of_kind(tag, "Name")) {
                push_bare(
                    symbols,
                    OutlineKind::Element,
                    text(name, source),
                    node,
                    source,
                );
            }
            true
        }
        // A tag whose element did not parse (unclosed while typing).
        "STag" | "EmptyElemTag" => {
            if node.parent().is_some_and(|p| p.kind() != "element") {
                if let Some(name) = child_of_kind(node, "Name") {
                    push_bare(
                        symbols,
                        OutlineKind::Element,
                        text(name, source),
                        node,
                        source,
                    );
                }
            }
            false
        }
        "document" | "content" | "ERROR" => true,
        _ => false,
    })
}

// =============================================================================
// KDL
// =============================================================================

fn extract_kdl_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "node" => {
            // `/-node` is commented out together with its children.
            if child_of_kind(node, "node_comment").is_some() {
                return false;
            }
            if let Some(name) = child_of_kind(node, "identifier") {
                let name = first_line(text(name, source));
                push(symbols, OutlineKind::Element, name, node);
            }
            true
        }
        "node_field" | "type" | "identifier" => false,
        _ => true,
    })
}

// =============================================================================
// HCL / Terraform
// =============================================================================

/// Longest object key shown as a symbol; longer ones are computed expressions.
const MAX_HCL_KEY_BYTES: usize = 80;

fn extract_hcl_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "block" => {
            // `resource "aws_s3_bucket" "b"`: the type and all of its labels.
            let mut cursor = node.walk();
            let last_label = node
                .children(&mut cursor)
                .take_while(|child| child.kind() != "block_start")
                .filter(|child| matches!(child.kind(), "identifier" | "string_lit"))
                .last();
            if let Some(last_label) = last_label {
                let header = first_line(between(source, node.start_byte(), last_label.end_byte()));
                push(symbols, OutlineKind::Section, header, node);
            }
            true
        }
        "attribute" => {
            if let Some(name) = child_of_kind(node, "identifier") {
                push(symbols, OutlineKind::Property, text(name, source), node);
            }
            true
        }
        "object_elem" => {
            if let Some(key) = node.child_by_field_name("key") {
                let name = text(key, source);
                if name.len() <= MAX_HCL_KEY_BYTES && !name.contains('\n') {
                    push(symbols, OutlineKind::Property, name.trim(), node);
                }
            }
            true
        }
        "identifier" | "string_lit" | "literal_value" | "comment" => false,
        _ => true,
    })
}

// =============================================================================
// CUE
// =============================================================================

fn extract_cue_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "field" => {
            // `a: b: c: 1` is one field with three labels; show the whole path.
            let mut cursor = node.walk();
            let mut labels = node
                .children(&mut cursor)
                .filter(|child| child.kind() == "label");
            if let Some(first) = labels.next() {
                let last = labels.last().unwrap_or(first);
                let name = first_line(between(source, first.start_byte(), last.end_byte()));
                let kind = if name.starts_with('#') || name.starts_with("_#") {
                    OutlineKind::Struct
                } else {
                    OutlineKind::Property
                };
                push(symbols, kind, name, node);
            }
            true
        }
        "let_clause" => {
            if let Some(name) = node.child_by_field_name("left") {
                push(symbols, OutlineKind::Constant, text(name, source), node);
            }
            true
        }
        "label" | "package_clause" | "import_declaration" | "comment" | "string" => false,
        _ => true,
    })
}

// =============================================================================
// GraphQL
// =============================================================================

fn extract_graphql_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| {
        let node_kind = node.kind();
        let (kind, name) = match node_kind {
            "object_type_definition"
            | "object_type_extension"
            | "input_object_type_definition"
            | "input_object_type_extension"
            | "scalar_type_definition"
            | "scalar_type_extension" => (OutlineKind::Struct, child_of_kind(node, "name")),
            "interface_type_definition" | "interface_type_extension" => {
                (OutlineKind::Interface, child_of_kind(node, "name"))
            }
            "enum_type_definition"
            | "enum_type_extension"
            | "union_type_definition"
            | "union_type_extension" => (OutlineKind::Enum, child_of_kind(node, "name")),
            "enum_value_definition" => {
                (OutlineKind::EnumVariant, child_of_kind(node, "enum_value"))
            }
            "field_definition" => (OutlineKind::Field, child_of_kind(node, "name")),
            // Input object fields; the same node is also used for arguments.
            "input_value_definition" => {
                if node
                    .parent()
                    .is_some_and(|p| p.kind() == "input_fields_definition")
                {
                    (OutlineKind::Field, child_of_kind(node, "name"))
                } else {
                    return false;
                }
            }
            "directive_definition" => (OutlineKind::Directive, child_of_kind(node, "name")),
            "schema_definition" | "schema_extension" => {
                (OutlineKind::Namespace, child_of_kind(node, "schema"))
            }
            "root_operation_type_definition" => {
                (OutlineKind::Field, child_of_kind(node, "operation_type"))
            }
            // `query Name`, or just `query` when anonymous; a bare `{ … }` has
            // nothing to show.
            "operation_definition" => (
                OutlineKind::Function,
                child_of_kind(node, "name").or_else(|| child_of_kind(node, "operation_type")),
            ),
            "fragment_definition" => (OutlineKind::Function, child_of_kind(node, "fragment_name")),
            "selection_set"
            | "arguments_definition"
            | "variable_definitions"
            | "description"
            | "directives"
            | "implements_interfaces"
            | "union_member_types" => return false,
            _ => return true,
        };
        if let Some(name) = name {
            let start = start_after(node, &["description"]);
            push_from(symbols, kind, text(name, source), node, start);
        }
        !matches!(
            node_kind,
            "field_definition" | "enum_value_definition" | "input_value_definition"
        )
    })
}

// =============================================================================
// Pkl
// =============================================================================

fn extract_pkl_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    const LEADING: &[&str] = &["docComment", "annotation"];
    walk(root, |node, symbols| {
        let (kind, name, descend) = match node.kind() {
            "moduleClause" => (
                OutlineKind::Module,
                child_of_kind(node, "qualifiedIdentifier"),
                false,
            ),
            "clazz" => (OutlineKind::Class, child_of_kind(node, "identifier"), true),
            "typeAlias" => (
                OutlineKind::Struct,
                child_of_kind(node, "identifier"),
                false,
            ),
            // Bodies are expressions; anything in them is local.
            "classMethod" | "objectMethod" => (
                OutlineKind::Method,
                child_of_kind(node, "methodHeader")
                    .and_then(|header| child_of_kind(header, "identifier")),
                false,
            ),
            "classProperty" | "objectProperty" => (
                OutlineKind::Property,
                child_of_kind(node, "identifier"),
                true,
            ),
            "annotation" | "docComment" | "importClause" | "typeAnnotation" | "lineComment"
            | "blockComment" => return false,
            _ => return true,
        };
        if let Some(name) = name {
            let start = start_after(node, LEADING);
            push_from(symbols, kind, text(name, source), node, start);
        }
        descend
    })
}

// =============================================================================
// Dockerfile
// =============================================================================

fn extract_dockerfile_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        // One row per build stage: `FROM image AS name`.
        "from_instruction" => {
            push(
                symbols,
                OutlineKind::Section,
                first_line(text(node, source)),
                node,
            );
            false
        }
        "source_file" | "ERROR" => true,
        _ => false,
    })
}

// =============================================================================
// Hurl
// =============================================================================

fn extract_hurl_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "entry" => {
            if let Some(request) = child_of_kind(node, "request") {
                let name = first_line(text(request, source));
                if !name.is_empty() {
                    // Labelled from the method, but spanning the whole entry so
                    // the response's captures nest under it.
                    let mut symbol = flat_sym(OutlineKind::Function, name, &request);
                    let end = node.end_position();
                    symbol.end_byte = node.end_byte();
                    symbol.range.end_line = end.row;
                    symbol.range.end_col = end.column;
                    symbols.push(symbol);
                }
            }
            true
        }
        // Captures declare the variables later requests use.
        "capture" => {
            if let Some(name) = child_of_kind(node, "key_string") {
                let name = text(name, source).trim();
                push(symbols, OutlineKind::Property, name, node);
            }
            false
        }
        "request" | "body" | "header" | "comment" | "assert" => false,
        _ => true,
    })
}

// =============================================================================
// Typst
// =============================================================================

fn extract_typst_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    fn heading(symbols: &mut Vec<FlatSymbol>, heading: Node<'_>, owner: Node<'_>, source: &str) {
        let name = first_line(text(heading, source));
        let level = name.bytes().take_while(|byte| *byte == b'=').count();
        let level = level.clamp(1, usize::from(u8::MAX)) as u8;
        push(symbols, OutlineKind::Heading { level }, name, owner);
    }

    walk(root, |node, symbols| match node.kind() {
        // A section holds its heading and everything up to the next heading
        // of the same or a higher level, so headings nest by containment.
        "section" => {
            if let Some(title) = child_of_kind(node, "heading") {
                heading(symbols, title, node, source);
            }
            true
        }
        "heading" => {
            if node.parent().is_some_and(|p| p.kind() != "section") {
                heading(symbols, node, node, source);
            }
            false
        }
        // `#let` in markup. A `let` inside a code block is a local and is not
        // wrapped in a `code` node, so it is never reached.
        "code" => {
            let Some(binding) = child_of_kind(node, "let") else {
                return true;
            };
            let pattern = binding.child_by_field_name("pattern");
            let is_lambda = binding
                .child_by_field_name("value")
                .is_some_and(|value| value.kind() == "lambda");
            let (kind, name) = match pattern {
                Some(pattern) if pattern.kind() == "ident" => (
                    if is_lambda {
                        OutlineKind::Function
                    } else {
                        OutlineKind::Constant
                    },
                    Some(pattern),
                ),
                Some(pattern) if pattern.kind() == "call" => (
                    OutlineKind::Function,
                    pattern
                        .child_by_field_name("item")
                        .filter(|item| item.kind() == "ident"),
                ),
                _ => (OutlineKind::Constant, None),
            };
            if let Some(name) = name {
                push(symbols, kind, text(name, source), node);
            }
            false
        }
        "text" | "math" | "raw_blck" | "raw_span" | "comment" | "label" => false,
        _ => true,
    })
}

// =============================================================================
// Tera
// =============================================================================

fn extract_tera_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    // Start of the `block` keyword token when it was the node visited last.
    let mut block_keyword = None;
    walk(root, |node, symbols| {
        let after_block_keyword = block_keyword.take();
        let (kind, keyword, name) = match node.kind() {
            "block_statement" => (
                OutlineKind::Section,
                "block",
                child_of_kind(node, "identifier"),
            ),
            "macro_statement" => (
                OutlineKind::Function,
                "macro",
                node.child_by_field_name("name"),
            ),
            "block" if !node.is_named() => {
                block_keyword = Some(node.start_byte());
                return false;
            }
            // The grammar rejects a block closed by a bare `{% endblock %}`,
            // leaving its name loose inside an error.
            "identifier" => {
                if let Some(start) = after_block_keyword {
                    let name = text(node, source);
                    if !name.is_empty() && node.parent().is_some_and(|p| p.kind() == "ERROR") {
                        let mut symbol = flat_sym(OutlineKind::Section, name, &node);
                        symbol.start_byte = start;
                        symbols.push(symbol);
                    }
                }
                return false;
            }
            "content" | "expression_tag" | "comment_tag" | "string" => return false,
            _ => return true,
        };
        if let Some(name) = name {
            // Label from the keyword, past the `{%` delimiter.
            let start = child_of_kind(node, keyword).map_or(node.start_byte(), |k| k.start_byte());
            push_from(symbols, kind, text(name, source), node, start);
        }
        true
    })
}

// =============================================================================
// Astro
// =============================================================================

fn extract_astro_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        // The frontmatter script is an opaque injection in this grammar.
        "frontmatter" => {
            push(
                symbols,
                OutlineKind::Section,
                first_line(text(node, source)),
                node,
            );
            false
        }
        "element" => {
            let tag = child_of_kind(node, "start_tag")
                .or_else(|| child_of_kind(node, "self_closing_tag"));
            let tag_name = tag
                .and_then(|tag| child_of_kind(tag, "tag_name"))
                .map(|name| text(name, source));
            if let (Some(tag), Some(tag_name)) = (tag, tag_name) {
                let is_component = tag_name.starts_with(|c: char| c.is_ascii_uppercase());
                let is_structural = HTML_OUTLINE_TAGS
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(tag_name));
                if is_component || is_structural {
                    // `main#app`, `section.hero`, `Card`: same shape as the HTML outline.
                    let label = html_element_label(tag_name, &tag, source);
                    if label == tag_name {
                        push_bare(symbols, OutlineKind::Element, tag_name, node, source);
                    } else {
                        push(symbols, OutlineKind::Element, &label, node);
                    }
                }
            }
            true
        }
        "style_element" | "script_element" => {
            let tag_name =
                child_of_kind(node, "start_tag").and_then(|tag| child_of_kind(tag, "tag_name"));
            if let Some(tag_name) = tag_name {
                push_bare(
                    symbols,
                    OutlineKind::Element,
                    text(tag_name, source),
                    node,
                    source,
                );
            }
            false
        }
        "start_tag" | "end_tag" | "self_closing_tag" | "text" | "html_interpolation"
        | "comment" | "doctype" => false,
        _ => true,
    })
}

// =============================================================================
// Pest
// =============================================================================

fn extract_pest_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    walk(root, |node, symbols| match node.kind() {
        "grammar_rule" => {
            if let Some(name) = node.child_by_field_name("name") {
                push(symbols, OutlineKind::Function, text(name, source), node);
            }
            // Only an error inside the rule can hide another rule.
            node.has_error()
        }
        // The grammar reads ALL_CAPS names as built-ins, so `WHITESPACE = _{ … }`
        // and `COMMENT = …` come out as a stray `const` inside an error.
        "const" => {
            let defines_rule = node.parent().is_some_and(|p| p.kind() == "ERROR")
                && between(source, node.end_byte(), source.len())
                    .trim_start_matches([' ', '\t'])
                    .starts_with('=');
            if defines_rule {
                push(symbols, OutlineKind::Function, text(node, source), node);
            }
            false
        }
        "pest" | "ERROR" => true,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use crate::outline::extract::tests::outline_text;
    use crate::syntax::LanguageId;

    #[test]
    fn css_outline() {
        let source = r#"@import url("a.css");
@media (min-width: 10px) {
  .a > b { color: red; }
}
#id,
.c:hover { x: y }
@keyframes spin { from { a: b } to { a: d } }
:root { --x: 1 }
@font-face { font-family: X }
@supports (display: grid) { .g { display: grid } }
@layer base { h1 { x: y } }
.outer { .inner { c: d } &:hover { e: f } }
"#;
        assert_eq!(
            outline_text(LanguageId::Css, source),
            "\
Section @media (min-width: 10px)
  Class .a > b
Class #id,
Section @keyframes spin
Class :root
Section @font-face
Section @supports (display: grid)
  Class .g
Section @layer base
  Class h1
Class .outer
  Class .inner
  Class &:hover
"
        );
    }

    #[test]
    fn scss_outline() {
        let source = r#"@use "sass:math";
$v: 1;
@mixin m($a) { x: y }
@function f($a) { @return 1; }
.a { .b { c: d } &:hover { e: f } @include m(1); $local: 2; }
%ph { g: h }
@media (min-width: 1px) { .x { y: z } }
@if $v == 1 { .q { x: y } } @else { .r { x: y } }
@keyframes k { from { a: b } }
"#;
        assert_eq!(
            outline_text(LanguageId::Scss, source),
            "\
Constant $v
Function @mixin m
Function @function f
Class .a
  Class .b
  Class &:hover
Class %ph
Section @media (min-width: 1px)
  Class .x
Class .q
Class .r
Section @keyframes k
"
        );
    }

    #[test]
    fn json_outline() {
        let source = r#"{
  "name": "x",
  "scripts": {"build": "a", "nested": {"k": 1}},
  "list": [1, {"inlist": 2}],
  "": 3
}
"#;
        assert_eq!(
            outline_text(LanguageId::Json, source),
            "\
Property name
Property scripts
  Property build
  Property nested
    Property k
Property list
  Property inlist
Property \"\"
"
        );
    }

    #[test]
    fn toml_outline() {
        let source = r#"title = "x"
"quoted key" = 1
a.b.c = 2
inline = { x = 1, y = { z = 2 } }
[package]
name = "a"
[dependencies.serde]
version = "1"
[[bin]]
name = "b"
[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;
        assert_eq!(
            outline_text(LanguageId::Toml, source),
            "\
Property title
Property \"quoted key\"
Property a.b.c
Property inline
  Property x
  Property y
    Property z
Section [package]
  Property name
Section [dependencies.serde]
  Property version
Section [[bin]]
  Property name
Section [target.'cfg(unix)'.dependencies]
  Property libc
"
        );
    }

    #[test]
    fn ini_outline() {
        let source = "; comment\ntop = 1\n[section]\nkey = value\nempty =\n[other.sub]\nk2 = v2\n";
        assert_eq!(
            outline_text(LanguageId::Ini, source),
            "\
Property top
Section [section]
  Property key
  Property empty
Section [other.sub]
  Property k2
"
        );
    }

    #[test]
    fn xml_outline() {
        let source = r#"<?xml version="1.0"?>
<!DOCTYPE root [ <!ELEMENT root ANY> ]>
<root id="r" xmlns:x="u">
  <child name="a"><leaf/></child>
  <other>text</other>
  <x:ns attr="1"
        b="2">
    <deep><deeper/></deep>
  </x:ns>
  <![CDATA[ <fake/> ]]>
  <!-- <c/> -->
</root>
"#;
        assert_eq!(
            outline_text(LanguageId::Xml, source),
            "\
Element root
  Element child
    Element leaf
  Element other
  Element x:ns
    Element deep
      Element deeper
"
        );
    }

    #[test]
    fn xml_outline_lists_unclosed_tags() {
        assert_eq!(
            outline_text(
                LanguageId::Xml,
                "<root>\n  <open attr=\"1\">\n  <closed/>\n"
            ),
            "Element root\nElement open\nElement closed\n"
        );
    }

    #[test]
    fn kdl_outline() {
        let source = r#"package {
  name "x"
  version "1"
}
layout name="a" {
  pane split="v" {
    tab "t"
  }
}
(type)annotated "v"
"quoted node" 1
/-commented { a 1 }
single; other 2
"#;
        assert_eq!(
            outline_text(LanguageId::Kdl, source),
            "\
Element package
  Element name
  Element version
Element layout
  Element pane
    Element tab
Element (type)annotated
Element \"quoted node\"
Element single
Element other
"
        );
    }

    #[test]
    fn hcl_outline() {
        let source = r#"terraform {
  required_providers {
    aws = { source = "hashicorp/aws" }
  }
}
variable "region" { default = "x" }
resource "aws_s3_bucket" "b" {
  bucket = "n"
  tags { a = 1 }
  dynamic "rule" {
    for_each = var.r
    content { x = 1 }
  }
}
locals {
  obj = { k = 1, j = { m = 2 } }
}
top = 1
"#;
        assert_eq!(
            outline_text(LanguageId::Hcl, source),
            "\
Section terraform
  Section required_providers
    Property aws
      Property source
Section variable \"region\"
  Property default
Section resource \"aws_s3_bucket\" \"b\"
  Property bucket
  Section tags
    Property a
  Section dynamic \"rule\"
    Property for_each
    Section content
      Property x
Section locals
  Property obj
    Property k
    Property j
      Property m
Property top
"
        );
    }

    #[test]
    fn cue_outline() {
        let source = r#"package p
import "strings"
#Def: { name: string, age?: int }
val: #Def & { name: "x" }
nested: a: b: 1
let l = 1
_hidden: 1
"quoted": 2
[string]: int
X=aliased: 4
#Other: {
	inner: {
		leaf: 1
	}
}
if true { cond: 1 }
"#;
        assert_eq!(
            outline_text(LanguageId::Cue, source),
            "\
Struct #Def
  Property name
  Property age?
Property val
  Property name
Property nested: a: b
Constant let l
Property _hidden
Property \"quoted\"
Property [string]
Property X=aliased
Struct #Other
  Property inner
    Property leaf
Property cond
"
        );
    }

    #[test]
    fn graphql_outline() {
        let source = r#"schema { query: Query mutation: Mutation }
"""doc"""
type Query { user(id: ID!): User, users: [User] }
type User implements Node @key(fields: "id") {
  id: ID!
  "field doc"
  name: String
}
interface Node { id: ID! }
enum Role { ADMIN USER }
input NewUser { name: String! age: Int = 1 }
scalar Date
union R = User | Query
extend type User { extra: Int }
query GetUser($id: ID!) { user(id: $id) { name ...F } }
mutation M { x }
{ anon }
fragment F on User { name }
directive @d(a: Int) on FIELD
"#;
        assert_eq!(
            outline_text(LanguageId::Graphql, source),
            "\
Namespace schema
  Field query
  Field mutation
Struct type Query
  Field user
  Field users
Struct type User
  Field id
  Field name
Interface interface Node
  Field id
Enum enum Role
  EnumVariant ADMIN
  EnumVariant USER
Struct input NewUser
  Field name
  Field age
Struct scalar Date
Enum union R
Struct extend type User
  Field extra
Function query GetUser
Function mutation M
Function fragment F
Directive directive @d
"
        );
    }

    #[test]
    fn pkl_outline() {
        let source = r#"/// doc
@ModuleInfo { minPklVersion = "0.25.0" }
open module m
import "a.pkl"
abstract class Animal { name: String }
open class Greeter extends Animal {
  /// doc
  name: String
  hidden secret: Int = 1
  function f(a: Int): Int = a
  local function g(): Int = 1
}
typealias T = String
name: String = "x"
function top(a: Int): Int = a
local l = 1
server { port = 80; inner { deep = 1 } }
obj = new Greeter { name = "n" }
"#;
        assert_eq!(
            outline_text(LanguageId::Pkl, source),
            "\
Module open module m
Class abstract class Animal
  Property name
Class open class Greeter
  Property name
  Property hidden secret
  Method function f
  Method local function g
Struct typealias T
Property name
Method function top
Property local l
Property server
  Property port
  Property inner
    Property deep
Property obj
  Property name
"
        );
    }

    #[test]
    fn dockerfile_outline() {
        let source = "ARG V=1\nFROM --platform=linux/amd64 rust:1 AS builder\nWORKDIR /app\nRUN cargo build \\\n    && echo done\nFROM debian:stable\nCOPY --from=builder /app /app\nENTRYPOINT [\"/app\"]\n";
        assert_eq!(
            outline_text(LanguageId::Dockerfile, source),
            "Section FROM --platform=linux/amd64 rust:1 AS builder\nSection FROM debian:stable\n"
        );
    }

    #[test]
    fn hurl_outline() {
        let source = r#"# login
POST https://example.org/login
Content-Type: application/json
{"a": 1}
HTTP 200
[Captures]
token: jsonpath "$.t"
[Asserts]
status == 200

GET https://example.org/me?x={{token}}
HTTP 200

DELETE {{host}}/x
"#;
        assert_eq!(
            outline_text(LanguageId::Hurl, source),
            "\
Function POST https://example.org/login
  Property token
Function GET https://example.org/me?x={{token}}
Function DELETE {{host}}/x
"
        );
    }

    #[test]
    fn typst_outline() {
        let source = r#"#import "a.typ": b
#set page(width: 10cm)
= Title
Text
== Section <lab>
#let f(x) = x + 1
#let y = 2
#let (a, b) = (1, 2)
#let g(x, y: 1) = {
  let inner = 2
  x
}
=== Sub
#show heading: it => it
= Second *bold*
#let h = (x) => x
"#;
        assert_eq!(
            outline_text(LanguageId::Typst, source),
            "\
Heading { level: 1 } = Title
  Heading { level: 2 } == Section <lab>
    Function #let f
    Constant #let y
    Function #let g
    Heading { level: 3 } === Sub
Heading { level: 1 } = Second *bold*
  Function #let h
"
        );
    }

    #[test]
    fn tera_outline() {
        let source = r#"{% extends "base.html" %}
{% import "macros.html" as m %}
{% block title %}T{% endblock title %}
{% macro input(name, type="text") %}<input name="{{ name }}">{% endmacro input %}
{% block content %}
  {% for a in b %}{{ a }}{% endfor %}
  {% block inner %}x{% endblock inner %}
{% endblock content %}
{% set x = 1 %}
"#;
        assert_eq!(
            outline_text(LanguageId::Tera, source),
            "\
Section block title
Function macro input
Section block content
  Section block inner
"
        );
    }

    #[test]
    fn tera_outline_keeps_a_block_closed_by_a_bare_endblock() {
        assert_eq!(
            outline_text(
                LanguageId::Tera,
                "{% block content %}\n<p>hi</p>\n{% endblock %}\n{% block two %}x{% endblock two %}\n"
            ),
            "Section block content\nSection block two\n"
        );
    }

    #[test]
    fn astro_outline() {
        let source = r#"---
import Card from './Card.astro';
const title = 'x';
---
<html>
  <head><title>{title}</title></head>
  <body><main id="m"><h1>Hi</h1><Card title="a" /><section class="s x"><p>q</p></section></main></body>
</html>
<style>h1 { color: red }</style>
<script>let a = 1</script>
"#;
        assert_eq!(
            outline_text(LanguageId::Astro, source),
            "\
Section ---
Element html
  Element head
  Element body
    Element main#m
      Element Card
      Element section.s
Element style
Element script
"
        );
    }

    #[test]
    fn pest_outline() {
        let source = r#"//! grammar doc
WHITESPACE = _{ " " }
/// rule doc
number = @{ ASCII_DIGIT+ }
expr = { number ~ (op ~ number)* }
op = { "+" | "-" }
atom = ${ "a" }
"#;
        assert_eq!(
            outline_text(LanguageId::Pest, source),
            "\
Function WHITESPACE
Function number
Function expr
Function op
Function atom
"
        );
    }
}
