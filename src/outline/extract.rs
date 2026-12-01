//! Outline extraction from tree-sitter parse trees
//!
//! Walks the tree-sitter AST to extract structural symbols.
//! Runs on the syntax worker thread.

use tree_sitter::{Node, Tree};

use super::{OutlineData, OutlineKind, OutlineLabel, OutlineNode, OutlineRange};
use crate::syntax::LanguageId;

mod sema;

pub(crate) trait OutlineBehavior: Sync {
    fn extract(&self, root: Node<'_>, source: &str) -> Vec<OutlineNode>;
}

struct EmptyOutline;

impl OutlineBehavior for EmptyOutline {
    fn extract(&self, _root: Node<'_>, _source: &str) -> Vec<OutlineNode> {
        Vec::new()
    }
}

pub(crate) static NO_OUTLINE: &dyn OutlineBehavior = &EmptyOutline;

/// Extract outline from a tree-sitter parse tree
pub fn extract_outline(
    tree: &Tree,
    source: &str,
    language: LanguageId,
    revision: u64,
) -> OutlineData {
    let root = tree.root_node();

    let nodes = crate::syntax::registry::language(language)
        .outline
        .extract(root, source);

    OutlineData {
        revision,
        roots: nodes,
    }
}

struct FlatOutlineBehavior {
    extract_flat: for<'tree> fn(Node<'tree>, &str) -> Vec<FlatSymbol>,
}

impl OutlineBehavior for FlatOutlineBehavior {
    fn extract(&self, root: Node<'_>, source: &str) -> Vec<OutlineNode> {
        build_tree_by_containment((self.extract_flat)(root, source), source)
    }
}

struct MarkdownOutline;

impl OutlineBehavior for MarkdownOutline {
    fn extract(&self, root: Node<'_>, source: &str) -> Vec<OutlineNode> {
        extract_markdown_headings(root, source)
    }
}

macro_rules! flat_outline {
    ($static_name:ident, $impl_name:ident, $extractor:expr) => {
        static $impl_name: FlatOutlineBehavior = FlatOutlineBehavior {
            extract_flat: $extractor,
        };
        pub(crate) static $static_name: &dyn OutlineBehavior = &$impl_name;
    };
}

static MARKDOWN_OUTLINE_IMPL: MarkdownOutline = MarkdownOutline;
pub(crate) static MARKDOWN_OUTLINE: &dyn OutlineBehavior = &MARKDOWN_OUTLINE_IMPL;

flat_outline!(RUST_OUTLINE, RUST_OUTLINE_IMPL, extract_rust_symbols);
flat_outline!(
    JAVASCRIPT_OUTLINE,
    JAVASCRIPT_OUTLINE_IMPL,
    extract_js_ts_symbols
);
flat_outline!(PYTHON_OUTLINE, PYTHON_OUTLINE_IMPL, extract_python_symbols);
flat_outline!(GO_OUTLINE, GO_OUTLINE_IMPL, extract_go_symbols);
flat_outline!(JAVA_OUTLINE, JAVA_OUTLINE_IMPL, extract_java_symbols);
flat_outline!(PHP_OUTLINE, PHP_OUTLINE_IMPL, extract_php_symbols);
flat_outline!(YAML_OUTLINE, YAML_OUTLINE_IMPL, extract_yaml_symbols);
flat_outline!(HTML_OUTLINE, HTML_OUTLINE_IMPL, extract_html_symbols);
flat_outline!(BLADE_OUTLINE, BLADE_OUTLINE_IMPL, extract_blade_symbols);
flat_outline!(
    COMPONENT_OUTLINE,
    COMPONENT_OUTLINE_IMPL,
    extract_vue_symbols
);
flat_outline!(
    APPLESCRIPT_OUTLINE,
    APPLESCRIPT_OUTLINE_IMPL,
    extract_applescript_symbols
);
flat_outline!(R_OUTLINE, R_OUTLINE_IMPL, extract_r_symbols);
flat_outline!(ELIXIR_OUTLINE, ELIXIR_OUTLINE_IMPL, extract_elixir_symbols);
flat_outline!(SEMA_OUTLINE, SEMA_OUTLINE_IMPL, sema::extract);

fn extract_c_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    extract_c_cpp_symbols(root, source)
}

fn extract_cpp_symbols(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
    extract_c_cpp_symbols(root, source)
}

flat_outline!(C_OUTLINE, C_OUTLINE_IMPL, extract_c_symbols);
flat_outline!(CPP_OUTLINE, CPP_OUTLINE_IMPL, extract_cpp_symbols);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutlineRule {
    pub node_kind: &'static str,
    pub symbol_kind: OutlineKind,
    pub name: OutlineName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutlineName {
    /// The child in this grammar field.
    Field(&'static str),
    /// The first descendant (depth-first, the node itself included) of this kind.
    DescendantKind(&'static str),
    /// The first direct child of this kind.
    Child(&'static str),
    /// Each step resolved from the node the previous step found.
    Path(&'static [OutlineName]),
    /// The node's own first line (selectors, `FROM` lines), minus a trailing
    /// opening brace.
    Line,
}

pub(crate) struct RuleOutline {
    rules: &'static [OutlineRule],
}

impl RuleOutline {
    pub(crate) const fn new(rules: &'static [OutlineRule]) -> Self {
        Self { rules }
    }
}

impl OutlineBehavior for RuleOutline {
    fn extract(&self, root: Node<'_>, source: &str) -> Vec<OutlineNode> {
        build_tree_by_containment(extract_rule_symbols(root, source, self.rules), source)
    }
}

macro_rules! rule_outline_behavior {
    ($name:ident, $implementation:ident, [$($rule:expr),+ $(,)?]) => {
        static $implementation: RuleOutline = RuleOutline::new(&[$($rule),+]);
        pub(crate) static $name: &dyn OutlineBehavior = &$implementation;
    };
}

flat_outline!(CSHARP_OUTLINE, CSHARP_OUTLINE_IMPL, extract_csharp_symbols);
flat_outline!(RUBY_OUTLINE, RUBY_OUTLINE_IMPL, extract_ruby_symbols);
flat_outline!(LUA_OUTLINE, LUA_OUTLINE_IMPL, extract_lua_symbols);
flat_outline!(SWIFT_OUTLINE, SWIFT_OUTLINE_IMPL, extract_swift_symbols);
rule_outline_behavior!(
    GLEAM_OUTLINE,
    GLEAM_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "function",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "constant",
            symbol_kind: OutlineKind::Constant,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "type_definition",
            symbol_kind: OutlineKind::Enum,
            name: OutlineName::Path(&[OutlineName::Child("type_name"), OutlineName::Field("name")])
        },
        OutlineRule {
            node_kind: "external_type",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::Path(&[OutlineName::Child("type_name"), OutlineName::Field("name")])
        },
        OutlineRule {
            node_kind: "type_alias",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Path(&[OutlineName::Child("type_name"), OutlineName::Field("name")])
        },
        OutlineRule {
            node_kind: "data_constructor",
            symbol_kind: OutlineKind::EnumVariant,
            name: OutlineName::Field("name")
        },
    ]
);
rule_outline_behavior!(
    SOLIDITY_OUTLINE,
    SOLIDITY_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "contract_declaration",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "interface_declaration",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "library_declaration",
            symbol_kind: OutlineKind::Module,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "struct_declaration",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "struct_member",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "enum_declaration",
            symbol_kind: OutlineKind::Enum,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "enum_value",
            symbol_kind: OutlineKind::EnumVariant,
            name: OutlineName::DescendantKind("enum_value")
        },
        OutlineRule {
            node_kind: "function_definition",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "modifier_definition",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "constructor_definition",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("constructor")
        },
        OutlineRule {
            node_kind: "fallback_receive_definition",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("receive")
        },
        OutlineRule {
            node_kind: "fallback_receive_definition",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("fallback")
        },
        OutlineRule {
            node_kind: "event_definition",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "error_declaration",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "state_variable_declaration",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "constant_variable_declaration",
            symbol_kind: OutlineKind::Constant,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "user_defined_type_definition",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Field("name")
        },
    ]
);

fn extract_rule_symbols(root: Node, source: &str, rules: &[OutlineRule]) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &|node, source, symbols| {
        for rule in rules.iter().filter(|rule| rule.node_kind == node.kind()) {
            let Some(name_node) = outline_name_node(node, rule.name) else {
                continue;
            };
            let Some(name) = node_name(&name_node, source) else {
                continue;
            };
            let name = if rule.name == OutlineName::Line {
                let line = name.lines().next().unwrap_or("");
                line.trim_end().trim_end_matches('{').trim()
            } else {
                name.trim()
            };
            if !name.is_empty() {
                symbols.push(flat_sym(rule.symbol_kind, name, &node));
            }
        }
        None
    });
    symbols
}

fn outline_name_node<'tree>(node: Node<'tree>, name: OutlineName) -> Option<Node<'tree>> {
    match name {
        OutlineName::Field(field) => node.child_by_field_name(field),
        OutlineName::DescendantKind(node_kind) => descendant_of_kind(node, node_kind),
        OutlineName::Child(node_kind) => {
            let mut cursor = node.walk();
            let child = node
                .children(&mut cursor)
                .find(|child| child.kind() == node_kind);
            child
        }
        OutlineName::Path(steps) => steps
            .iter()
            .try_fold(node, |node, step| outline_name_node(node, *step)),
        OutlineName::Line => Some(node),
    }
}

mod functional;
mod markup;
mod scripting;
mod systems;
pub(crate) use {functional::*, markup::*, scripting::*, systems::*};

fn descendant_of_kind<'tree>(node: Node<'tree>, node_kind: &str) -> Option<Node<'tree>> {
    if node.kind() == node_kind {
        return Some(node);
    }
    let mut cursor = node.walk();
    let descendant = node
        .named_children(&mut cursor)
        .find_map(|child| descendant_of_kind(child, node_kind));
    descendant
}

fn extract_r_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_r_node)
}

/// R has no declarations, only assignments and calls: a function assigned
/// to a name, the S4 registration calls, and R6/reference classes whose
/// methods are the function-valued arguments of the class call
/// (`Place::Type` while inside one).
fn classify_r_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    match node.kind() {
        "binary_operator" => {
            let assigns = node
                .child_by_field_name("operator")
                .is_some_and(|operator| matches!(operator.kind(), "<-" | "<<-" | "=" | ":="));
            let name = node
                .child_by_field_name("lhs")
                .filter(|lhs| {
                    assigns && matches!(lhs.kind(), "identifier" | "string" | "extract_operator")
                })
                .and_then(|lhs| node_name(&lhs, source));
            if let (Some(name), Some(rhs)) = (name, node.child_by_field_name("rhs")) {
                if rhs.kind() == "function_definition" {
                    symbols.push(flat_sym(OutlineKind::Function, name, &node));
                } else if matches!(
                    r_called_function(&rhs, source),
                    Some("R6Class" | "R6::R6Class" | "setRefClass")
                ) {
                    symbols.push(flat_sym(OutlineKind::Class, name, &node));
                    return Some(Scope::at(Place::Type));
                }
            }
        }
        "call" => {
            let function = r_called_function(&node, source);
            let kind = match function {
                Some("setClass" | "setRefClass") => OutlineKind::Class,
                Some("setGeneric" | "setMethod" | "setValidity") => OutlineKind::Function,
                _ => return Some(scope.inner()),
            };
            // An assigned `setRefClass` already has its row from the assignment.
            if scope.place != Place::Type {
                let name = node
                    .child_by_field_name("arguments")
                    .and_then(|arguments| child_of_kind(&arguments, "argument"))
                    .and_then(|argument| argument.child_by_field_name("value"))
                    .filter(|value| value.kind() == "string")
                    .and_then(|value| node_name(&value, source));
                if let Some(name) = name {
                    symbols.push(flat_sym(kind, name, &node));
                }
            }
            if function == Some("setRefClass") {
                return Some(Scope::at(Place::Type));
            }
        }
        "argument" if scope.place == Place::Type => {
            let is_function = node
                .child_by_field_name("value")
                .is_some_and(|value| value.kind() == "function_definition");
            if let Some(name) = field_text(&node, "name", source).filter(|_| is_function) {
                symbols.push(flat_sym(OutlineKind::Method, name, &node));
            }
        }
        "function_definition" => return Some(Scope::at(Place::Body)),
        _ => {}
    }
    Some(scope.inner())
}

fn r_called_function<'a>(node: &Node, source: &'a str) -> Option<&'a str> {
    if node.kind() != "call" {
        return None;
    }
    field_text(node, "function", source)
}

fn extract_elixir_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_elixir_node);
    symbols
}

fn classify_elixir_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        // `@type t :: term`, `@callback run(arg) :: term`
        "unary_operator" => {
            let operand = node
                .child_by_field_name("operand")
                .filter(|operand| operand.kind() == "call")?;
            let kind = match field_text(&operand, "target", source)? {
                "type" | "typep" | "opaque" => OutlineKind::Interface,
                "callback" | "macrocallback" => OutlineKind::Function,
                _ => return None,
            };
            if let Some(name) =
                elixir_first_argument(&operand).and_then(|head| elixir_head_name(head, source))
            {
                symbols.push(flat_sym(kind, name, &node));
            }
            Some(Vec::new())
        }
        "call" => {
            let target = field_text(&node, "target", source)?;
            let argument = elixir_first_argument(&node);
            let (kind, name) = match target {
                "defmodule" | "defprotocol" => (
                    OutlineKind::Module,
                    argument.and_then(|argument| node_name(&argument, source)),
                ),
                // `defimpl Enumerable, for: Tree`: the protocol alone would
                // not tell two implementations apart.
                "defimpl" => (
                    OutlineKind::Module,
                    child_of_kind(&node, "arguments")
                        .and_then(|arguments| node_name(&arguments, source))
                        .filter(|text| !text.contains('\n'))
                        .or_else(|| argument.and_then(|argument| node_name(&argument, source))),
                ),
                "def" | "defp" | "defmacro" | "defmacrop" | "defguard" | "defguardp"
                | "defdelegate" | "defn" | "defnp" => (
                    OutlineKind::Function,
                    argument.and_then(|head| elixir_head_name(head, source)),
                ),
                // Named after the keyword: a module has at most one.
                "defstruct" | "defexception" => (OutlineKind::Struct, None),
                // ExUnit: `test "adds" do`, `describe "math" do`
                "test" | "describe" => {
                    let title = argument.filter(|argument| argument.kind() == "string")?;
                    child_of_kind(&node, "do_block")?;
                    let kind = if target == "describe" {
                        OutlineKind::Module
                    } else {
                        OutlineKind::Function
                    };
                    (kind, node_name(&title, source))
                }
                _ => return None,
            };
            let name = name.filter(|name| !name.is_empty()).unwrap_or(target);
            symbols.push(flat_sym(kind, name, &node));
            None
        }
        _ => None,
    }
}

fn elixir_first_argument<'tree>(call: &Node<'tree>) -> Option<Node<'tree>> {
    child_of_kind(call, "arguments")?.named_child(0)
}

/// The name a definition head introduces: `f` in `f(a) when a > 1`, the
/// operator in `a <> b`, `t` in `t :: term`.
fn elixir_head_name<'a>(head: Node, source: &'a str) -> Option<&'a str> {
    let mut node = head;
    for _ in 0..4 {
        match node.kind() {
            "binary_operator" => {
                let operator = node.child_by_field_name("operator")?;
                if !matches!(operator.kind(), "when" | "::") {
                    return node_name(&operator, source);
                }
                node = node.child_by_field_name("left")?;
            }
            "call" => return field_text(&node, "target", source),
            "unary_operator" => return field_text(&node, "operator", source),
            "identifier" => return node_name(&node, source),
            _ => return None,
        }
    }
    None
}

fn extract_applescript_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &|node, source, symbols| {
        let kind = match node.kind() {
            "handler_definition" => OutlineKind::Function,
            "property_declaration" => OutlineKind::Property,
            "script_block" => OutlineKind::Class,
            _ => return None,
        };
        push_named(symbols, kind, &node, &node, source);
        None
    });
    symbols
}

// =============================================================================
// Flat symbol for pre-nesting
// =============================================================================

struct FlatSymbol {
    kind: OutlineKind,
    name: String,
    /// Address of the `&str` the name was built from. When that slice
    /// borrows from the parsed source this locates the name exactly.
    name_addr: usize,
    /// See `OutlineLabel::context`.
    context: &'static str,
    start_byte: usize,
    end_byte: usize,
    range: OutlineRange,
}

fn node_range(node: &Node) -> OutlineRange {
    let start = node.start_position();
    let end = node.end_position();
    OutlineRange {
        start_line: start.row,
        start_col: start.column,
        end_line: end.row,
        end_col: end.column,
    }
}

fn node_name<'a>(node: &Node, source: &'a str) -> Option<&'a str> {
    node.utf8_text(source.as_bytes()).ok()
}

fn child_by_field<'a>(node: &Node<'a>, field: &str) -> Option<Node<'a>> {
    node.child_by_field_name(field)
}

/// `FlatSymbol::name_addr` value that opts a symbol out of labelling.
const NO_LABEL: usize = usize::MAX;

/// A symbol shown by its bare name: no declaration text is derived for it.
/// For names whose surrounding source would read badly as a label
/// (`} Name` after a multi-line `typedef struct { … }`).
fn flat_sym_unlabelled(kind: OutlineKind, name: &str, node: &Node) -> FlatSymbol {
    FlatSymbol {
        name_addr: NO_LABEL,
        ..flat_sym(kind, name, node)
    }
}

fn flat_sym(kind: OutlineKind, name: &str, node: &Node) -> FlatSymbol {
    FlatSymbol {
        kind,
        name: name.to_string(),
        name_addr: name.as_ptr() as usize,
        context: "",
        start_byte: node.start_byte(),
        end_byte: node.end_byte(),
        range: node_range(node),
    }
}

// =============================================================================
// Markdown: level-based heading hierarchy
// =============================================================================

fn extract_markdown_headings(root: Node, source: &str) -> Vec<OutlineNode> {
    let mut headings: Vec<(u8, String, OutlineRange)> = Vec::new();
    collect_headings_recursive(root, source, &mut headings);
    let mut roots = build_heading_tree(headings);
    label_headings(&mut roots, &LineIndex::new(source));
    roots
}

/// A heading's label is its own first line, markers included (`## Usage`).
fn label_headings(nodes: &mut [OutlineNode], lines: &LineIndex<'_>) {
    for node in nodes {
        let line = lines.line(node.range.start_line);
        let from = node.range.start_col;
        if let (Some(before), Some(text)) = (line.get(..from), line.get(from..)) {
            let text = text.trim_end();
            if !text.is_empty() && text.len() <= MAX_LABEL_BYTES {
                node.label = Some(OutlineLabel {
                    context: "",
                    text: text.to_owned(),
                    line: node.range.start_line,
                    col: before.chars().count(),
                });
            }
        }
        label_headings(&mut node.children, lines);
    }
}

/// Labels longer than this are dropped in favour of the bare name.
const MAX_LABEL_BYTES: usize = 240;

/// Byte offsets of line starts, for mapping offsets to lines without
/// rescanning the source per symbol.
struct LineIndex<'a> {
    source: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    fn new(source: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { source, starts }
    }

    fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|&start| start <= byte) - 1
    }

    /// Line text without its terminator.
    fn line(&self, line: usize) -> &'a str {
        let Some(&start) = self.starts.get(line) else {
            return "";
        };
        let end = self.starts.get(line + 1).map_or(self.source.len(), |&e| e);
        self.source[start..end].trim_end_matches(['\n', '\r'])
    }
}

/// Declaration text for a symbol: from the declaration's start (or the
/// first non-blank character of the name's line, when the name sits on a
/// later line) through the end of the name.
fn declaration_label(sym: &FlatSymbol, lines: &LineIndex<'_>) -> Option<OutlineLabel> {
    if sym.name_addr == NO_LABEL {
        return None;
    }
    let source = lines.source;
    let base = source.as_ptr() as usize;
    let name_start =
        if sym.name_addr >= base && sym.name_addr + sym.name.len() <= base + source.len() {
            sym.name_addr - base
        } else {
            // Composed names (`Trait for Type`) only count when the declaration's
            // first line spells them the same way.
            let first_line = lines.line(lines.line_of(sym.start_byte));
            let line_start = lines.starts[lines.line_of(sym.start_byte)];
            let from = sym.start_byte - line_start;
            sym.start_byte + first_line.get(from..)?.find(sym.name.as_str())?
        };
    let name_end = name_start + sym.name.len();
    let line = lines.line_of(name_start);
    let line_start = lines.starts[line];
    let line_text = lines.line(line);
    let from = if sym.start_byte >= line_start && sym.start_byte <= name_start {
        sym.start_byte - line_start
    } else {
        line_text.len() - line_text.trim_start().len()
    };
    let text = line_text.get(from..name_end.checked_sub(line_start)?)?;
    if text.is_empty() || text.len() > MAX_LABEL_BYTES {
        return None;
    }
    Some(OutlineLabel {
        context: sym.context,
        text: text.to_owned(),
        line,
        col: line_text[..from].chars().count(),
    })
}

fn collect_headings_recursive(
    node: Node,
    source: &str,
    headings: &mut Vec<(u8, String, OutlineRange)>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "atx_heading" || child.kind() == "setext_heading" {
            if let Some((level, text)) = parse_heading(&child, source) {
                headings.push((level, text, node_range(&child)));
            }
        }
        // Recurse into section nodes (tree-sitter-markdown wraps in sections)
        if child.kind() == "section" || child.kind() == "document" {
            collect_headings_recursive(child, source, headings);
        }
    }
}

fn parse_heading(node: &Node, source: &str) -> Option<(u8, String)> {
    if node.kind() == "atx_heading" {
        let mut level = 1u8;
        let mut text = String::new();

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let kind = child.kind();
            if kind.starts_with("atx_h") && kind.ends_with("_marker") {
                if let Some(marker_text) = node_name(&child, source) {
                    level = marker_text.chars().filter(|c| *c == '#').count().min(6) as u8;
                }
            } else if kind == "inline" || kind == "heading_content" {
                if let Some(t) = node_name(&child, source) {
                    text = strip_atx_closing_sequence(t.trim()).to_string();
                }
            }
        }

        // Fallback: extract from full heading text
        if text.is_empty() {
            if let Some(full) = node_name(node, source) {
                text = full.trim_start_matches('#').trim().to_string();
            }
        }

        if !text.is_empty() {
            return Some((level, text));
        }
    }

    if node.kind() == "setext_heading" {
        let mut text = String::new();
        let mut level = 2u8;

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let kind = child.kind();
            if kind == "heading_content" || kind == "paragraph" || kind == "inline" {
                if let Some(t) = node_name(&child, source) {
                    text = t.trim().to_string();
                }
            } else if kind == "setext_h1_underline" {
                level = 1;
            } else if kind == "setext_h2_underline" {
                level = 2;
            }
        }

        if !text.is_empty() {
            return Some((level, text));
        }
    }

    None
}

/// `## Title ##` is the heading `Title`; `# C#` keeps its `#`.
fn strip_atx_closing_sequence(text: &str) -> &str {
    let stripped = text.trim_end_matches('#');
    if stripped.len() < text.len() && stripped.ends_with([' ', '\t']) {
        stripped.trim_end()
    } else {
        text
    }
}

fn build_heading_tree(headings: Vec<(u8, String, OutlineRange)>) -> Vec<OutlineNode> {
    let mut roots: Vec<OutlineNode> = Vec::new();
    let mut stack: Vec<(u8, OutlineNode)> = Vec::new();

    for (level, text, range) in headings {
        let node = OutlineNode {
            kind: OutlineKind::Heading { level },
            name: text,
            label: None,
            range,
            children: Vec::new(),
        };

        // Pop everything at same level or deeper
        while let Some((top_level, _)) = stack.last() {
            if *top_level >= level {
                let (_, finished) = stack.pop().unwrap();
                if let Some((_, parent)) = stack.last_mut() {
                    parent.children.push(finished);
                } else {
                    roots.push(finished);
                }
            } else {
                break;
            }
        }

        stack.push((level, node));
    }

    // Flush remaining stack
    while let Some((_, finished)) = stack.pop() {
        if let Some((_, parent)) = stack.last_mut() {
            parent.children.push(finished);
        } else {
            roots.push(finished);
        }
    }

    roots
}

// =============================================================================
// Range-containment nesting (for code languages)
// =============================================================================

fn build_tree_by_containment(mut symbols: Vec<FlatSymbol>, source: &str) -> Vec<OutlineNode> {
    if symbols.is_empty() {
        return Vec::new();
    }
    let lines = LineIndex::new(source);

    // Sort by (start_byte asc, end_byte desc) — parents before children
    symbols.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then(b.end_byte.cmp(&a.end_byte))
    });

    let mut roots: Vec<OutlineNode> = Vec::new();
    // Stack: (end_byte, node)
    let mut stack: Vec<(usize, OutlineNode)> = Vec::new();

    for sym in symbols {
        let node = OutlineNode {
            kind: sym.kind,
            label: declaration_label(&sym, &lines),
            name: sym.name,
            range: sym.range,
            children: Vec::new(),
        };

        // Pop items that don't contain this symbol
        while let Some((top_end, _)) = stack.last() {
            if *top_end <= sym.start_byte {
                let (_, finished) = stack.pop().unwrap();
                if let Some((_, parent)) = stack.last_mut() {
                    parent.children.push(finished);
                } else {
                    roots.push(finished);
                }
            } else {
                break;
            }
        }

        stack.push((sym.end_byte, node));
    }

    // Flush remaining stack
    while let Some((_, finished)) = stack.pop() {
        if let Some((_, parent)) = stack.last_mut() {
            parent.children.push(finished);
        } else {
            roots.push(finished);
        }
    }

    roots
}

// =============================================================================
// Shared recursive walking driver
// =============================================================================
//
// Every language's `extract_X_symbols` walks the tree-sitter AST the same
// way: visit a node, let the language decide what (if anything) to record,
// then recurse into children. The only per-language variation is:
//   1. which node kinds produce a `FlatSymbol`, and
//   2. occasionally, which subset of children to recurse into (e.g. Python
//      skips decorator nodes so nested decls inside decorator arguments
//      aren't picked up, and JS/TS's `export_statement` filters out any
//      nested `export_statement` child to avoid double-visiting).
//
// `classify` captures that per-language logic. It may push zero or more
// symbols for `node`, and returns:
//   - `None` to recurse into all of `node`'s children (the common case), or
//   - `Some(children)` to recurse only into that explicit list (which may
//     be empty, effectively stopping descent into `node`).
fn walk_and_collect<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
    classify: &impl Fn(Node<'tree>, &str, &mut Vec<FlatSymbol>) -> Option<Vec<Node<'tree>>>,
) {
    let next_children = classify(node, source, symbols);

    match next_children {
        Some(children) => {
            for child in children {
                walk_and_collect(child, source, symbols, classify);
            }
        }
        None => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                walk_and_collect(child, source, symbols, classify);
            }
        }
    }
}

// =============================================================================
// Scope-aware walking
// =============================================================================
//
// `walk_and_collect` cannot tell a module-level `const` from one inside a
// function body, or a class member from an object literal's. Languages that
// need the difference use `walk_scoped`, where every node is classified with
// the `Scope` its parent chose for it.

/// What kind of region a node sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// File, module or namespace level.
    Top,
    /// Directly inside a type's member list.
    Type,
    /// Inside a function body or an expression: locals are not symbols.
    Body,
}

#[derive(Clone, Copy)]
struct Scope<'tree> {
    place: Place,
    /// A node that only prefixes the declaration below it (`export …`,
    /// `template <…> …`, `typedef …`). The declaration takes its range, so
    /// the label starts at the prefix.
    wrapper: Option<Node<'tree>>,
}

impl<'tree> Scope<'tree> {
    fn at(place: Place) -> Self {
        Self {
            place,
            wrapper: None,
        }
    }

    /// The same place, for children of a node that is not a wrapper.
    fn inner(self) -> Self {
        Self::at(self.place)
    }

    fn wrapped(self, wrapper: Node<'tree>) -> Self {
        Self {
            place: self.place,
            wrapper: Some(self.outer(wrapper)),
        }
    }

    /// The node whose range a declaration at `node` should take.
    fn outer(self, node: Node<'tree>) -> Node<'tree> {
        self.wrapper.unwrap_or(node)
    }
}

/// Records symbols for a node and returns the scope for its children, or
/// `None` to skip them.
type ScopedClassifier =
    for<'tree> fn(Node<'tree>, Scope<'tree>, &str, &mut Vec<FlatSymbol>) -> Option<Scope<'tree>>;

fn walk_scoped<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
    classify: ScopedClassifier,
) {
    let Some(inner) = classify(node, scope, source, symbols) else {
        return;
    };
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_scoped(child, inner, source, symbols, classify);
    }
}

fn scoped_symbols(root: Node, source: &str, classify: ScopedClassifier) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_scoped(root, Scope::at(Place::Top), source, &mut symbols, classify);
    symbols
}

fn field_text<'a>(node: &Node, field: &str, source: &'a str) -> Option<&'a str> {
    node_name(&node.child_by_field_name(field)?, source)
}

fn child_of_kind<'tree>(node: &Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let child = node
        .children(&mut cursor)
        .find(|child| child.kind() == kind);
    child
}

/// Record `outer` as a `kind` named by `node`'s `name` field.
fn push_named(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    node: &Node,
    outer: &Node,
    source: &str,
) {
    if let Some(name) = field_text(node, "name", source).filter(|name| !name.is_empty()) {
        symbols.push(flat_sym(kind, name, outer));
    }
}

/// A symbol ranging from the start of `start` to the end of `end`.
fn flat_sym_span(kind: OutlineKind, name: &str, start: &Node, end: &Node) -> FlatSymbol {
    let mut sym = flat_sym(kind, name, start);
    if end.end_byte() >= sym.start_byte {
        sym.end_byte = end.end_byte();
        sym.range.end_line = end.end_position().row;
        sym.range.end_col = end.end_position().column;
    }
    sym
}

/// Start `sym` at `start_byte` (inside it), so its label drops what comes
/// before on the line: a tag's `<`, a key's opening quote.
fn starting_at(mut sym: FlatSymbol, start_byte: usize) -> FlatSymbol {
    if (sym.start_byte..sym.end_byte).contains(&start_byte) {
        sym.start_byte = start_byte;
    }
    sym
}

/// One row per name declared by the statement `outer`, each given with the
/// node that bounds it (its declarator). A lone name owns the whole
/// statement. Of several (`int x, y;`), the first keeps the statement's
/// leading keywords and the rest stand alone, so the rows are siblings
/// instead of nesting inside each other.
fn push_declared(
    symbols: &mut Vec<FlatSymbol>,
    outer: &Node,
    declared: &[(OutlineKind, &str, Node)],
) {
    match declared {
        [] => {}
        [(kind, name, _)] => symbols.push(flat_sym(*kind, name, outer)),
        [(kind, name, extent), rest @ ..] => {
            symbols.push(flat_sym_span(*kind, name, outer, extent));
            for (kind, name, extent) in rest {
                symbols.push(flat_sym(*kind, name, extent));
            }
        }
    }
}

// =============================================================================
// Rust symbol extraction
// =============================================================================

fn extract_rust_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_rust_node)
}

fn classify_rust_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    let kind = match node.kind() {
        "function_item" | "function_signature_item" | "macro_definition" => OutlineKind::Function,
        "struct_item" | "union_item" => OutlineKind::Struct,
        "enum_item" => OutlineKind::Enum,
        "enum_variant" => OutlineKind::EnumVariant,
        "trait_item" => OutlineKind::Trait,
        "type_item" | "associated_type" => OutlineKind::Interface,
        "mod_item" => OutlineKind::Module,
        "field_declaration" => OutlineKind::Field,
        "const_item" | "static_item" if scope.place != Place::Body => OutlineKind::Constant,
        "impl_item" => {
            if let Some(name) = field_text(&node, "type", source) {
                let label = match field_text(&node, "trait", source) {
                    Some(trait_name) => format!("{} for {}", trait_name, name),
                    None => name.to_string(),
                };
                symbols.push(flat_sym(OutlineKind::Impl, &label, &node));
            }
            return Some(scope);
        }
        "block" => return Some(Scope::at(Place::Body)),
        _ => return Some(scope),
    };
    push_named(symbols, kind, &node, &node, source);
    Some(scope)
}

// =============================================================================
// TypeScript/JavaScript symbol extraction
// =============================================================================

fn extract_js_ts_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_js_ts_node)
}

fn js_is_function(node: &Node) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "generator_function" | "function"
    )
}

/// `Place::Top` is module or namespace level, object literals there
/// included (their methods are symbols); `Place::Type` is a class or
/// interface body.
fn classify_js_ts_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    let outer = scope.outer(node);
    let place = scope.place;
    match node.kind() {
        "export_statement" => {
            // `export default function () {}`, `export default { … }`
            if let (None, Some(value), Some(keyword)) = (
                node.child_by_field_name("declaration"),
                node.child_by_field_name("value"),
                child_of_kind(&node, "default"),
            ) {
                let kind = match value.kind() {
                    "identifier" => None,
                    "class" => Some(OutlineKind::Class),
                    _ if js_is_function(&value) => Some(OutlineKind::Function),
                    _ => Some(OutlineKind::Constant),
                };
                if let (Some(kind), Some(name)) = (kind, node_name(&keyword, source)) {
                    symbols.push(flat_sym(kind, name, &node));
                }
            }
            return Some(scope.wrapped(node));
        }
        "ambient_declaration" => return Some(scope.wrapped(node)),
        "decorator" => return None,
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            push_named(symbols, OutlineKind::Function, &node, &outer, source);
            return Some(Scope::at(Place::Body));
        }
        "class_declaration" | "abstract_class_declaration" => {
            push_named(symbols, OutlineKind::Class, &node, &outer, source);
        }
        "interface_declaration" => {
            push_named(symbols, OutlineKind::Interface, &node, &outer, source);
        }
        "type_alias_declaration" => {
            push_named(symbols, OutlineKind::Interface, &node, &outer, source);
            // Only the members of a directly aliased object type are symbols.
            if let Some(value) = node
                .child_by_field_name("value")
                .filter(|value| value.kind() == "object_type")
            {
                walk_scoped(
                    value,
                    Scope::at(Place::Type),
                    source,
                    symbols,
                    classify_js_ts_node,
                );
            }
            return None;
        }
        "internal_module" | "module" => {
            push_named(symbols, OutlineKind::Namespace, &node, &outer, source);
            // A namespace body is a block, but its statements are top level.
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for child in body.children(&mut cursor) {
                    walk_scoped(
                        child,
                        Scope::at(Place::Top),
                        source,
                        symbols,
                        classify_js_ts_node,
                    );
                }
            }
            return None;
        }
        "enum_declaration" => {
            push_named(symbols, OutlineKind::Enum, &node, &outer, source);
            if let Some(body) = node.child_by_field_name("body") {
                let mut cursor = body.walk();
                for member in body.named_children(&mut cursor) {
                    let name_node = match member.kind() {
                        "enum_assignment" => member.child_by_field_name("name"),
                        "property_identifier" | "string" => Some(member),
                        _ => None,
                    };
                    if let Some(name) = name_node.and_then(|name| node_name(&name, source)) {
                        symbols.push(flat_sym(OutlineKind::EnumVariant, name, &member));
                    }
                }
            }
            return None;
        }
        "class_body" | "interface_body" => return Some(Scope::at(Place::Type)),
        "method_definition" => {
            if place != Place::Body {
                push_named(symbols, OutlineKind::Method, &node, &node, source);
            }
            return Some(Scope::at(Place::Body));
        }
        "abstract_method_signature" | "method_signature" if place == Place::Type => {
            push_named(symbols, OutlineKind::Method, &node, &node, source);
            return Some(Scope::at(Place::Body));
        }
        "public_field_definition" | "field_definition" | "property_signature"
            if place == Place::Type =>
        {
            let name = node
                .child_by_field_name("name")
                .or_else(|| node.child_by_field_name("property"))
                .and_then(|name| node_name(&name, source));
            let kind = match node.child_by_field_name("value") {
                Some(value) if js_is_function(&value) => OutlineKind::Method,
                _ => OutlineKind::Property,
            };
            if let Some(name) = name {
                symbols.push(flat_sym(kind, name, &node));
            }
            return Some(Scope::at(Place::Body));
        }
        // `{ handler: () => {} }` in a module-level object
        "pair" if place == Place::Top => {
            let is_function = node
                .child_by_field_name("value")
                .is_some_and(|value| js_is_function(&value));
            if let Some(name) = field_text(&node, "key", source).filter(|_| is_function) {
                symbols.push(flat_sym(OutlineKind::Method, name, &node));
            }
        }
        // `exports.run = function () {}`, `Foo.prototype.bar = () => {}`
        "assignment_expression" if place == Place::Top => {
            let defines = node
                .child_by_field_name("right")
                .is_some_and(|right| js_is_function(&right) || right.kind() == "class");
            let name_node = node
                .child_by_field_name("left")
                .and_then(|left| match left.kind() {
                    "member_expression" => left.child_by_field_name("property"),
                    "identifier" => Some(left),
                    _ => None,
                });
            if let Some(name) = name_node
                .filter(|_| defines)
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "lexical_declaration" | "variable_declaration" if place == Place::Top => {
            let mut cursor = node.walk();
            let mut declared = Vec::new();
            for declarator in node.named_children(&mut cursor) {
                if declarator.kind() != "variable_declarator" {
                    continue;
                }
                // Destructuring patterns introduce no single name.
                let Some(name) = declarator
                    .child_by_field_name("name")
                    .filter(|name| name.kind() == "identifier")
                    .and_then(|name| node_name(&name, source))
                else {
                    continue;
                };
                let kind = match declarator.child_by_field_name("value") {
                    Some(value) if js_is_function(&value) => OutlineKind::Function,
                    Some(value) if value.kind() == "class" => OutlineKind::Class,
                    _ => OutlineKind::Constant,
                };
                declared.push((kind, name, declarator));
            }
            push_declared(symbols, &outer, &declared);
        }
        "statement_block" | "switch_body" | "for_statement" | "for_in_statement"
        | "class_static_block" => return Some(Scope::at(Place::Body)),
        _ if js_is_function(&node) => return Some(Scope::at(Place::Body)),
        _ => {}
    }

    Some(scope.inner())
}

// =============================================================================
// Python symbol extraction
// =============================================================================

fn extract_python_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_python_node);
    symbols
}

fn classify_python_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "function_definition" => {
            if let Some(name_node) = child_by_field(&node, "name") {
                if let Some(name) = node_name(&name_node, source) {
                    symbols.push(flat_sym(OutlineKind::Function, name, &node));
                }
            }
        }
        "class_definition" => {
            if let Some(name_node) = child_by_field(&node, "name") {
                if let Some(name) = node_name(&name_node, source) {
                    symbols.push(flat_sym(OutlineKind::Class, name, &node));
                }
            }
        }
        "decorated_definition" => {
            let mut cursor = node.walk();
            let children: Vec<Node> = node
                .children(&mut cursor)
                .filter(|c| c.kind() == "function_definition" || c.kind() == "class_definition")
                .collect();
            return Some(children);
        }
        _ => {}
    }

    None
}

// =============================================================================
// Go symbol extraction
// =============================================================================

fn extract_go_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_go_node)
}

fn classify_go_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    match node.kind() {
        "function_declaration" => {
            push_named(symbols, OutlineKind::Function, &node, &node, source);
        }
        "method_declaration" | "method_elem" | "method_spec" => {
            push_named(symbols, OutlineKind::Method, &node, &node, source);
        }
        "block" | "func_literal" => return Some(Scope::at(Place::Body)),
        "type_declaration" => {
            let specs = go_specs(&node);
            // `type S struct` reads from the keyword; members of a
            // `type ( … )` group carry it as context instead.
            let alone = specs.len() == 1 && !go_is_grouped(&node);
            let first = symbols.len();
            for spec in &specs {
                let kind = match spec.child_by_field_name("type").map(|ty| ty.kind()) {
                    Some("struct_type") => OutlineKind::Struct,
                    _ => OutlineKind::Interface,
                };
                push_named(
                    symbols,
                    kind,
                    spec,
                    if alone { &node } else { spec },
                    source,
                );
            }
            if !alone {
                symbols[first..].iter_mut().for_each(|s| s.context = "type");
            }
        }
        "const_declaration" | "var_declaration" if scope.place != Place::Body => {
            let specs = go_specs(&node);
            let alone = specs.len() == 1 && !go_is_grouped(&node);
            let first = symbols.len();
            for spec in &specs {
                let declared = go_names(spec, OutlineKind::Constant, source);
                push_declared(symbols, if alone { &node } else { spec }, &declared);
            }
            if !alone {
                let keyword = if node.kind() == "const_declaration" {
                    "const"
                } else {
                    "var"
                };
                symbols[first..]
                    .iter_mut()
                    .for_each(|s| s.context = keyword);
            }
        }
        "field_declaration" => {
            let declared = go_names(&node, OutlineKind::Field, source);
            if declared.is_empty() {
                // Embedded field: named by its type.
                let name = node
                    .child_by_field_name("type")
                    .and_then(go_embedded_type_name)
                    .and_then(|name| node_name(&name, source));
                if let Some(name) = name {
                    symbols.push(flat_sym(OutlineKind::Field, name, &node));
                }
            } else {
                push_declared(symbols, &node, &declared);
            }
        }
        _ => {}
    }

    Some(scope.inner())
}

fn go_is_grouped(declaration: &Node) -> bool {
    let mut cursor = declaration.walk();
    let grouped = declaration
        .children(&mut cursor)
        .any(|child| child.kind() == "(" || child.kind().ends_with("_spec_list"));
    grouped
}

/// The `*_spec` nodes of a declaration, looking through a `*_spec_list`.
fn go_specs<'tree>(declaration: &Node<'tree>) -> Vec<Node<'tree>> {
    let is_spec = |node: &Node| node.kind().ends_with("_spec") || node.kind() == "type_alias";
    let mut specs = Vec::new();
    let mut cursor = declaration.walk();
    for child in declaration.named_children(&mut cursor) {
        if is_spec(&child) {
            specs.push(child);
        } else if child.kind().ends_with("_spec_list") {
            let mut inner = child.walk();
            specs.extend(
                child
                    .named_children(&mut inner)
                    .filter(|node| is_spec(node)),
            );
        }
    }
    specs
}

/// Every `name` of a spec or field (`a, b int` declares two).
fn go_names<'tree, 'a>(
    node: &Node<'tree>,
    kind: OutlineKind,
    source: &'a str,
) -> Vec<(OutlineKind, &'a str, Node<'tree>)> {
    let mut cursor = node.walk();
    node.children_by_field_name("name", &mut cursor)
        // The commas between names carry the field too.
        .filter(|name| name.is_named())
        .filter_map(|name| Some((kind, node_name(&name, source)?, name)))
        .collect()
}

fn go_embedded_type_name(ty: Node<'_>) -> Option<Node<'_>> {
    let mut node = ty;
    for _ in 0..4 {
        node = match node.kind() {
            "type_identifier" => return Some(node),
            "qualified_type" => node.child_by_field_name("name")?,
            "generic_type" => node.child_by_field_name("type")?,
            "pointer_type" => node.named_child(0)?,
            _ => return None,
        };
    }
    None
}

// =============================================================================
// Java symbol extraction
// =============================================================================

fn extract_java_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_java_node);
    symbols
}

fn classify_java_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let kind = match node.kind() {
        "class_declaration" | "record_declaration" => OutlineKind::Class,
        "interface_declaration" | "annotation_type_declaration" => OutlineKind::Interface,
        "enum_declaration" => OutlineKind::Enum,
        "enum_constant" => OutlineKind::EnumVariant,
        "method_declaration"
        | "constructor_declaration"
        | "compact_constructor_declaration"
        | "annotation_type_element_declaration" => OutlineKind::Method,
        "field_declaration" | "constant_declaration" => {
            let kind = if node.kind() == "field_declaration" {
                OutlineKind::Field
            } else {
                OutlineKind::Constant
            };
            let mut cursor = node.walk();
            let declared: Vec<_> = node
                .children_by_field_name("declarator", &mut cursor)
                .filter_map(|declarator| {
                    Some((kind, field_text(&declarator, "name", source)?, declarator))
                })
                .collect();
            push_declared(symbols, &node, &declared);
            return None;
        }
        _ => return None,
    };
    push_named(symbols, kind, &node, &node, source);
    None
}

// =============================================================================
// PHP symbol extraction
// =============================================================================

fn extract_php_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_php_node);
    symbols
}

fn classify_php_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let kind = match node.kind() {
        "class_declaration" => OutlineKind::Class,
        "function_definition" => OutlineKind::Function,
        "method_declaration" => OutlineKind::Method,
        "interface_declaration" => OutlineKind::Interface,
        "trait_declaration" => OutlineKind::Trait,
        "enum_declaration" => OutlineKind::Enum,
        "enum_case" => OutlineKind::EnumVariant,
        "namespace_definition" => OutlineKind::Namespace,
        // `public function __construct(private int $id)`
        "property_promotion_parameter" => OutlineKind::Property,
        "const_declaration" => {
            let mut cursor = node.walk();
            let declared: Vec<_> = node
                .named_children(&mut cursor)
                .filter(|element| element.kind() == "const_element")
                .filter_map(|element| {
                    let name = child_of_kind(&element, "name")?;
                    Some((OutlineKind::Constant, node_name(&name, source)?, element))
                })
                .collect();
            push_declared(symbols, &node, &declared);
            return None;
        }
        "property_declaration" => {
            let mut cursor = node.walk();
            let declared: Vec<_> = node
                .named_children(&mut cursor)
                .filter(|element| element.kind() == "property_element")
                .filter_map(|element| {
                    Some((
                        OutlineKind::Property,
                        field_text(&element, "name", source)?,
                        element,
                    ))
                })
                .collect();
            push_declared(symbols, &node, &declared);
            return None;
        }
        _ => return None,
    };
    push_named(symbols, kind, &node, &node, source);
    None
}

// =============================================================================
// C/C++ symbol extraction
// =============================================================================

fn extract_c_cpp_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_c_cpp_node)
}

/// One classifier serves both grammars: the C++-only node kinds never occur
/// in a C tree.
fn classify_c_cpp_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    let outer = scope.outer(node);
    let place = scope.place;
    match node.kind() {
        "preproc_def" | "preproc_function_def" if place != Place::Body => {
            let kind = if node.kind() == "preproc_def" {
                OutlineKind::Constant
            } else {
                OutlineKind::Function
            };
            push_named(symbols, kind, &node, &node, source);
            return None;
        }
        "function_definition" => {
            let name = node
                .child_by_field_name("declarator")
                .and_then(c_declared_name)
                .and_then(|(name, _)| c_name_text(&name, source));
            if let Some(name) = name {
                let kind = if place == Place::Type {
                    OutlineKind::Method
                } else {
                    OutlineKind::Function
                };
                symbols.push(flat_sym(kind, name, &outer));
            }
            return Some(Scope::at(Place::Body));
        }
        // File-scope variables and prototypes; in a C++ class, the member
        // functions that are only declared.
        "declaration" if place != Place::Body => {
            c_push_declarators(&node, &outer, place, source, symbols);
        }
        "field_declaration" if place == Place::Type => {
            c_push_declarators(&node, &outer, place, source, symbols);
        }
        "type_definition" if place != Place::Body => {
            let ty = node.child_by_field_name("type");
            // `typedef struct Node { … } Node;` is the struct's own row,
            // labelled from `typedef`.
            if ty.is_some_and(|ty| c_is_tagged_definition(&ty)) {
                return Some(scope.wrapped(node));
            }
            let kind = match ty.map(|ty| ty.kind()) {
                Some("struct_specifier" | "union_specifier") => OutlineKind::Struct,
                Some("enum_specifier") => OutlineKind::Enum,
                _ => OutlineKind::Interface,
            };
            let anonymous_body = ty.is_some_and(|ty| ty.child_by_field_name("body").is_some());
            let mut cursor = node.walk();
            let declared: Vec<_> = node
                .children_by_field_name("declarator", &mut cursor)
                .filter_map(|declarator| {
                    let (name, _) = c_declared_name(declarator)?;
                    Some((kind, c_name_text(&name, source)?, declarator))
                })
                .collect();
            if anonymous_body {
                // `typedef struct { … } Name;`: the name follows the body, so
                // a label ending at it would be the closing brace line. An
                // owned copy keeps the label on the declaration's first line.
                for (kind, name, _) in declared {
                    symbols.push(flat_sym_unlabelled(kind, name, &outer));
                }
            } else {
                push_declared(symbols, &outer, &declared);
            }
        }
        "struct_specifier" | "union_specifier" | "class_specifier" | "enum_specifier" => {
            // Without a body this is a use of the type, not its definition.
            node.child_by_field_name("body")?;
            let kind = match node.kind() {
                "class_specifier" => OutlineKind::Class,
                "enum_specifier" => OutlineKind::Enum,
                _ => OutlineKind::Struct,
            };
            match field_text(&node, "name", source) {
                Some(name) => symbols.push(flat_sym(kind, name, &outer)),
                // The members of a local anonymous struct have no row to
                // sit under.
                None if place == Place::Body => return None,
                None => {}
            }
        }
        "field_declaration_list" => return Some(Scope::at(Place::Type)),
        "enumerator" => {
            push_named(symbols, OutlineKind::EnumVariant, &node, &node, source);
            return None;
        }
        "namespace_definition" => {
            push_named(symbols, OutlineKind::Namespace, &node, &outer, source);
            return Some(Scope::at(Place::Top));
        }
        "alias_declaration" | "concept_definition" if place != Place::Body => {
            push_named(symbols, OutlineKind::Interface, &node, &outer, source);
            return None;
        }
        "template_declaration" => return Some(scope.wrapped(node)),
        "template_parameter_list" | "friend_declaration" => return None,
        "compound_statement" | "lambda_expression" => return Some(Scope::at(Place::Body)),
        _ => {}
    }

    Some(scope.inner())
}

fn c_is_tagged_definition(specifier: &Node) -> bool {
    matches!(
        specifier.kind(),
        "struct_specifier" | "union_specifier" | "class_specifier" | "enum_specifier"
    ) && specifier.child_by_field_name("body").is_some()
        && specifier.child_by_field_name("name").is_some()
}

/// Rows for the declarators of a `declaration` or `field_declaration`.
fn c_push_declarators(
    node: &Node,
    outer: &Node,
    place: Place,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) {
    let mut cursor = node.walk();
    let declared: Vec<_> = node
        .children_by_field_name("declarator", &mut cursor)
        .filter_map(|declarator| {
            let (name, is_function) = c_declared_name(declarator)?;
            let kind = match (is_function, place) {
                (true, Place::Type) => OutlineKind::Method,
                (true, _) => OutlineKind::Function,
                (false, Place::Type) => OutlineKind::Field,
                (false, _) => OutlineKind::Constant,
            };
            Some((kind, c_name_text(&name, source)?, declarator))
        })
        .collect();
    // `struct P { … } p;`: the struct has its own row, so `p` must not
    // span (and swallow) it.
    let type_has_row = node
        .child_by_field_name("type")
        .is_some_and(|ty| c_is_tagged_definition(&ty));
    if type_has_row {
        for (kind, name, declarator) in declared {
            symbols.push(flat_sym(kind, name, &declarator));
        }
    } else {
        push_declared(symbols, outer, &declared);
    }
}

/// The node naming what a declarator declares, and whether that is a
/// function (`int f(void)`, but not the function pointer `int (*f)(void)`).
fn c_declared_name(declarator: Node<'_>) -> Option<(Node<'_>, bool)> {
    let mut node = declarator;
    let mut is_function = false;
    for _ in 0..32 {
        match node.kind() {
            "function_declarator" => {
                let inner = node.child_by_field_name("declarator")?;
                is_function |= inner.kind() != "parenthesized_declarator";
                node = inner;
            }
            "pointer_declarator"
            | "reference_declarator"
            | "array_declarator"
            | "parenthesized_declarator"
            | "init_declarator"
            | "attributed_declarator" => {
                let mut cursor = node.walk();
                let inner = node
                    .child_by_field_name("declarator")
                    .or_else(|| node.named_children(&mut cursor).last())?;
                node = inner;
            }
            "operator_cast" => return Some((node, true)),
            "identifier"
            | "field_identifier"
            | "type_identifier"
            | "primitive_type"
            | "qualified_identifier"
            | "destructor_name"
            | "operator_name"
            | "template_function"
            | "template_method" => return Some((node, is_function)),
            _ => return None,
        }
    }
    None
}

fn c_name_text<'a>(name: &Node, source: &'a str) -> Option<&'a str> {
    let text = node_name(name, source)?;
    // `operator bool() const` carries its (empty) parameter list.
    let text = if name.kind() == "operator_cast" {
        text.split('(').next().unwrap_or(text).trim_end()
    } else {
        text
    };
    (!text.is_empty()).then_some(text)
}

// =============================================================================
// C# symbol extraction
// =============================================================================

fn extract_csharp_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_csharp_node);
    symbols
}

fn classify_csharp_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let kind = match node.kind() {
        "namespace_declaration" | "file_scoped_namespace_declaration" => OutlineKind::Namespace,
        "class_declaration" | "record_declaration" => OutlineKind::Class,
        "struct_declaration" | "record_struct_declaration" => OutlineKind::Struct,
        "interface_declaration" => OutlineKind::Interface,
        "enum_declaration" => OutlineKind::Enum,
        "enum_member_declaration" => OutlineKind::EnumVariant,
        "delegate_declaration" => OutlineKind::Function,
        "method_declaration" | "constructor_declaration" | "destructor_declaration" => {
            OutlineKind::Method
        }
        "property_declaration" | "event_declaration" => OutlineKind::Property,
        "indexer_declaration" => {
            if let Some(name) =
                child_of_kind(&node, "this").and_then(|this| node_name(&this, source))
            {
                symbols.push(flat_sym(OutlineKind::Property, name, &node));
            }
            return None;
        }
        // Named `operator +` / `operator int`: the keyword through the
        // operator token or the conversion's target type.
        "operator_declaration" | "conversion_operator_declaration" => {
            let last = node
                .child_by_field_name("operator")
                .or_else(|| node.child_by_field_name("type"));
            let name = child_of_kind(&node, "operator")
                .zip(last)
                .and_then(|(keyword, last)| source.get(keyword.start_byte()..last.end_byte()));
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Method, name, &node));
            }
            return None;
        }
        "field_declaration" | "event_field_declaration" => {
            if let Some(variables) = child_of_kind(&node, "variable_declaration") {
                let mut cursor = variables.walk();
                let declared: Vec<_> = variables
                    .named_children(&mut cursor)
                    .filter(|declarator| declarator.kind() == "variable_declarator")
                    .filter_map(|declarator| {
                        Some((
                            OutlineKind::Field,
                            field_text(&declarator, "name", source)?,
                            declarator,
                        ))
                    })
                    .collect();
                push_declared(symbols, &node, &declared);
            }
            return None;
        }
        _ => return None,
    };
    push_named(symbols, kind, &node, &node, source);
    None
}

// =============================================================================
// Swift symbol extraction
// =============================================================================

fn extract_swift_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_swift_node)
}

fn classify_swift_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    let in_type = scope.place == Place::Type;
    match node.kind() {
        // One node kind for every nominal type; the keyword tells them apart.
        "class_declaration" => {
            let keyword = node.child_by_field_name("declaration_kind");
            let kind = match keyword.map(|keyword| keyword.kind()) {
                Some("struct") => OutlineKind::Struct,
                Some("enum") => OutlineKind::Enum,
                Some("extension") => OutlineKind::Impl,
                _ => OutlineKind::Class,
            };
            push_named(symbols, kind, &node, &node, source);
        }
        "protocol_declaration" => {
            push_named(symbols, OutlineKind::Interface, &node, &node, source);
        }
        "class_body" | "enum_class_body" | "protocol_body" => {
            return Some(Scope::at(Place::Type));
        }
        "function_declaration" | "protocol_function_declaration" => {
            let kind = if in_type {
                OutlineKind::Method
            } else {
                OutlineKind::Function
            };
            push_named(symbols, kind, &node, &node, source);
            return Some(Scope::at(Place::Body));
        }
        // Named by their keyword.
        "init_declaration" | "deinit_declaration" | "subscript_declaration" => {
            let keyword = match node.kind() {
                "init_declaration" => "init",
                "deinit_declaration" => "deinit",
                _ => "subscript",
            };
            if let Some(name) =
                child_of_kind(&node, keyword).and_then(|keyword| node_name(&keyword, source))
            {
                symbols.push(flat_sym(OutlineKind::Method, name, &node));
            }
            return Some(Scope::at(Place::Body));
        }
        "property_declaration" | "protocol_property_declaration" => {
            if scope.place != Place::Body {
                let kind = if in_type {
                    OutlineKind::Property
                } else {
                    OutlineKind::Constant
                };
                let mut cursor = node.walk();
                let declared: Vec<_> = node
                    .children_by_field_name("name", &mut cursor)
                    .filter_map(|pattern| {
                        // A tuple pattern binds no single name.
                        let bound = pattern.child_by_field_name("bound_identifier")?;
                        Some((kind, node_name(&bound, source)?, pattern))
                    })
                    .collect();
                push_declared(symbols, &node, &declared);
            }
            return Some(Scope::at(Place::Body));
        }
        "enum_entry" => {
            let mut cursor = node.walk();
            let declared: Vec<_> = node
                .children_by_field_name("name", &mut cursor)
                .filter(|name| name.is_named())
                .filter_map(|name| {
                    Some((OutlineKind::EnumVariant, node_name(&name, source)?, name))
                })
                .collect();
            push_declared(symbols, &node, &declared);
            return None;
        }
        "typealias_declaration" | "associatedtype_declaration" => {
            push_named(symbols, OutlineKind::Interface, &node, &node, source);
            return None;
        }
        "function_body"
        | "lambda_literal"
        | "if_statement"
        | "guard_statement"
        | "for_statement"
        | "while_statement"
        | "repeat_while_statement"
        | "do_statement"
        | "switch_statement" => return Some(Scope::at(Place::Body)),
        _ => {}
    }

    Some(scope.inner())
}

// =============================================================================
// Ruby symbol extraction
// =============================================================================

fn extract_ruby_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_ruby_node)
}

fn classify_ruby_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    match node.kind() {
        "class" => push_named(symbols, OutlineKind::Class, &node, &node, source),
        "module" => push_named(symbols, OutlineKind::Module, &node, &node, source),
        // `class << self`
        "singleton_class" => {
            if let Some(name) = field_text(&node, "value", source) {
                symbols.push(flat_sym(OutlineKind::Class, name, &node));
            }
        }
        "method" | "singleton_method" => {
            push_named(symbols, OutlineKind::Method, &node, &node, source);
            return Some(Scope::at(Place::Body));
        }
        "block" | "do_block" | "lambda" => return Some(Scope::at(Place::Body)),
        "assignment" if scope.place != Place::Body => {
            let name = node
                .child_by_field_name("left")
                .filter(|left| left.kind() == "constant")
                .and_then(|left| node_name(&left, source));
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
        }
        // `attr_reader :a, :b`
        "call" if scope.place != Place::Body => {
            let is_attr = node.child_by_field_name("receiver").is_none()
                && matches!(
                    field_text(&node, "method", source),
                    Some("attr_reader" | "attr_writer" | "attr_accessor")
                );
            if let Some(arguments) = node.child_by_field_name("arguments").filter(|_| is_attr) {
                let mut cursor = arguments.walk();
                let declared: Vec<_> = arguments
                    .named_children(&mut cursor)
                    .filter(|argument| argument.kind() == "simple_symbol")
                    .filter_map(|argument| {
                        let name = node_name(&argument, source)?.strip_prefix(':')?;
                        Some((OutlineKind::Property, name, argument))
                    })
                    .collect();
                push_declared(symbols, &node, &declared);
                return None;
            }
        }
        _ => {}
    }

    Some(scope.inner())
}

// =============================================================================
// Lua symbol extraction
// =============================================================================

fn extract_lua_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    scoped_symbols(root, source, classify_lua_node)
}

fn classify_lua_node<'tree>(
    node: Node<'tree>,
    scope: Scope<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope<'tree>> {
    match node.kind() {
        "function_declaration" => {
            push_named(symbols, OutlineKind::Function, &node, &node, source);
            return Some(Scope::at(Place::Body));
        }
        "function_definition" => return Some(Scope::at(Place::Body)),
        // `local f = function() end`: the assignment below takes `local`.
        "variable_declaration" if scope.place == Place::Top => {
            return Some(scope.wrapped(node));
        }
        // `M.run = function() end`
        "assignment_statement" if scope.place == Place::Top => {
            let mut cursor = node.walk();
            let mut targets = Vec::new();
            let mut values = Vec::new();
            for list in node.named_children(&mut cursor) {
                let into = match list.kind() {
                    "variable_list" => &mut targets,
                    "expression_list" => &mut values,
                    _ => continue,
                };
                let mut inner = list.walk();
                into.extend(list.named_children(&mut inner));
            }
            let declared: Vec<_> = targets
                .iter()
                .zip(&values)
                .filter(|(_, value)| value.kind() == "function_definition")
                .filter_map(|(target, _)| {
                    Some((OutlineKind::Function, node_name(target, source)?, *target))
                })
                .collect();
            push_declared(symbols, &scope.outer(node), &declared);
        }
        // `{ run = function() end }` in a module-level table
        "field" if scope.place == Place::Top => {
            let is_function = node
                .child_by_field_name("value")
                .is_some_and(|value| value.kind() == "function_definition");
            let name = node
                .child_by_field_name("name")
                .filter(|name| is_function && name.kind() == "identifier")
                .and_then(|name| node_name(&name, source));
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        _ => {}
    }

    Some(scope.inner())
}

// =============================================================================
// YAML symbol extraction
// =============================================================================

fn extract_yaml_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_yaml_node);
    symbols
}

fn classify_yaml_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "block_mapping_pair" | "flow_pair" => {
            if let Some(key_node) = child_by_field(&node, "key") {
                if let Some(key_text) = node_name(&key_node, source) {
                    let name = key_text.trim().trim_matches('"').trim_matches('\'');
                    if !name.is_empty() {
                        let name_start = name.as_ptr() as usize - source.as_ptr() as usize;
                        symbols.push(starting_at(
                            flat_sym(OutlineKind::Property, name, &node),
                            name_start,
                        ));
                    }
                }
            }
        }
        _ => {}
    }

    None
}

// =============================================================================
// HTML symbol extraction
// =============================================================================

/// Tags worth showing in the outline (structural/semantic elements)
const HTML_OUTLINE_TAGS: &[&str] = &[
    "html", "head", "body", "header", "footer", "nav", "main", "aside", "section", "article",
    "div", "form", "table", "thead", "tbody", "tfoot", "ul", "ol", "dl", "details", "dialog",
    "fieldset", "figure", "template", "slot",
];

fn extract_html_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_html_node);
    symbols
}

fn classify_html_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    if node.kind() == "element" {
        if let Some(start_tag) = node.child_by_field_name("start_tag").or_else(|| {
            node.children(&mut node.walk())
                .find(|c| c.kind() == "start_tag")
        }) {
            if let Some(tag_name_node) = start_tag
                .children(&mut start_tag.walk())
                .find(|c| c.kind() == "tag_name")
            {
                if let Some(tag_name) = node_name(&tag_name_node, source) {
                    let tag_lower = tag_name.to_lowercase();
                    if HTML_OUTLINE_TAGS.contains(&tag_lower.as_str()) {
                        let label = html_element_label(&tag_lower, &start_tag, source);
                        symbols.push(starting_at(
                            flat_sym(OutlineKind::Element, &label, &node),
                            tag_name_node.start_byte(),
                        ));
                    }
                }
            }
        }
    }

    None
}

/// Build a display label like `div#app` or `section.hero` from attributes
fn html_element_label(tag_name: &str, start_tag: &Node, source: &str) -> String {
    let mut id = None;
    let mut class = None;

    let mut cursor = start_tag.walk();
    for attr in start_tag.children(&mut cursor) {
        if attr.kind() != "attribute" {
            continue;
        }
        let attr_name = attr
            .children(&mut attr.walk())
            .find(|c| c.kind() == "attribute_name")
            .and_then(|n| node_name(&n, source));
        let attr_val = attr
            .children(&mut attr.walk())
            .find(|c| c.kind() == "quoted_attribute_value" || c.kind() == "attribute_value")
            .and_then(|n| node_name(&n, source))
            .map(|v| v.trim_matches('"').trim_matches('\''));

        match attr_name {
            Some("id") => id = attr_val.map(|s| s.to_string()),
            Some("class") => class = attr_val.map(|s| s.to_string()),
            _ => {}
        }
    }

    let mut label = tag_name.to_string();
    if let Some(id_val) = id {
        label.push('#');
        label.push_str(&id_val);
    } else if let Some(class_val) = class {
        // Use first class only to keep labels short
        if let Some(first_class) = class_val.split_whitespace().next() {
            label.push('.');
            label.push_str(first_class);
        }
    }
    label
}

// =============================================================================
// Blade symbol extraction
// =============================================================================

/// Structural directives worth showing in the outline.
/// Control flow (@if, @foreach, etc.) and attribute helpers (@class, @checked, etc.)
/// are excluded to reduce noise — they are implementation details, not document structure.
const BLADE_OUTLINE_DIRECTIVES: &[&str] = &[
    // Layout / composition
    "extends",
    "include",
    "includeIf",
    "includeWhen",
    "includeUnless",
    "includeFirst",
    "each",
    // Sections / slots
    "section",
    "yield",
    "fragment",
    // Stacks
    "stack",
    "push",
    "pushOnce",
    "prepend",
    "prependOnce",
    // Special blocks
    "verbatim",
    "once",
    // Livewire
    "livewire",
    "persist",
    "teleport",
    "volt",
    "script",
    "assets",
];

fn extract_blade_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_blade_node);
    symbols
}

fn classify_blade_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        // HTML elements (reuse HTML logic)
        "element" => {
            if let Some(start_tag) = node
                .children(&mut node.walk())
                .find(|c| c.kind() == "start_tag" || c.kind() == "self_closing_tag")
            {
                if let Some(tag_name_node) = start_tag
                    .children(&mut start_tag.walk())
                    .find(|c| c.kind() == "tag_name")
                {
                    if let Some(tag_name) = node_name(&tag_name_node, source) {
                        let tag_lower = tag_name.to_lowercase();
                        // Blade and Livewire components: `<x-card>`, `<livewire:counter />`
                        let component =
                            tag_name.starts_with("x-") || tag_name.starts_with("livewire:");
                        if component {
                            let label = format!("<{}>", tag_name);
                            symbols.push(flat_sym(OutlineKind::Element, &label, &node));
                        } else if HTML_OUTLINE_TAGS.contains(&tag_lower.as_str()) {
                            let label = html_element_label(&tag_lower, &start_tag, source);
                            symbols.push(starting_at(
                                flat_sym(OutlineKind::Element, &label, &node),
                                tag_name_node.start_byte(),
                            ));
                        }
                    }
                }
            }
        }
        // Blade sections: @section, @fragment, @stack, and other structural block directives
        "section" | "fragment" | "stack" | "once" | "verbatim" | "livewire" => {
            let ident = blade_directive_ident(&node, source);
            if let Some(ref name) = ident {
                if !BLADE_OUTLINE_DIRECTIVES.contains(&name.as_str()) {
                    // Not structural — skip pushing a symbol, but still recurse
                    // into children normally (falls through to `None` below).
                    return None;
                }
            }
            let kind = match node.kind() {
                "section" | "fragment" | "stack" => OutlineKind::Section,
                _ => OutlineKind::Directive,
            };
            let label = blade_directive_label(&node, source);
            symbols.push(flat_sym(kind, &label, &node));
            // The inline form (`@section('title', 'Page')`) opens with a plain
            // `directive` child; it is this row, not an inline directive.
            let mut cursor = node.walk();
            let children = node
                .children(&mut cursor)
                .enumerate()
                .filter(|(index, child)| *index != 0 || child.kind() != "directive")
                .map(|(_, child)| child)
                .collect();
            return Some(children);
        }
        // Inline directives: `@extends('layout')`, `@include('nav')`,
        // `@yield('content')`. The parameter is the next sibling.
        "directive" => {
            let ident = node_name(&node, source).and_then(parse_directive_ident);
            if let Some(ident) =
                ident.filter(|ident| BLADE_OUTLINE_DIRECTIVES.contains(&ident.as_str()))
            {
                let parameter = node
                    .next_named_sibling()
                    .filter(|sibling| sibling.kind() == "parameter")
                    .and_then(|parameter| node_name(&parameter, source));
                let label = blade_label(&ident, parameter);
                symbols.push(flat_sym(OutlineKind::Directive, &label, &node));
            }
        }
        // Control flow (conditional, loop, switch) — skip entirely, these are
        // implementation details not document structure. Still recurse for nested elements.
        "conditional" | "loop" | "switch" => {}
        _ => {}
    }

    None
}

/// Extract the directive identifier from a node's raw text by scanning for `@`.
/// Returns just the identifier (e.g. "section", "foreach") without the `@` prefix.
/// This is robust against node ranges that include leading whitespace or control characters.
fn blade_directive_ident(node: &Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let raw = node
        .children(&mut cursor)
        .find(|c| c.kind() == "directive_start" || c.kind() == "directive")
        .and_then(|d| node_name(&d, source))?;

    parse_directive_ident(raw)
}

/// Parse a directive identifier from raw node text.
/// Finds the first `@` and reads the alphanumeric identifier after it.
fn parse_directive_ident(raw: &str) -> Option<String> {
    let at = raw.find('@')?;
    let s = &raw[at + 1..];
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    Some(s[..end].to_string())
}

/// Build a display label for a directive node, e.g. `@section('content')` or `@verbatim`.
fn blade_directive_label(node: &Node, source: &str) -> String {
    let ident = blade_directive_ident(node, source).unwrap_or_else(|| "?".to_string());

    // Try to extract the first string parameter for named directives
    let param = node
        .children(&mut node.walk())
        .find(|c| c.kind() == "parameter")
        .and_then(|p| node_name(&p, source));
    blade_label(&ident, param)
}

/// `@ident('first parameter')`, or `@ident` without a parameter.
fn blade_label(ident: &str, param: Option<&str>) -> String {
    let directive = format!("@{}", ident);

    if let Some(param_text) = param {
        let cleaned = param_text
            .trim_matches(|c: char| c == '(' || c == ')')
            .trim()
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c: char| c == '\'' || c == '"');
        if !cleaned.is_empty() {
            return format!("{}('{}')", directive, cleaned);
        }
    }

    directive
}

// =============================================================================
// Vue SFC symbol extraction
// =============================================================================

fn extract_vue_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_vue_node);
    symbols
}

fn classify_vue_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "element" | "script_element" | "style_element" => {
            if let Some(tag_name) = vue_element_tag_name(node, source) {
                match tag_name.as_str() {
                    "template" | "script" | "style" => {
                        symbols.push(flat_sym(
                            OutlineKind::Section,
                            &format!("<{}>", tag_name),
                            &node,
                        ));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }

    None
}

/// Get the tag name from an HTML element node (element, script_element, style_element)
fn vue_element_tag_name(node: Node, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "start_tag" {
            let mut tag_cursor = child.walk();
            for tag_child in child.children(&mut tag_cursor) {
                if tag_child.kind() == "tag_name" {
                    return node_name(&tag_child, source).map(|s| s.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn test_heading_tree_basic() {
        let headings = vec![
            (
                1,
                "Title".to_string(),
                OutlineRange {
                    start_line: 0,
                    start_col: 0,
                    end_line: 0,
                    end_col: 7,
                },
            ),
            (
                2,
                "Section 1".to_string(),
                OutlineRange {
                    start_line: 2,
                    start_col: 0,
                    end_line: 2,
                    end_col: 12,
                },
            ),
            (
                3,
                "Sub 1.1".to_string(),
                OutlineRange {
                    start_line: 4,
                    start_col: 0,
                    end_line: 4,
                    end_col: 11,
                },
            ),
            (
                2,
                "Section 2".to_string(),
                OutlineRange {
                    start_line: 6,
                    start_col: 0,
                    end_line: 6,
                    end_col: 12,
                },
            ),
        ];

        let tree = build_heading_tree(headings);
        assert_eq!(tree.len(), 1, "Should have one root (H1)");
        assert_eq!(tree[0].name, "Title");
        assert_eq!(tree[0].children.len(), 2, "H1 should have 2 H2 children");
        assert_eq!(tree[0].children[0].name, "Section 1");
        assert_eq!(
            tree[0].children[0].children.len(),
            1,
            "First H2 should have 1 H3 child"
        );
        assert_eq!(tree[0].children[1].name, "Section 2");
    }

    #[test]
    fn test_heading_tree_no_h1() {
        let headings = vec![
            (
                2,
                "A".to_string(),
                OutlineRange {
                    start_line: 0,
                    start_col: 0,
                    end_line: 0,
                    end_col: 4,
                },
            ),
            (
                2,
                "B".to_string(),
                OutlineRange {
                    start_line: 2,
                    start_col: 0,
                    end_line: 2,
                    end_col: 4,
                },
            ),
            (
                3,
                "B1".to_string(),
                OutlineRange {
                    start_line: 4,
                    start_col: 0,
                    end_line: 4,
                    end_col: 6,
                },
            ),
        ];

        let tree = build_heading_tree(headings);
        assert_eq!(tree.len(), 2, "Should have two root H2s");
        assert_eq!(tree[1].children.len(), 1, "Second H2 should have H3 child");
    }

    #[test]
    fn test_containment_nesting() {
        let symbols = vec![
            FlatSymbol {
                kind: OutlineKind::Struct,
                name: "MyStruct".to_string(),
                name_addr: 0,
                context: "",
                start_byte: 0,
                end_byte: 100,
                range: OutlineRange {
                    start_line: 0,
                    start_col: 0,
                    end_line: 5,
                    end_col: 1,
                },
            },
            FlatSymbol {
                kind: OutlineKind::Field,
                name: "field_a".to_string(),
                name_addr: 0,
                context: "",
                start_byte: 20,
                end_byte: 40,
                range: OutlineRange {
                    start_line: 1,
                    start_col: 4,
                    end_line: 1,
                    end_col: 20,
                },
            },
            FlatSymbol {
                kind: OutlineKind::Function,
                name: "standalone".to_string(),
                name_addr: 0,
                context: "",
                start_byte: 110,
                end_byte: 200,
                range: OutlineRange {
                    start_line: 7,
                    start_col: 0,
                    end_line: 10,
                    end_col: 1,
                },
            },
        ];

        let tree = build_tree_by_containment(symbols, "");
        assert_eq!(tree.len(), 2, "Should have struct + standalone fn");
        assert_eq!(tree[0].name, "MyStruct");
        assert_eq!(tree[0].children.len(), 1, "Struct should contain field_a");
        assert_eq!(tree[0].children[0].name, "field_a");
        assert_eq!(tree[1].name, "standalone");
    }

    #[test]
    fn test_parse_directive_ident() {
        // Normal case
        assert_eq!(parse_directive_ident("@section"), Some("section".into()));
        assert_eq!(parse_directive_ident("@foreach"), Some("foreach".into()));
        assert_eq!(parse_directive_ident("@if"), Some("if".into()));

        // With leading whitespace/newlines (the bug case)
        assert_eq!(
            parse_directive_ident("\n        @class"),
            Some("class".into())
        );
        assert_eq!(
            parse_directive_ident("\n\n@forelse"),
            Some("forelse".into())
        );
        assert_eq!(parse_directive_ident("  \t@push"), Some("push".into()));

        // With parameters after
        assert_eq!(
            parse_directive_ident("@section('content')"),
            Some("section".into())
        );

        // No @ sign
        assert_eq!(parse_directive_ident("noatsign"), None);

        // Empty after @
        assert_eq!(parse_directive_ident("@"), None);
    }

    #[test]
    fn applescript_outline_contains_handlers_and_properties() {
        let source = "property greeting : \"Hello\"\n\non greet(personName)\n\treturn personName\nend greet\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_applescript::language())
            .expect("AppleScript grammar should load");
        let tree = parser
            .parse(source, None)
            .expect("AppleScript source should parse");

        let outline = extract_outline(&tree, source, LanguageId::AppleScript, 1);
        assert!(outline
            .roots
            .iter()
            .any(|node| { node.kind == OutlineKind::Property && node.name == "greeting" }));
        assert!(outline
            .roots
            .iter()
            .any(|node| { node.kind == OutlineKind::Function && node.name == "greet" }));
    }

    #[test]
    fn extended_languages_extract_top_level_symbols() {
        let cases = [
            (LanguageId::CSharp, tree_sitter_c_sharp::LANGUAGE.into(), "class Greeter { string Greet(string name) { return name; } }", "Greeter"),
            (LanguageId::Ruby, tree_sitter_ruby::LANGUAGE.into(), "class Greeter\n  def greet(name) = name\nend\n", "Greeter"),
            (LanguageId::Lua, tree_sitter_lua::LANGUAGE.into(), "function greet(name) return name end", "greet"),
            (LanguageId::R, tree_sitter_r::LANGUAGE.into(), "greet <- function(name) { name }", "greet"),
            (LanguageId::Swift, tree_sitter_swift::LANGUAGE.into(), "func greet(name: String) -> String { name }", "greet"),
            (LanguageId::Elixir, tree_sitter_elixir::LANGUAGE.into(), "defmodule Greeter do\n  def greet(name), do: name\nend", "Greeter"),
            (LanguageId::Gleam, tree_sitter_gleam::LANGUAGE.into(), "pub fn greet(name: String) { name }", "greet"),
            (LanguageId::Solidity, tree_sitter_solidity::LANGUAGE.into(), "contract Greeter { function greet(string memory name) public pure returns (string memory) { return name; } }", "Greeter"),
            (LanguageId::Kotlin, tree_sitter_kotlin_ng::LANGUAGE.into(), "class Greeter { fun greet(name: String): String = name }", "Greeter"),
            (LanguageId::Dart, tree_sitter_dart::LANGUAGE.into(), "class Greeter { String greet(String name) => name; }", "Greeter"),
            (LanguageId::Vhdl, tree_sitter_vhdl::LANGUAGE.into(), "entity greeter is end entity;", "greeter"),
            (LanguageId::Protobuf, tree_sitter_proto::LANGUAGE.into(), "message Greeter { string name = 1; }", "Greeter"),
            (LanguageId::Pkl, tree_sitter_pkl::LANGUAGE.into(), "class Greeter { name: String }", "Greeter"),
            (LanguageId::Wit, tree_sitter_wit::LANGUAGE.into(), "interface greeter { greet: func(name: string) -> string; }", "greeter"),
            (LanguageId::Nim, tree_sitter_nim::language(), "proc greet(name: string): string = name", "greet"),
            (LanguageId::Wgsl, tree_sitter_wgsl_bevy::LANGUAGE.into(), "fn greet(name: u32) -> u32 { return name; }", "greet"),
            (LanguageId::V, tree_sitter_v::LANGUAGE.into(), "fn greet(name string) string { return name }", "greet"),
        ];

        for (language, grammar, source, expected) in cases {
            let mut parser = tree_sitter::Parser::new();
            parser.set_language(&grammar).expect("grammar should load");
            let tree = parser.parse(source, None).expect("source should parse");
            let outline = extract_outline(&tree, source, language, 1);
            assert!(
                outline.roots.iter().any(|node| node.name == expected),
                "{language:?}: expected {expected}, got {:?}; tree: {}",
                outline
                    .roots
                    .iter()
                    .map(|node| &node.name)
                    .collect::<Vec<_>>(),
                tree.root_node().to_sexp()
            );
        }
    }

    #[test]
    fn markdown_outline_through_the_real_worker_path() {
        // Exactly what the syntax worker does (runtime/app.rs): parse via
        // ParserState (injection-aware), then extract from the cached tree.
        use crate::syntax::ParserState;

        let source = "# Title\n\ntext\n\n## Section A\n\n### Sub A1\n";
        let doc_id = crate::model::DocumentId(1);
        let mut parser_state = ParserState::new();
        parser_state.parse_and_highlight(source, LanguageId::Markdown, doc_id, 1);
        let (tree, lang) = parser_state
            .get_cached_tree(doc_id)
            .expect("markdown parse must cache a tree");
        let outline = extract_outline(tree, source, lang, 1);
        assert_eq!(
            outline.roots.len(),
            1,
            "one H1 root, got {:?}",
            outline.roots
        );
        assert_eq!(outline.roots[0].name, "Title");
        assert_eq!(outline.roots[0].children[0].name, "Section A");
    }

    #[test]
    fn markdown_headings_nest_by_level() {
        let source = "# Title\n\ntext\n\n## Section A\n\n### Sub A1\n\n## Section B\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_md::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(source, None).unwrap();
        let outline = extract_outline(&tree, source, LanguageId::Markdown, 1);
        assert_eq!(outline.roots.len(), 1);
        let title = &outline.roots[0];
        assert_eq!(title.name, "Title");
        assert_eq!(title.children.len(), 2);
        assert_eq!(title.children[0].name, "Section A");
        assert_eq!(title.children[0].children[0].name, "Sub A1");
        assert_eq!(title.children[1].name, "Section B");
    }

    fn labels(source: &str, language: LanguageId) -> Vec<(String, usize, usize)> {
        let mut parser = tree_sitter::Parser::new();
        let grammar: tree_sitter::Language = match language {
            LanguageId::Markdown => tree_sitter_md::LANGUAGE.into(),
            _ => tree_sitter_rust::LANGUAGE.into(),
        };
        parser.set_language(&grammar).unwrap();
        let tree = parser.parse(source, None).unwrap();
        let outline = extract_outline(&tree, source, language, 1);
        let mut out = Vec::new();
        fn walk(nodes: &[OutlineNode], out: &mut Vec<(String, usize, usize)>) {
            for node in nodes {
                let label = node.label.as_ref().expect("label");
                out.push((label.text.clone(), label.line, label.col));
                walk(&node.children, out);
            }
        }
        walk(&outline.roots, &mut out);
        out
    }

    #[test]
    fn rust_labels_are_the_declaration_text_up_to_the_name() {
        let source = "pub struct Wörd {\n    pub(crate) len: usize,\n}\n\nimpl<T> fmt::Display for Wörd {\n    pub async fn run(&self) {}\n}\n";
        assert_eq!(
            labels(source, LanguageId::Rust),
            [
                ("pub struct Wörd".to_owned(), 0, 0),
                ("pub(crate) len".to_owned(), 1, 4),
                ("impl<T> fmt::Display for Wörd".to_owned(), 4, 0),
                ("pub async fn run".to_owned(), 5, 4),
            ]
        );
    }

    #[test]
    fn a_name_on_a_later_line_is_labelled_from_that_line() {
        let source = "pub fn\n    late() {}\n";
        assert_eq!(
            labels(source, LanguageId::Rust),
            [("late".to_owned(), 1, 4)]
        );
    }

    #[test]
    fn markdown_labels_keep_the_heading_markers() {
        assert_eq!(
            labels("# Title\n\ntext\n\n## Usage\n", LanguageId::Markdown),
            [("# Title".to_owned(), 0, 0), ("## Usage".to_owned(), 4, 0)]
        );
    }

    /// Outline of `source` as indented `Kind label` lines, for table tests.
    pub(super) fn outline_text(language: LanguageId, source: &str) -> String {
        let definition = crate::syntax::registry::language(language);
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&(definition.parser.as_ref().expect("parser").grammar)())
            .unwrap();
        let tree = parser.parse(source, None).unwrap();
        let outline = extract_outline(&tree, source, language, 1);
        fn walk(nodes: &[OutlineNode], depth: usize, out: &mut String) {
            for node in nodes {
                let text = node.label.as_ref().map_or(node.name.clone(), |label| {
                    if label.context.is_empty() {
                        label.text.clone()
                    } else {
                        format!("{} {}", label.context, label.text)
                    }
                });
                out.push_str(&format!("{}{:?} {}\n", "  ".repeat(depth), node.kind, text));
                walk(&node.children, depth + 1, out);
            }
        }
        let mut out = String::new();
        walk(&outline.roots, 0, &mut out);
        out
    }

    // One realistic source per language, and its whole outline.

    const RUST_SAMPLE: &str = r##"use std::fmt;
pub type Alias<T> = Vec<T>;
macro_rules! my_macro { () => {}; }
pub union U { a: u32, b: f32 }
pub static S: u8 = 1;
const C: u8 = 2;
pub struct Unit;
pub struct Tuple(pub u8, u16);
pub struct Named<T> { pub a: T, b: u8 }
pub enum E { A, B(u8), C { x: u8 } }
pub trait Tr: Sized {
    type Assoc;
    const K: u8;
    fn required(&self) -> u8;
    fn provided(&self) { const INNER: u8 = 1; let x = 1; fn nested() {} }
}
impl<T: Clone> Tr for Named<T> {
    type Assoc = u8;
    const K: u8 = 1;
    fn required(&self) -> u8 { 1 }
}
impl<'a, T> Named<T> where T: Clone { pub(crate) async unsafe fn run(&self) {} }
extern "C" { fn ext(a: u8); static EXT: u8; }
pub mod m { pub fn inner() {} mod deep { struct X; } }
mod decl;
#[derive(Debug)]
pub struct Attr { x: u8 }
fn main() { struct Local { f: u8 } }
"##;

    const TYPE_SCRIPT_SAMPLE: &str = r##"import x from "y";
export abstract class Shape<T> {
  static s = 1;
  #priv = 2;
  private readonly name: string;
  constructor(name: string) { this.name = name; }
  abstract area(): number;
  get n(): string { return this.name; }
  static create(): void { const local = 1; function inner() {} }
  async *gen() {}
}
export default class Def {}
namespace NS { export function inNs() {} export const k = 1; }
declare module "foo" { export function fm(): void; }
module Old { }
interface I<T> { a: string; m(x: T): void; readonly b?: number; new (x: number): I<T>; (y: string): void; [key: string]: any; }
type Alias = { a: 1 };
enum Color { Red, Green = 2 }
declare function decl(x: number): void;
declare const dc: number;
function overload(a: string): void;
function overload(a: any) {}
export const arrow = (a: number) => a, other = 2;
let v = function () {};
var { d1, d2 } = obj;
export function* g() {}
const obj2 = { method() {}, prop: 1, fn: () => {} };
export default function () {}
@Component({ selector: "x" })
export class Cmp {
  @Input() label: string;
  handle = () => {};
}
function withOptions(opts: { inline: string }) {}
if (flag) { const scoped = 1; }
"##;

    const JAVA_SCRIPT_SAMPLE: &str = r##"import a from "b";
class A extends B {
  static s = 1;
  #priv = 2;
  field;
  constructor() { super(); }
  static m() {}
  get x() { return 1; }
  set x(v) {}
  #secret() {}
  async *gen() {}
}
export default class Def {}
export default function named() {}
function f() { const local = 1; function inner() {} class LocalC {} }
const arrow = () => {};
let v = function () {};
var legacy = 1;
export const e = 1;
const [x1, x2] = arr;
module.exports = { f };
exports.h = function () {};
A.prototype.pm = function () {};
describe("suite", () => { it("works", () => {}); });
"##;

    const PYTHON_SAMPLE: &str = r##"import os
CONST = 1
x: int = 2
class A(Base):
    """doc"""
    LEVEL = 1
    def __init__(self):
        self.a = 1
    @property
    def p(self):
        def nested():
            pass
        return 1
    @staticmethod
    async def s():
        pass
    class Inner:
        def m(self): pass
@decorator(lambda: 1)
class B: pass
async def top(a, b=1):
    local = 1
    class Local: pass
def f(): pass
if True:
    def cond(): pass
"##;

    const GO_SAMPLE: &str = r##"package main
import "fmt"
type S struct {
	A int
	b, c string
	Embedded
	*Ptr
}
type I interface {
	M(a int) error
	fmt.Stringer
	N()
}
type T = int
type Named int
type G[T any] struct{ v T }
type (
	X struct{ f int }
	Y interface{ Z() }
)
const C = 1
const (
	A1 = iota
	B1
)
var V int
var (
	v1, v2 = 1, 2
	v3 string
)
func F(a int) int { const local = 1; var lv int; type LT struct{ q int }; return a }
func (s *S) M() {}
func (s S) String() string { return "" }
func Gen[T any](x T) T { return x }
var cfg struct{ Addr string }
var handler = func() { var inner int }
"##;

    const JAVA_SAMPLE: &str = r##"package p;
import java.util.*;
public class A<T> extends B implements I {
  public static final int K = 1;
  private int x, y;
  static { }
  public A() {}
  public void m(int a) { int local = 1; class Local {} }
  class Inner { void im() {} }
  enum E { ONE, TWO(2) { void x() {} }; E() {} E(int a) {} void em() {} }
  interface II { void im(); default void d() {} int CONST = 1; }
}
public record R(int a, String b) { public R { } static int s() { return 1; } }
@interface Ann { String value() default ""; int n(); }
interface J { }
enum Top { A, B }
"##;

    const PHP_SAMPLE: &str = r##"<?php
namespace App\Models;
use Foo\Bar;
const TOP = 1;
define('DEF', 2);
function top(int $a): int { $local = 1; return $a; }
abstract class A extends B implements I {
    use T;
    const C = 1, D = 2;
    public const string E = 'e';
    public static int $s = 1;
    private ?string $name, $other;
    public function __construct(private int $promoted, public readonly string $ro) {}
    abstract protected function ab(): void;
    public static function st() {}
}
interface I { const IC = 1; public function im(); }
trait T { public $tp; function tm() {} }
enum Suit: string { case Hearts = 'H'; case Spades = 'S'; const X = 1; public function label(): string { return ''; } }
final class F {}
$fn = function () {};
"##;

    const C_SAMPLE: &str = r##"#include <stdio.h>
#define MAX 10
#define SQR(x) ((x)*(x))
#ifndef GUARD_H
#define GUARD_H
#endif
typedef int myint;
typedef struct Node { int v; struct Node *next; } Node;
typedef struct { int a; } Anon;
typedef void (*callback)(int);
typedef enum { RED, GREEN } Color;
struct P { int x, y; char *name; int arr[3]; void (*fp)(int); };
union U { int i; float f; };
enum E { A, B = 2 };
struct Fwd;
int global = 1;
static const char *names[] = { "a" };
extern int ext;
int proto(int a);
static void *ptr_proto(void);
int main(int argc, char **argv) { int local = 0; struct L { int q; }; return 0; }
static inline char *ret_ptr(void) { return 0; }
struct P make(void) { struct P p; return p; }
typedef struct {
  int w;
} multi_t;
struct Tagged { int z; } tv, *tp;
"##;

    const CPP_SAMPLE: &str = r##"#include <vector>
#define M 1
namespace ns {
namespace inner { int deep(); }
class C : public B {
public:
  C();
  explicit C(int a) : x(a) {}
  ~C();
  virtual void m() const = 0;
  static int s;
  int x = 0, y;
  void inl() { int local; }
  template <typename U> void tm(U u);
  operator bool() const;
  C& operator=(const C&) = default;
  friend class F;
  using Base = B;
  typedef int my;
  enum class Inner { A, B };
  struct Nested { int n; };
private:
  int *p;
};
C::C() {}
C::~C() {}
void C::m() const {}
}
using Alias = std::vector<int>;
typedef unsigned long ul;
template <typename T> class Tpl { T v; public: T get(); };
template <typename T> T Tpl<T>::get() { return v; }
template <typename T> T tfn(T a) { return a; }
template <typename T> using Vec = std::vector<T>;
enum class E : int { A, B };
enum Old { X, Y };
struct S { int a; void f(); };
union U { int i; };
int g = 1;
constexpr int K = 2;
int proto(int);
int main() { auto l = []{}; return 0; }
namespace { int anon; }
concept Cn = true;
extern "C" { void cfn(); }
template <class T>
struct Multi {
  template <class U> struct Rebind { using other = U; };
};
class Fwd;
"##;

    const C_SHARP_SAMPLE: &str = r##"using System;
namespace A.B {
  public class C<T> : Base, I {
    public const int K = 1;
    private int f1, f2;
    public static readonly string R = "";
    public int P { get; set; }
    public string this[int i] => "";
    public event EventHandler Changed;
    public event EventHandler Ev { add {} remove {} }
    public C() {}
    ~C() {}
    public void M(int a) { int local = 1; void LocalFn() {} }
    public static C<T> operator +(C<T> a, C<T> b) => a;
    public static implicit operator int(C<T> c) => 0;
    class Nested {}
  }
  public struct S { public int X; }
  public interface I { void Im(); int Ip { get; } }
  public enum E { A, B = 2 }
  public record R(int A, string B);
  public record struct RS(int A) { public int Z => 1; }
  public delegate void D(int a);
}
namespace FileScoped;
class After { void M() {} }
"##;

    const SWIFT_SAMPLE: &str = r##"import Foundation
class C: B {
  var x = 1
  let y: Int = 2
  static let shared = C()
  var computed: Int { get { 1 } set { } }
  lazy var lz: Int = 3
  init() {}
  convenience init?(a: Int) { self.init() }
  deinit {}
  func m(a: Int) -> Int { let local = 1; func nested() {}; return a }
  static func s() {}
  subscript(i: Int) -> Int { i }
  class Inner {}
  typealias TA = Int
}
struct S { var a: Int; let b, c: String }
enum E: Int { case a, b; case c(Int); indirect case d(E); var v: Int { 1 }; func f() {} }
protocol P: AnyObject { associatedtype A; func r(); var p: Int { get }; init(x: Int); static func sf(); subscript(i: Int) -> Int { get } }
extension C: P { func r() {} }
extension Array where Element == Int { var total: Int { 0 } }
func top<T>(_ a: T) {}
typealias T = Int
actor A { var st = 0; func af() async {} }
let g = 1
var gv: Int = 2
@main struct App { static func main() {} }
prefix operator +++
struct V: View {
  @State private var n = 0
  var body: some View { let local = 1; return Text("x") }
}
"##;

    const RUBY_SAMPLE: &str = r##"require "x"
TOP = 1
module M
  VERSION = "1"
  class C < B
    LIMIT = 10
    attr_reader :a, :b
    attr_accessor :c
    attr_writer :d
    def initialize(a); @a = a; local = 1; end
    def self.build; end
    def m?; end
    def []=(k, v); end
    private
    def priv; end
    class << self
      def meta; end
    end
    alias_method :n, :m?
    alias old m?
    Inner = Struct.new(:x)
  end
  module Nested; end
  def self.modfn; end
end
class A::B; end
def top; X = 1; end
"##;

    const LUA_SAMPLE: &str = r##"local M = {}
local function lf(a) return a end
function gf() local x = 1 end
function M.f(a) end
function M:method(a) end
function M.a.b.c() end
M.h = function() end
M.sub.k = function() end
local f = function() local inner = function() end end
g = function() end
local a, b = 1, function() end
local t = { m = function() end, n = 1 }
local CONST = 1
if jit then function M.fast() end end
return M
"##;

    const GLEAM_SAMPLE: &str = r##"import gleam/io
pub type T { A B(Int) C(name: String, age: Int) }
pub opaque type O(a) { O(a) }
type Priv
pub fn main() { let x = 1 io.println("x") }
fn priv(a: Int) -> Int { a }
const c = 1
pub const pc: Int = 2
pub type Alias = Int
@external(erlang, "a", "b")
pub fn ext() -> Int
@deprecated("x")
pub fn dep() { 1 }
"##;

    const SOLIDITY_SAMPLE: &str = r##"// SPDX
pragma solidity ^0.8.0;
import "./X.sol";
uint constant TOP = 1;
error TopErr(uint a);
struct TopS { uint a; }
enum TopE { A, B }
function freeFn(uint a) pure returns (uint) { return a; }
type UFix is uint256;
event TopEv(uint a);
interface I { function f() external; event IE(); }
library L { function lf(uint a) internal pure returns (uint) { uint local = 1; return a; } }
abstract contract C is I {
  uint public x;
  mapping(address => uint) private balances;
  address immutable owner;
  uint constant K = 1;
  event E(address indexed a);
  error Err(uint a);
  struct S { uint a; address b; }
  enum En { A, B }
  modifier onlyOwner() { _; }
  constructor(uint a) { x = a; }
  receive() external payable {}
  fallback() external payable {}
  function f() external override {}
  function g(uint a) public view virtual returns (uint) { return a; }
  using L for uint;
  type T is uint;
}
"##;

    const ELIXIR_SAMPLE: &str = r##"defmodule M.N do
  @moduledoc "x"
  @behaviour B
  @type t :: %__MODULE__{}
  @typep p :: integer
  @opaque o :: term
  @callback cb(a :: term) :: term
  @macrocallback mcb(term) :: Macro.t
  @spec f(term) :: term
  @attr 1
  defstruct [:a, b: 1]
  defexception [:message]
  defguard is_x(a) when a > 1
  defguardp is_y(a) when a > 1
  defdelegate d(a), to: Other
  def f(a), do: a
  def f(a, b) when is_integer(a), do: a + b
  defp g(a) do
    x = 1
    a
  end
  defmacro m(a), do: a
  defmacrop mp(a), do: a
  def unquote(name)(), do: 1
  def a <> b, do: 1
  def noargs, do: 1
  def no_parens do
    1
  end
  defmodule Inner do
    def i, do: 1
  end
  test "it works" do
  end
  describe "group" do
    test "inner", %{a: a} do
    end
  end
end
defprotocol P do
  def p(a)
end
defimpl P, for: M.N do
  def p(a), do: a
end
defimpl P, for: [List, Map] do
end
"##;

    const R_SAMPLE: &str = r##"library(x)
f <- function(a) { inner <- function() 1; y <- 2; a }
g = function() 1
h <<- function() 2
function(x) x -> right
CONST <- 1
setClass("Person", representation(name = "character"))
setGeneric("speak", function(obj) standardGeneric("speak"))
setMethod("speak", "Person", function(obj) 1)
Stack <- R6Class("Stack", public = list(items = NULL, push = function(x) { 1 }, pop = function() 2))
obj$method <- function() 1
`my fn` <- function() 1
print.myclass <- function(x, ...) 1
l <- \(x) x
"##;

    const YAML_SAMPLE: &str = r##"version: "3"
services:
  web:
    image: nginx
    ports: [80, 443]
    env: { A: 1, B: 2 }
  "quoted key":
    x: 1
list:
  - name: a
    value: 1
  - name: b
anchors: &a
  k: v
ref: *a
? complex
: value
multi: |
  text: not a key
---
doc2: 1
"##;

    const HTML_SAMPLE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head><title>T</title><style>.a{}</style><script>function f(){}</script></head>
<body class="b c">
<header id="top"><nav><ul><li><a href="#">x</a></li></ul></nav></header>
<main><section class="hero big"><h1>Title</h1><p>t</p><div id="app" class="x"></div></section>
<article><h2>Sub</h2><form id="f"><fieldset><input></fieldset></form><table><thead></thead><tbody></tbody></table></article></main>
<footer></footer><DIV ID="Up"></DIV><custom-el></custom-el>
</body>
</html>
"##;

    const MARKDOWN_SAMPLE: &str = r##"# Title

text

## A `code` *em* [link](x)

Setext
======

Sub
---

```
# not heading
```

> # quoted

- # in list

#### Deep ####

## B
"##;

    const APPLE_SCRIPT_SAMPLE: &str = r##"property greeting : "Hello"
property n : 1
global g
on greet(personName)
	set localVar to 1
	return personName
end greet
on run
	greet("x")
end run
to doThing(a, b)
end doThing
on open theFiles
end open
on labeled for x by y
end labeled
tell application "Finder"
	activate
end tell
script Helper
	property hp : 1
	on helperFn()
	end helperFn
end script
using terms from application "Mail"
end using terms from
"##;

    const BLADE_SAMPLE: &str = r##"@extends('layouts.app')
@section('title', 'Page')
@section('content')
<div id="app" class="x">
  @include('partials.nav', ['a' => 1])
  @if($a)
    <section class="hero">@yield('inner')</section>
  @endif
  @foreach($xs as $x)
    <x-card :item="$x"><x-slot:title>t</x-slot:title></x-card>
  @endforeach
  <livewire:counter />
  @livewire('thing')
  @push('scripts')
    <script>1</script>
  @endpush
  @once
  @endonce
  @verbatim {{ x }} @endverbatim
  @php $a = 1; @endphp
  @component('c') @slot('s') @endslot @endcomponent
</div>
@endsection
@stack('scripts')
"##;

    #[test]
    fn rust_outline() {
        assert_eq!(
            outline_text(LanguageId::Rust, RUST_SAMPLE),
            r##"Interface pub type Alias
Function macro_rules! my_macro
Struct pub union U
  Field a
  Field b
Constant pub static S
Constant const C
Struct pub struct Unit
Struct pub struct Tuple
Struct pub struct Named
  Field pub a
  Field b
Enum pub enum E
  EnumVariant A
  EnumVariant B
  EnumVariant C
    Field x
Trait pub trait Tr
  Interface type Assoc
  Constant const K
  Function fn required
  Function fn provided
    Function fn nested
Impl impl<T: Clone> Tr for Named<T>
  Interface type Assoc
  Constant const K
  Function fn required
Impl impl<'a, T> Named<T>
  Function pub(crate) async unsafe fn run
Function fn ext
Constant static EXT
Module pub mod m
  Function pub fn inner
  Module mod deep
    Struct struct X
Module mod decl
Struct pub struct Attr
  Field x
Function fn main
  Struct struct Local
    Field f
"##
        );
    }

    #[test]
    fn type_script_outline() {
        assert_eq!(
            outline_text(LanguageId::TypeScript, TYPE_SCRIPT_SAMPLE),
            r##"Class export abstract class Shape
  Property static s
  Property #priv
  Property private readonly name
  Method constructor
  Method abstract area
  Method get n
  Method static create
    Function function inner
  Method async *gen
Class export default class Def
Namespace namespace NS
  Function export function inNs
  Constant export const k
Namespace declare module "foo"
  Function export function fm
Namespace module Old
Interface interface I
  Property a
  Method m
  Property readonly b
Interface type Alias
  Property a
Enum enum Color
  EnumVariant Red
  EnumVariant Green
Function declare function decl
Constant declare const dc
Function function overload
Function function overload
Function export const arrow
Constant other
Function let v
Function export function* g
Constant const obj2
  Method method
  Method fn
Function export default
Class export class Cmp
  Property @Input() label
  Method handle
Function function withOptions
"##
        );
    }

    #[test]
    fn java_script_outline() {
        assert_eq!(
            outline_text(LanguageId::JavaScript, JAVA_SCRIPT_SAMPLE),
            r##"Class class A
  Property static s
  Property #priv
  Property field
  Method constructor
  Method static m
  Method get x
  Method set x
  Method #secret
  Method async *gen
Class export default class Def
Function export default function named
Function function f
  Function function inner
  Class class LocalC
Function const arrow
Function let v
Constant var legacy
Constant export const e
Function exports.h
Function A.prototype.pm
"##
        );
    }

    #[test]
    fn python_outline() {
        assert_eq!(
            outline_text(LanguageId::Python, PYTHON_SAMPLE),
            r##"Class class A
  Function def __init__
  Function def p
    Function def nested
  Function async def s
  Class class Inner
    Function def m
Class class B
Function async def top
  Class class Local
Function def f
Function def cond
"##
        );
    }

    #[test]
    fn go_outline() {
        assert_eq!(
            outline_text(LanguageId::Go, GO_SAMPLE),
            r##"Struct type S
  Field A
  Field b
  Field c
  Field Embedded
  Field *Ptr
Interface type I
  Method M
  Method N
Interface type T
Interface type Named
Struct type G
  Field v
Struct type X
  Field f
Interface type Y
  Method Z
Constant const C
Constant const A1
Constant const B1
Constant var V
Constant var v1
Constant var v2
Constant var v3
Function func F
  Struct type LT
    Field q
Method func (s *S) M
Method func (s S) String
Function func Gen
Constant var cfg
  Field Addr
Constant var handler
"##
        );
    }

    #[test]
    fn java_outline() {
        assert_eq!(
            outline_text(LanguageId::Java, JAVA_SAMPLE),
            r##"Class public class A
  Field public static final int K
  Field private int x
  Field y
  Method public A
  Method public void m
    Class class Local
  Class class Inner
    Method void im
  Enum enum E
    EnumVariant ONE
    EnumVariant TWO
      Method void x
    Method E
    Method E
    Method void em
  Interface interface II
    Method void im
    Method default void d
    Constant int CONST
Class public record R
  Method public R
  Method static int s
Interface @interface Ann
  Method String value
  Method int n
Interface interface J
Enum enum Top
  EnumVariant A
  EnumVariant B
"##
        );
    }

    #[test]
    fn php_outline() {
        assert_eq!(
            outline_text(LanguageId::Php, PHP_SAMPLE),
            r##"Namespace namespace App\Models
Constant const TOP
Function function top
Class abstract class A
  Constant const C
  Constant D
  Constant public const string E
  Property public static int $s
  Property private ?string $name
  Property $other
  Method public function __construct
    Property private int $promoted
    Property public readonly string $ro
  Method abstract protected function ab
  Method public static function st
Interface interface I
  Constant const IC
  Method public function im
Trait trait T
  Property public $tp
  Method function tm
Enum enum Suit
  EnumVariant case Hearts
  EnumVariant case Spades
  Constant const X
  Method public function label
Class final class F
"##
        );
    }

    #[test]
    fn c_outline() {
        assert_eq!(
            outline_text(LanguageId::C, C_SAMPLE),
            r##"Constant #define MAX
Function #define SQR
Constant #define GUARD_H
Interface typedef int myint
Struct typedef struct Node
  Field int v
  Field struct Node *next
Struct Anon
  Field int a
Interface typedef void (*callback
Enum Color
  EnumVariant RED
  EnumVariant GREEN
Struct struct P
  Field int x
  Field y
  Field char *name
  Field int arr
  Field void (*fp
Struct union U
  Field int i
  Field float f
Enum enum E
  EnumVariant A
  EnumVariant B
Constant int global
Constant static const char *names
Constant extern int ext
Function int proto
Function static void *ptr_proto
Function int main
  Struct struct L
    Field int q
Function static inline char *ret_ptr
Function struct P make
Struct multi_t
  Field int w
Struct struct Tagged
  Field int z
Constant tv
Constant *tp
"##
        );
    }

    #[test]
    fn cpp_outline() {
        assert_eq!(
            outline_text(LanguageId::Cpp, CPP_SAMPLE),
            r##"Constant #define M
Namespace namespace ns
  Namespace namespace inner
    Function int deep
  Class class C
    Method C
    Method explicit C
    Method ~C
    Method virtual void m
    Field static int s
    Field int x
    Field y
    Method void inl
    Method template <typename U> void tm
    Method operator bool
    Method C& operator=
    Interface using Base
    Interface typedef int my
    Enum enum class Inner
      EnumVariant A
      EnumVariant B
    Struct struct Nested
      Field int n
    Field int *p
  Function C::C
  Function C::~C
  Function void C::m
Interface using Alias
Interface typedef unsigned long ul
Class template <typename T> class Tpl
  Field T v
  Method T get
Function template <typename T> T Tpl<T>::get
Function template <typename T> T tfn
Interface template <typename T> using Vec
Enum enum class E
  EnumVariant A
  EnumVariant B
Enum enum Old
  EnumVariant X
  EnumVariant Y
Struct struct S
  Field int a
  Method void f
Struct union U
  Field int i
Constant int g
Constant constexpr int K
Function int proto
Function int main
Constant int anon
Interface concept Cn
Function void cfn
Struct struct Multi
  Struct template <class U> struct Rebind
    Interface using other
"##
        );
    }

    #[test]
    fn c_sharp_outline() {
        assert_eq!(
            outline_text(LanguageId::CSharp, C_SHARP_SAMPLE),
            r##"Namespace namespace A.B
  Class public class C
    Field public const int K
    Field private int f1
    Field f2
    Field public static readonly string R
    Property public int P
    Property public string this
    Field public event EventHandler Changed
    Property public event EventHandler Ev
    Method public C
    Method ~C
    Method public void M
    Method public static C<T> operator +
    Method public static implicit operator int
    Class class Nested
  Struct public struct S
    Field public int X
  Interface public interface I
    Method void Im
    Property int Ip
  Enum public enum E
    EnumVariant A
    EnumVariant B
  Class public record R
  Class public record struct RS
    Property public int Z
  Function public delegate void D
Namespace namespace FileScoped
Class class After
  Method void M
"##
        );
    }

    #[test]
    fn swift_outline() {
        assert_eq!(
            outline_text(LanguageId::Swift, SWIFT_SAMPLE),
            r##"Class class C
  Property var x
  Property let y
  Property static let shared
  Property var computed
  Property lazy var lz
  Method init
  Method convenience init
  Method deinit
  Method func m
    Function func nested
  Method static func s
  Method subscript
  Class class Inner
  Interface typealias TA
Struct struct S
  Property var a
  Property let b
  Property c
Enum enum E
  EnumVariant case a
  EnumVariant b
  EnumVariant case c
  EnumVariant indirect case d
  Property var v
  Method func f
Interface protocol P
  Interface associatedtype A
  Method func r
  Property var p
  Method init
  Method static func sf
  Method subscript
Impl extension C
  Method func r
Impl extension Array
  Property var total
Function func top
Interface typealias T
Class actor A
  Property var st
  Method func af
Constant let g
Constant var gv
Struct @main struct App
  Method static func main
Struct struct V
  Property @State private var n
  Property var body
"##
        );
    }

    #[test]
    fn ruby_outline() {
        assert_eq!(
            outline_text(LanguageId::Ruby, RUBY_SAMPLE),
            r##"Constant TOP
Module module M
  Constant VERSION
  Class class C
    Constant LIMIT
    Property attr_reader :a
    Property :b
    Property attr_accessor :c
    Property attr_writer :d
    Method def initialize
    Method def self.build
    Method def m?
    Method def []=
    Method def priv
    Class class << self
      Method def meta
    Constant Inner
  Module module Nested
  Method def self.modfn
Class class A::B
Method def top
"##
        );
    }

    #[test]
    fn lua_outline() {
        assert_eq!(
            outline_text(LanguageId::Lua, LUA_SAMPLE),
            r##"Function local function lf
Function function gf
Function function M.f
Function function M:method
Function function M.a.b.c
Function M.h
Function M.sub.k
Function local f
Function g
Function local a, b
Function m
Function function M.fast
"##
        );
    }

    #[test]
    fn gleam_outline() {
        assert_eq!(
            outline_text(LanguageId::Gleam, GLEAM_SAMPLE),
            r##"Enum pub type T
  EnumVariant A
  EnumVariant B
  EnumVariant C
Enum pub opaque type O
  EnumVariant O
Struct type Priv
Function pub fn main
Function fn priv
Constant const c
Constant pub const pc
Interface pub type Alias
Function pub fn ext
Function pub fn dep
"##
        );
    }

    #[test]
    fn solidity_outline() {
        assert_eq!(
            outline_text(LanguageId::Solidity, SOLIDITY_SAMPLE),
            r##"Constant uint constant TOP
Interface error TopErr
Struct struct TopS
  Field uint a
Enum enum TopE
  EnumVariant A
  EnumVariant B
Function function freeFn
Interface type UFix
Interface event TopEv
Interface interface I
  Function function f
  Interface event IE
Module library L
  Function function lf
Class abstract contract C
  Field uint public x
  Field mapping(address => uint) private balances
  Field address immutable owner
  Field uint constant K
  Interface event E
  Interface error Err
  Struct struct S
    Field uint a
    Field address b
  Enum enum En
    EnumVariant A
    EnumVariant B
  Function modifier onlyOwner
  Method constructor
  Method receive
  Method fallback
  Function function f
  Function function g
  Interface type T
"##
        );
    }

    #[test]
    fn elixir_outline() {
        assert_eq!(
            outline_text(LanguageId::Elixir, ELIXIR_SAMPLE),
            r##"Module defmodule M.N
  Interface @type t
  Interface @typep p
  Interface @opaque o
  Function @callback cb
  Function @macrocallback mcb
  Struct defstruct
  Struct defexception
  Function defguard is_x
  Function defguardp is_y
  Function defdelegate d
  Function def f
  Function def f
  Function defp g
  Function defmacro m
  Function defmacrop mp
  Function def unquote(name)
  Function def a <>
  Function def noargs
  Function def no_parens
  Module defmodule Inner
    Function def i
  Function test "it works"
  Module describe "group"
    Function test "inner"
Module defprotocol P
  Function def p
Module defimpl P, for: M.N
  Function def p
Module defimpl P, for: [List, Map]
"##
        );
    }

    #[test]
    fn r_outline() {
        assert_eq!(
            outline_text(LanguageId::R, R_SAMPLE),
            r##"Function f
  Function inner
Function g
Function h
Class setClass("Person"
Function setGeneric("speak"
Function setMethod("speak"
Class Stack
  Method push
  Method pop
Function obj$method
Function `my fn`
Function print.myclass
Function l
"##
        );
    }

    #[test]
    fn yaml_outline() {
        assert_eq!(
            outline_text(LanguageId::Yaml, YAML_SAMPLE),
            r##"Property version
Property services
  Property web
    Property image
    Property ports
    Property env
      Property A
      Property B
  Property quoted key
    Property x
Property list
  Property name
  Property value
  Property name
Property anchors
  Property k
Property ref
Property complex
Property multi
Property doc2
"##
        );
    }

    #[test]
    fn html_outline() {
        assert_eq!(
            outline_text(LanguageId::Html, HTML_SAMPLE),
            r##"Element html
  Element head
  Element body.b
    Element header#top
      Element nav
        Element ul
    Element main
      Element section.hero
        Element div#app
      Element article
        Element form#f
          Element fieldset
        Element table
          Element thead
          Element tbody
    Element footer
    Element div
"##
        );
    }

    #[test]
    fn markdown_outline() {
        assert_eq!(
            outline_text(LanguageId::Markdown, MARKDOWN_SAMPLE),
            r##"Heading { level: 1 } # Title
  Heading { level: 2 } ## A `code` *em* [link](x)
Heading { level: 1 } Setext
  Heading { level: 2 } Sub
    Heading { level: 4 } #### Deep ####
  Heading { level: 2 } ## B
"##
        );
    }

    #[test]
    fn apple_script_outline() {
        assert_eq!(
            outline_text(LanguageId::AppleScript, APPLE_SCRIPT_SAMPLE),
            r##"Property property greeting
Property property n
Function on greet
Function on run
Function to doThing
Function on open
Function on labeled
Class script Helper
  Property property hp
  Function on helperFn
"##
        );
    }

    #[test]
    fn blade_outline() {
        assert_eq!(
            outline_text(LanguageId::Blade, BLADE_SAMPLE),
            r##"Directive @extends('layouts.app')
Section @section('title')
Section @section('content')
  Element div#app
    Directive @include('partials.nav')
    Element section.hero
      Directive @yield('inner')
    Element <x-card>
      Element <x-slot:title>
    Element <livewire:counter>
    Directive @livewire('thing')
    Section @push('scripts')
    Directive @once
    Directive @verbatim
Directive @stack('scripts')
"##
        );
    }

    #[test]
    fn broken_code_never_panics() {
        let samples = [
            (LanguageId::Rust, RUST_SAMPLE),
            (LanguageId::TypeScript, TYPE_SCRIPT_SAMPLE),
            (LanguageId::JavaScript, JAVA_SCRIPT_SAMPLE),
            (LanguageId::Python, PYTHON_SAMPLE),
            (LanguageId::Go, GO_SAMPLE),
            (LanguageId::Java, JAVA_SAMPLE),
            (LanguageId::Php, PHP_SAMPLE),
            (LanguageId::C, C_SAMPLE),
            (LanguageId::Cpp, CPP_SAMPLE),
            (LanguageId::CSharp, C_SHARP_SAMPLE),
            (LanguageId::Swift, SWIFT_SAMPLE),
            (LanguageId::Ruby, RUBY_SAMPLE),
            (LanguageId::Lua, LUA_SAMPLE),
            (LanguageId::Gleam, GLEAM_SAMPLE),
            (LanguageId::Solidity, SOLIDITY_SAMPLE),
            (LanguageId::Elixir, ELIXIR_SAMPLE),
            (LanguageId::R, R_SAMPLE),
            (LanguageId::Yaml, YAML_SAMPLE),
            (LanguageId::Html, HTML_SAMPLE),
            (LanguageId::Markdown, MARKDOWN_SAMPLE),
            (LanguageId::AppleScript, APPLE_SCRIPT_SAMPLE),
            (LanguageId::Blade, BLADE_SAMPLE),
        ];
        for (language, source) in samples {
            for (cut, _) in source.char_indices().step_by(13) {
                outline_text(language, &source[..cut]);
                outline_text(language, &source[cut..]);
            }
        }
    }
}
