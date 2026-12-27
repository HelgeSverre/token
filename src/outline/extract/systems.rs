//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.
//!
//! Most languages here need to know where a node sits (a `const` at
//! container level is a symbol, the same node inside a function body is a
//! local), so they share [`walk`], which hands every classifier the node's
//! parent and a [`Scope`].

use super::*;

// =============================================================================
// Scoped walker
// =============================================================================

/// Where a node sits relative to the nearest enclosing declaration.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// File, module or package level.
    Top,
    /// Directly inside a type-like body (struct, class, enum, interface).
    Type,
    /// Inside a function or statement body: variables here are locals.
    Local,
}

#[derive(Clone, Copy)]
struct Cx<'tree> {
    parent: Option<Node<'tree>>,
    scope: Scope,
}

impl Cx<'_> {
    fn parent_kind(&self) -> &'static str {
        self.parent.map_or("", |parent| parent.kind())
    }

    fn local(&self) -> bool {
        self.scope == Scope::Local
    }

    /// `in_type` for symbols inside a type body, `otherwise` elsewhere.
    fn pick(&self, in_type: OutlineKind, otherwise: OutlineKind) -> OutlineKind {
        if self.scope == Scope::Type {
            in_type
        } else {
            otherwise
        }
    }
}

/// Pushes the symbols for `node` and returns the scope its children are
/// walked in, or `None` to skip them.
type Classify = for<'tree> fn(Node<'tree>, Cx<'tree>, &str, &mut Vec<FlatSymbol>) -> Option<Scope>;

/// Declarations never nest this deep; expression chains can, and hold no
/// symbols worth a stack overflow.
const MAX_DEPTH: usize = 400;

fn collect(root: Node<'_>, source: &str, classify: Classify) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    let cx = Cx {
        parent: None,
        scope: Scope::Top,
    };
    walk(root, cx, 0, source, &mut symbols, classify);
    symbols
}

fn walk<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    depth: usize,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
    classify: Classify,
) {
    let Some(scope) = classify(node, cx, source, symbols) else {
        return;
    };
    if depth >= MAX_DEPTH {
        return;
    }
    let cx = Cx {
        parent: Some(node),
        scope,
    };
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk(child, cx, depth + 1, source, symbols, classify);
    }
}

macro_rules! scoped_outline {
    ($static_name:ident, $impl_name:ident, $extract:ident, $classify:path) => {
        fn $extract(root: Node<'_>, source: &str) -> Vec<FlatSymbol> {
            collect(root, source, $classify)
        }
        flat_outline!($static_name, $impl_name, $extract);
    };
}

// =============================================================================
// Shared helpers
// =============================================================================

/// The node's trimmed source text, when it has any.
fn text<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let text = node.utf8_text(source.as_bytes()).ok()?.trim();
    (!text.is_empty()).then_some(text)
}

/// First direct child (anonymous tokens included) of this kind.
fn child<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let found = node
        .children(&mut cursor)
        .find(|child| child.kind() == kind);
    found
}

fn children_of_kind<'tree>(node: Node<'tree>, kind: &str) -> Vec<Node<'tree>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|child| child.kind() == kind)
        .collect()
}

fn children_in_field<'tree>(node: Node<'tree>, field: &str) -> Vec<Node<'tree>> {
    let mut cursor = node.walk();
    // Separators between repeated fields carry the field name too.
    node.children_by_field_name(field, &mut cursor)
        .filter(|child| child.is_named())
        .collect()
}

/// One symbol for `node`, named by `name`'s text.
fn emit(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    node: Node<'_>,
    name: Option<Node<'_>>,
    source: &str,
) {
    if let Some(name) = name.and_then(|name| text(name, source)) {
        symbols.push(flat_sym(kind, name, &node));
    }
}

fn emit_field(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    node: Node<'_>,
    field: &str,
    source: &str,
) {
    emit(symbols, kind, node, node.child_by_field_name(field), source);
}

fn emit_child(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    node: Node<'_>,
    child_kind: &str,
    source: &str,
) {
    emit(symbols, kind, node, child(node, child_kind), source);
}

/// Symbols for a declaration that may introduce several names
/// (`int a, b;`). A single name owns the whole declaration; with several,
/// the first is labelled from the declaration start (`int a`) and the rest
/// stand alone (`b`), so none of them contains another.
fn emit_names(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    decl: Node<'_>,
    names: &[Node<'_>],
    source: &str,
) {
    match names {
        [] => {}
        [only] => emit(symbols, kind, decl, Some(*only), source),
        [first, rest @ ..] => {
            if let Some(name) = text(*first, source) {
                symbols.push(sym_span(kind, name, &decl, first));
            }
            for name in rest {
                emit(symbols, kind, *name, Some(*name), source);
            }
        }
    }
}

/// Names that each stand alone, for unpacking forms (`val (a, b) = …`) whose
/// declaration start would make a poor label.
fn emit_each(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, names: &[Node<'_>], source: &str) {
    for name in names {
        emit(symbols, kind, *name, Some(*name), source);
    }
}

/// A symbol that starts where `from` starts and ends where `to` ends.
fn sym_span(kind: OutlineKind, name: &str, from: &Node, to: &Node) -> FlatSymbol {
    let mut symbol = flat_sym(kind, name, from);
    let end = to.end_position();
    symbol.end_byte = to.end_byte();
    symbol.range.end_line = end.row;
    symbol.range.end_col = end.column;
    symbol
}

/// A symbol whose label runs past the name, through `label_end`, for
/// syntaxes that put the keyword after the name (`main :: proc`,
/// `greet: func`, `architecture rtl of e`).
///
/// The engine ends a label where the name ends, and locates the name by the
/// address it was sliced from. Reporting an address `name.len()` bytes
/// before `label_end` therefore ends the label there while the symbol keeps
/// its real name. Falls back to the plain symbol when that span would leave
/// the declaration or its line.
fn sym_through(
    kind: OutlineKind,
    name: &str,
    node: &Node,
    label_end: usize,
    source: &str,
) -> FlatSymbol {
    let mut symbol = flat_sym(kind, name, node);
    let start = label_end
        .checked_sub(name.len())
        .filter(|start| *start >= node.start_byte());
    if let Some(start) = start {
        if source
            .get(start..label_end)
            .is_some_and(|label| !label.contains('\n'))
        {
            symbol.name_addr = source.as_ptr() as usize + start;
        }
    }
    symbol
}

/// End of the word that follows `from` on the same line.
fn word_end(source: &str, from: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut at = from;
    while bytes.get(at).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        at += 1;
    }
    let start = at;
    while bytes
        .get(at)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        at += 1;
    }
    (at > start).then_some(at)
}

fn starts_with_ignore_case(node: Node<'_>, source: &str, prefix: &str) -> bool {
    source
        .get(node.start_byte()..node.start_byte() + prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

// =============================================================================
// Zig
// =============================================================================

scoped_outline!(ZIG_OUTLINE, ZIG_OUTLINE_IMPL, extract_zig, zig);

fn zig<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "variable_declaration" => {
            let container = zig_container_kind(node);
            let import = child(node, "builtin_function")
                .and_then(|call| text(call, source))
                .is_some_and(|call| call.starts_with("@import") || call.starts_with("@cImport"));
            // Locals only count when they name a type (`const S = struct {…}`).
            if !import && (container.is_some() || !cx.local()) {
                let kind = container.unwrap_or(OutlineKind::Constant);
                emit_child(symbols, kind, node, "identifier", source);
            }
            Some(cx.scope)
        }
        "struct_declaration" | "union_declaration" | "enum_declaration" | "opaque_declaration" => {
            Some(Scope::Type)
        }
        "error_set_declaration" => {
            for name in children_of_kind(node, "identifier") {
                emit(symbols, OutlineKind::EnumVariant, name, Some(name), source);
            }
            None
        }
        "container_field" => {
            let kind = if cx.parent_kind() == "enum_declaration" {
                OutlineKind::EnumVariant
            } else {
                OutlineKind::Field
            };
            emit_field(symbols, kind, node, "name", source);
            Some(cx.scope)
        }
        "function_declaration" => {
            let kind = cx.pick(OutlineKind::Method, OutlineKind::Function);
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Local)
        }
        "test_declaration" => {
            let name = child(node, "string")
                .or_else(|| child(node, "identifier"))
                .and_then(|name| text(name, source))
                .or_else(|| {
                    source
                        .get(node.start_byte()..node.start_byte() + 4)
                        .filter(|keyword| *keyword == "test")
                });
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
            Some(Scope::Local)
        }
        "comptime_declaration" => Some(Scope::Local),
        _ => Some(cx.scope),
    }
}

fn zig_container_kind(declaration: Node<'_>) -> Option<OutlineKind> {
    let mut cursor = declaration.walk();
    let kind = declaration
        .named_children(&mut cursor)
        .find_map(|child| match child.kind() {
            "struct_declaration" | "union_declaration" | "opaque_declaration" => {
                Some(OutlineKind::Struct)
            }
            "enum_declaration" | "error_set_declaration" => Some(OutlineKind::Enum),
            _ => None,
        });
    kind
}

// =============================================================================
// Odin
// =============================================================================

scoped_outline!(ODIN_OUTLINE, ODIN_OUTLINE_IMPL, extract_odin, odin);

fn odin<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "package_declaration" => {
            emit_child(symbols, OutlineKind::Module, node, "identifier", source);
            None
        }
        "struct_declaration" | "union_declaration" => {
            odin_named(symbols, OutlineKind::Struct, node, source);
            Some(Scope::Type)
        }
        "enum_declaration" => {
            odin_named(symbols, OutlineKind::Enum, node, source);
            odin_members(symbols, OutlineKind::EnumVariant, node, source);
            Some(Scope::Type)
        }
        "bit_field_declaration" => {
            odin_named(symbols, OutlineKind::Struct, node, source);
            odin_members(symbols, OutlineKind::Field, node, source);
            Some(Scope::Type)
        }
        "field" if cx.parent_kind() == "struct_declaration" => {
            for name in odin_leading_identifiers(node) {
                emit(symbols, OutlineKind::Field, name, Some(name), source);
            }
            Some(cx.scope)
        }
        "procedure_declaration" | "overloaded_procedure_declaration" => {
            odin_named(symbols, OutlineKind::Function, node, source);
            Some(Scope::Local)
        }
        "const_declaration"
        | "const_type_declaration"
        | "var_declaration"
        | "variable_declaration" => {
            if !cx.local() {
                let mut cursor = node.walk();
                let is_type = node.kind() == "const_declaration"
                    && node
                        .named_children(&mut cursor)
                        .any(|child| child.kind() == "type" || child.kind().ends_with("_type"));
                let kind = if is_type {
                    OutlineKind::Interface
                } else {
                    OutlineKind::Constant
                };
                emit_names(symbols, kind, node, &odin_leading_identifiers(node), source);
            }
            Some(Scope::Local)
        }
        _ => Some(cx.scope),
    }
}

/// `Name :: struct`, labelled through the keyword after the `::`.
fn odin_named(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, node: Node<'_>, source: &str) {
    let Some(name_node) = child(node, "identifier") else {
        return;
    };
    let Some(name) = text(name_node, source) else {
        return;
    };
    let rest = source.get(name_node.end_byte()..).unwrap_or("");
    let after_name = rest.trim_start_matches([' ', '\t']);
    let label_end = after_name
        .starts_with("::")
        .then(|| name_node.end_byte() + (rest.len() - after_name.len()) + 2)
        .and_then(|after_colons| word_end(source, after_colons));
    symbols.push(match label_end {
        Some(label_end) => sym_through(kind, name, &node, label_end, source),
        None => flat_sym(kind, name, &node),
    });
}

/// The names a declaration starts with: `a, b` in `a, b: int`.
fn odin_leading_identifiers(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .skip_while(|child| child.kind() == "attributes" || child.kind() == "using")
        .take_while(|child| child.kind() == "identifier" || child.kind() == ",")
        .filter(|child| child.kind() == "identifier")
        .collect()
}

/// Enum variants and bit-field members: the identifiers that open an entry
/// of the braced list.
fn odin_members(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, node: Node<'_>, source: &str) {
    let mut cursor = node.walk();
    let mut opens_entry = false;
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" && opens_entry {
            emit(symbols, kind, child, Some(child), source);
        }
        opens_entry = matches!(child.kind(), "{" | ",");
    }
}

// =============================================================================
// C-like declarations shared by GLSL and Objective-C
// =============================================================================

scoped_outline!(GLSL_OUTLINE, GLSL_OUTLINE_IMPL, extract_glsl, c_family);

fn c_family<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "function_definition" => {
            let name = node
                .child_by_field_name("declarator")
                .and_then(c_declarator_name);
            emit(symbols, OutlineKind::Function, node, name, source);
            Some(Scope::Local)
        }
        "declaration" => {
            if cx.local() {
                return None;
            }
            // GLSL interface block: `uniform Block { … } instance;`
            if child(node, "field_declaration_list").is_some() {
                emit_child(symbols, OutlineKind::Struct, node, "identifier", source);
                return Some(Scope::Type);
            }
            let declarators = children_in_field(node, "declarator");
            let prototype = declarators.len() == 1 && c_is_prototype(declarators[0]);
            let kind = if prototype {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            };
            let names: Vec<_> = declarators
                .into_iter()
                .filter_map(c_declarator_name)
                .collect();
            emit_names(symbols, kind, node, &names, source);
            None
        }
        "struct_specifier" | "union_specifier" | "enum_specifier" => {
            node.child_by_field_name("body")?;
            // A typedef'd specifier is listed under the typedef's name.
            if cx.parent_kind() != "type_definition" {
                let kind = if node.kind() == "enum_specifier" {
                    OutlineKind::Enum
                } else {
                    OutlineKind::Struct
                };
                emit_field(symbols, kind, node, "name", source);
            }
            Some(Scope::Type)
        }
        "enumerator" => {
            emit_field(symbols, OutlineKind::EnumVariant, node, "name", source);
            None
        }
        "field_declaration" => {
            let names: Vec<_> = children_in_field(node, "declarator")
                .into_iter()
                .filter_map(c_declarator_name)
                .collect();
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            Some(Scope::Type)
        }
        "type_definition" => {
            c_typedef(symbols, node, source);
            Some(Scope::Type)
        }
        "preproc_def" => {
            emit_field(symbols, OutlineKind::Constant, node, "name", source);
            None
        }
        "preproc_function_def" => {
            emit_field(symbols, OutlineKind::Function, node, "name", source);
            None
        }
        _ => Some(cx.scope),
    }
}

/// The identifier a declarator declares, through any pointer, array,
/// function or initialiser wrappers.
fn c_declarator_name(mut node: Node<'_>) -> Option<Node<'_>> {
    for _ in 0..16 {
        if matches!(
            node.kind(),
            "identifier" | "field_identifier" | "type_identifier"
        ) {
            return Some(node);
        }
        node = node.child_by_field_name("declarator").or_else(|| {
            let mut cursor = node.walk();
            let inner = node
                .named_children(&mut cursor)
                .find(|child| child.kind().ends_with("declarator"));
            inner
        })?;
    }
    None
}

/// `int f(void);` and `int *f(void);`, but not a function pointer variable.
fn c_is_prototype(mut declarator: Node<'_>) -> bool {
    while declarator.kind() == "pointer_declarator" {
        match declarator.child_by_field_name("declarator") {
            Some(inner) => declarator = inner,
            None => return false,
        }
    }
    declarator.kind() == "function_declarator"
        && declarator
            .child_by_field_name("declarator")
            .is_some_and(|name| name.kind() == "identifier")
}

fn c_typedef(symbols: &mut Vec<FlatSymbol>, node: Node<'_>, source: &str) {
    let aliased = node.child_by_field_name("type");
    let kind = match aliased.map_or("", |aliased| aliased.kind()) {
        "struct_specifier" | "union_specifier" => OutlineKind::Struct,
        "enum_specifier" => OutlineKind::Enum,
        // `typedef NS_ENUM(NSInteger, Kind) { … }`: the grammar reads the
        // cases as declarators; the type's name is the macro's last argument.
        "macro_type_specifier" => {
            let name = aliased.and_then(last_identifier);
            emit(symbols, OutlineKind::Enum, node, name, source);
            return;
        }
        _ => OutlineKind::Interface,
    };
    let names: Vec<_> = children_in_field(node, "declarator")
        .into_iter()
        .filter_map(c_declarator_name)
        .collect();
    match names.as_slice() {
        // `typedef struct {` … `} Name;` would be labelled `} Name`; an owned
        // name has no source position, which leaves the row showing `Name`.
        [only] if only.start_position().row != node.start_position().row => {
            if let Some(name) = text(*only, source) {
                symbols.push(flat_sym_unlabelled(kind, name, &node));
            }
        }
        names => emit_names(symbols, kind, node, names, source),
    }
}

fn last_identifier(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let mut last = None;
    for child in node.named_children(&mut cursor) {
        if child.kind() == "identifier" {
            last = Some(child);
        } else if child.is_error() {
            last = last_identifier(child).or(last);
        }
    }
    last
}

// =============================================================================
// Objective-C
// =============================================================================

scoped_outline!(
    OBJECTIVE_C_OUTLINE,
    OBJECTIVE_C_OUTLINE_IMPL,
    extract_objc,
    objc
);

fn objc<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "class_interface" | "class_implementation" | "protocol_declaration" => {
            let kind = match node.kind() {
                "class_interface" => OutlineKind::Class,
                "class_implementation" => OutlineKind::Impl,
                _ => OutlineKind::Interface,
            };
            if let Some(name) = objc_type_name(node, source) {
                symbols.push(flat_sym(kind, name, &node));
            }
            Some(Scope::Type)
        }
        "method_declaration" | "method_definition" => {
            objc_method(symbols, node, source);
            Some(Scope::Local)
        }
        "property_declaration" => {
            let name = child(node, "struct_declaration")
                .and_then(|declaration| child(declaration, "struct_declarator"))
                .and_then(|declarator| descendant_of_kind(declarator, "identifier"));
            emit(symbols, OutlineKind::Property, node, name, source);
            None
        }
        "instance_variable" => {
            let names: Vec<_> = child(node, "struct_declaration")
                .map(|declaration| children_of_kind(declaration, "struct_declarator"))
                .unwrap_or_default()
                .into_iter()
                .filter_map(|declarator| descendant_of_kind(declarator, "identifier"))
                .collect();
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            None
        }
        _ => c_family(node, cx, source, symbols),
    }
}

/// `Foo`, or `Foo (Category)` for a category.
fn objc_type_name<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let name = child(node, "identifier")?;
    let Some(category) = node.child_by_field_name("category") else {
        return text(name, source);
    };
    let mut end = category.end_byte();
    if source.as_bytes().get(end) == Some(&b')') {
        end += 1;
    }
    source
        .get(name.start_byte()..end)
        .filter(|name| !name.contains('\n'))
        .or_else(|| text(name, source))
}

/// A method is named by its selector (`bar:with:`) and labelled with the
/// signature as written (`- (void)bar:(int)a with:(int)b`).
fn objc_method(symbols: &mut Vec<FlatSymbol>, node: Node<'_>, source: &str) {
    let row = node.start_position().row;
    let mut selector = String::new();
    let mut keywords = 0;
    let mut first_keyword = None;
    let mut takes_arguments = false;
    let mut label_end = None;
    let mut cursor = node.walk();
    for part in node.named_children(&mut cursor) {
        match part.kind() {
            "identifier" => {
                let Some(keyword) = text(part, source) else {
                    continue;
                };
                if keywords > 0 {
                    selector.push(':');
                }
                selector.push_str(keyword);
                keywords += 1;
                first_keyword.get_or_insert(keyword);
            }
            "method_parameter" => takes_arguments = true,
            "compound_statement" => break,
            _ => continue,
        }
        if part.end_position().row == row {
            label_end = Some(part.end_byte());
        }
    }
    let Some(first_keyword) = first_keyword else {
        return;
    };
    if !takes_arguments {
        symbols.push(flat_sym(OutlineKind::Method, first_keyword, &node));
        return;
    }
    selector.push(':');
    symbols.push(match label_end {
        Some(label_end) => sym_through(OutlineKind::Method, &selector, &node, label_end, source),
        None => flat_sym(OutlineKind::Method, &selector, &node),
    });
}

// =============================================================================
// D
// =============================================================================

scoped_outline!(D_OUTLINE, D_OUTLINE_IMPL, extract_d, d);

fn d<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "module_declaration" => {
            emit_child(symbols, OutlineKind::Module, node, "module_fqn", source);
            None
        }
        "struct_declaration"
        | "union_declaration"
        | "class_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "template_declaration" => {
            let kind = match node.kind() {
                "struct_declaration" | "union_declaration" => OutlineKind::Struct,
                "interface_declaration" => OutlineKind::Interface,
                "enum_declaration" => OutlineKind::Enum,
                _ => OutlineKind::Class,
            };
            emit_child(symbols, kind, node, "identifier", source);
            Some(Scope::Type)
        }
        "anonymous_enum_declaration" => Some(Scope::Type),
        "enum_member" => {
            emit_child(
                symbols,
                OutlineKind::EnumVariant,
                node,
                "identifier",
                source,
            );
            None
        }
        "function_declaration" => {
            let kind = cx.pick(OutlineKind::Method, OutlineKind::Function);
            emit_child(symbols, kind, node, "identifier", source);
            Some(Scope::Local)
        }
        // `this`, `~this`, `static this`, `shared static ~this`.
        "constructor" | "destructor" => {
            let name = child(node, "this")
                .and_then(|this| source.get(node.start_byte()..this.end_byte()))
                .filter(|name| !name.contains('\n'));
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Method, name, &node));
            }
            Some(Scope::Local)
        }
        "unittest_declaration" => {
            emit_child(symbols, OutlineKind::Function, node, "unittest", source);
            Some(Scope::Local)
        }
        "variable_declaration" | "auto_declaration" | "manifest_constant" | "alias_declaration" => {
            if !cx.local() {
                let (kind, names) = d_declared_names(node, cx);
                emit_names(symbols, kind, node, &names, source);
            }
            None
        }
        "invariant_declaration" => None,
        _ => Some(cx.scope),
    }
}

fn d_declared_names<'tree>(node: Node<'tree>, cx: Cx<'tree>) -> (OutlineKind, Vec<Node<'tree>>) {
    let variable = cx.pick(OutlineKind::Field, OutlineKind::Constant);
    let inner = |wrapper: &str| -> Vec<Node<'tree>> {
        children_of_kind(node, wrapper)
            .into_iter()
            .filter_map(|declarator| child(declarator, "identifier"))
            .collect()
    };
    match node.kind() {
        "variable_declaration" => (variable, inner("declarator")),
        "auto_declaration" => (variable, children_in_field(node, "variable")),
        "manifest_constant" => (OutlineKind::Constant, inner("manifest_declarator")),
        _ => {
            // `alias A = int;` and the older `alias int A;`.
            let mut names = inner("alias_initializer");
            if names.is_empty() {
                names = children_of_kind(node, "identifier");
            }
            (OutlineKind::Interface, names)
        }
    }
}

// =============================================================================
// Ada
// =============================================================================

scoped_outline!(ADA_OUTLINE, ADA_OUTLINE_IMPL, extract_ada, ada);

fn ada<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "package_declaration" | "package_body" | "package_renaming_declaration" => {
            emit_field(symbols, OutlineKind::Module, node, "name", source);
            Some(Scope::Top)
        }
        "generic_instantiation" => {
            let kind = if starts_with_ignore_case(node, source, "package") {
                OutlineKind::Module
            } else {
                OutlineKind::Function
            };
            emit_field(symbols, kind, node, "name", source);
            None
        }
        // The specification carries the name; the symbol extends over the
        // declaration or body that wraps it so nested units stay inside.
        "procedure_specification" | "function_specification" => {
            let parent = cx.parent_kind();
            if parent.starts_with("formal_") {
                return None;
            }
            let wrapper = cx.parent.filter(|_| {
                matches!(
                    parent,
                    "subprogram_declaration"
                        | "subprogram_body"
                        | "subprogram_body_stub"
                        | "subprogram_renaming_declaration"
                        | "null_procedure_declaration"
                        | "abstract_subprogram_declaration"
                        | "expression_function_declaration"
                        | "generic_subprogram_declaration"
                )
            });
            if let Some(name) = node
                .child_by_field_name("name")
                .and_then(|name| text(name, source))
            {
                let end = wrapper.unwrap_or(node);
                symbols.push(sym_span(OutlineKind::Function, name, &node, &end));
            }
            None
        }
        "subprogram_body" | "block_statement" => Some(Scope::Local),
        "task_body" => {
            emit_child(symbols, OutlineKind::Class, node, "identifier", source);
            Some(Scope::Local)
        }
        "entry_body" => {
            emit_child(symbols, OutlineKind::Method, node, "identifier", source);
            Some(Scope::Local)
        }
        "entry_declaration" => {
            emit_field(symbols, OutlineKind::Method, node, "entry_name", source);
            None
        }
        "full_type_declaration" => {
            let kind = if child(node, "enumeration_type_definition").is_some() {
                OutlineKind::Enum
            } else if child(node, "record_type_definition").is_some() {
                OutlineKind::Struct
            } else {
                OutlineKind::Interface
            };
            // Task and protected types are wrapped here and name themselves.
            emit_child(symbols, kind, node, "identifier", source);
            Some(Scope::Type)
        }
        "enumeration_type_definition" => {
            for name in children_of_kind(node, "identifier") {
                emit(symbols, OutlineKind::EnumVariant, name, Some(name), source);
            }
            None
        }
        "task_type_declaration"
        | "protected_type_declaration"
        | "single_task_declaration"
        | "single_protected_declaration"
        | "protected_body" => {
            emit_child(symbols, OutlineKind::Class, node, "identifier", source);
            Some(Scope::Type)
        }
        "subtype_declaration"
        | "private_type_declaration"
        | "private_extension_declaration"
        | "incomplete_type_declaration" => {
            emit_child(symbols, OutlineKind::Interface, node, "identifier", source);
            None
        }
        "component_declaration" => {
            let names = children_of_kind(node, "identifier");
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            None
        }
        "object_declaration" => {
            let names = children_in_field(node, "name");
            if names.is_empty() {
                // Wraps a single task or protected object.
                return Some(cx.scope);
            }
            if !cx.local() {
                emit_names(symbols, OutlineKind::Constant, node, &names, source);
            }
            None
        }
        "number_declaration" | "exception_declaration" => {
            if !cx.local() {
                let names = children_of_kind(node, "identifier");
                emit_names(symbols, OutlineKind::Constant, node, &names, source);
            }
            None
        }
        "generic_formal_part" => None,
        _ => Some(cx.scope),
    }
}

// =============================================================================
// VHDL
// =============================================================================

scoped_outline!(VHDL_OUTLINE, VHDL_OUTLINE_IMPL, extract_vhdl, vhdl);

fn vhdl<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        // Ports and generics are listed for entities only.
        "entity_declaration" => {
            emit_field(symbols, OutlineKind::Module, node, "entity", source);
            Some(Scope::Type)
        }
        "architecture_definition" => {
            let name = node
                .child_by_field_name("architecture")
                .and_then(|name| text(name, source));
            if let Some(name) = name {
                // `architecture rtl of e`
                symbols.push(match node.child_by_field_name("entity") {
                    Some(entity) => {
                        sym_through(OutlineKind::Module, name, &node, entity.end_byte(), source)
                    }
                    None => flat_sym(OutlineKind::Module, name, &node),
                });
            }
            Some(Scope::Top)
        }
        "package_declaration" | "package_definition" => {
            emit_field(symbols, OutlineKind::Module, node, "package", source);
            Some(Scope::Top)
        }
        "configuration_declaration" => {
            emit_field(symbols, OutlineKind::Module, node, "configuration", source);
            None
        }
        "component_declaration" => {
            emit_field(symbols, OutlineKind::Interface, node, "component", source);
            None
        }
        "signal_declaration"
        | "constant_declaration"
        | "variable_declaration"
        | "file_declaration" => {
            if !cx.local() {
                let kind = if node.kind() == "constant_declaration" {
                    OutlineKind::Constant
                } else {
                    OutlineKind::Field
                };
                emit_names(symbols, kind, node, &vhdl_identifiers(node), source);
            }
            None
        }
        "element_declaration" => {
            let names = vhdl_identifiers(node);
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            None
        }
        "type_declaration" | "subtype_declaration" => {
            let kind = if child(node, "enumeration_type_definition").is_some() {
                OutlineKind::Enum
            } else if child(node, "record_type_definition").is_some() {
                OutlineKind::Struct
            } else {
                OutlineKind::Interface
            };
            emit_field(symbols, kind, node, "type", source);
            Some(cx.scope)
        }
        "enumeration_literal" => {
            emit(
                symbols,
                OutlineKind::EnumVariant,
                node,
                node.named_child(0),
                source,
            );
            None
        }
        "subprogram_declaration" | "subprogram_definition" => {
            let name = child(node, "function_specification")
                .and_then(|spec| spec.child_by_field_name("function"))
                .or_else(|| {
                    child(node, "procedure_specification")
                        .and_then(|spec| spec.child_by_field_name("procedure"))
                });
            emit(symbols, OutlineKind::Function, node, name, source);
            Some(Scope::Local)
        }
        "process_statement" => {
            if !vhdl_labelled(symbols, OutlineKind::Function, node, source) {
                let keyword = source
                    .get(node.start_byte()..node.start_byte() + "process".len())
                    .filter(|keyword| keyword.eq_ignore_ascii_case("process"));
                if let Some(keyword) = keyword {
                    symbols.push(flat_sym(OutlineKind::Function, keyword, &node));
                }
            }
            Some(Scope::Local)
        }
        "component_instantiation_statement" => {
            vhdl_labelled(symbols, OutlineKind::Property, node, source);
            None
        }
        "for_generate_statement"
        | "if_generate_statement"
        | "case_generate_statement"
        | "block_statement" => {
            vhdl_labelled(symbols, OutlineKind::Namespace, node, source);
            Some(cx.scope)
        }
        kind if cx.scope == Scope::Type
            && kind.starts_with("interface_")
            && kind.ends_with("declaration") =>
        {
            let names = vhdl_identifiers(node);
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            None
        }
        _ => Some(cx.scope),
    }
}

fn vhdl_identifiers(declaration: Node<'_>) -> Vec<Node<'_>> {
    child(declaration, "identifier_list")
        .map(|list| children_of_kind(list, "identifier"))
        .unwrap_or_default()
}

/// A labelled concurrent statement, shown through the word after its label
/// (`p : process`, `u1 : comp`, `g : for`). False when it has no label.
fn vhdl_labelled(
    symbols: &mut Vec<FlatSymbol>,
    kind: OutlineKind,
    node: Node<'_>,
    source: &str,
) -> bool {
    let Some(declaration) = child(node, "label_declaration") else {
        return false;
    };
    let Some(name) = child(declaration, "label").and_then(|label| text(label, source)) else {
        return false;
    };
    let label_end = node
        .child_by_field_name("component")
        .map(|component| component.end_byte())
        .or_else(|| word_end(source, declaration.end_byte()));
    symbols.push(match label_end {
        Some(label_end) => sym_through(kind, name, &node, label_end, source),
        None => flat_sym(kind, name, &node),
    });
    true
}

// =============================================================================
// Kotlin
// =============================================================================

scoped_outline!(KOTLIN_OUTLINE, KOTLIN_OUTLINE_IMPL, extract_kotlin, kotlin);

fn kotlin<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "class_declaration" => {
            let is_enum = child(node, "modifiers").is_some_and(|modifiers| {
                children_of_kind(modifiers, "class_modifier")
                    .into_iter()
                    .any(|modifier| text(modifier, source) == Some("enum"))
            });
            let kind = if child(node, "interface").is_some() {
                OutlineKind::Interface
            } else if is_enum {
                OutlineKind::Enum
            } else {
                OutlineKind::Class
            };
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Type)
        }
        "object_declaration" => {
            emit_field(symbols, OutlineKind::Class, node, "name", source);
            Some(Scope::Type)
        }
        "companion_object" => {
            // An unnamed companion is called `companion object`.
            let name = match node.child_by_field_name("name") {
                Some(name) => text(name, source),
                None => child(node, "object")
                    .and_then(|object| source.get(node.start_byte()..object.end_byte()))
                    .filter(|name| !name.contains('\n')),
            };
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Class, name, &node));
            }
            Some(Scope::Type)
        }
        "enum_entry" => {
            emit_child(
                symbols,
                OutlineKind::EnumVariant,
                node,
                "identifier",
                source,
            );
            Some(Scope::Type)
        }
        "function_declaration" => {
            let kind = cx.pick(OutlineKind::Method, OutlineKind::Function);
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Local)
        }
        "secondary_constructor" => {
            emit_child(symbols, OutlineKind::Method, node, "constructor", source);
            Some(Scope::Local)
        }
        "property_declaration" => {
            if !cx.local() {
                let kind = cx.pick(OutlineKind::Property, OutlineKind::Constant);
                let destructured = child(node, "multi_variable_declaration");
                let names: Vec<_> =
                    children_of_kind(destructured.unwrap_or(node), "variable_declaration")
                        .into_iter()
                        .filter_map(|declaration| child(declaration, "identifier"))
                        .collect();
                if destructured.is_some() {
                    emit_each(symbols, kind, &names, source);
                } else {
                    emit_names(symbols, kind, node, &names, source);
                }
            }
            Some(Scope::Local)
        }
        // `class C(val x: Int)` declares a property; a bare parameter does not.
        "class_parameter" => {
            if child(node, "val").or_else(|| child(node, "var")).is_some() {
                emit_child(symbols, OutlineKind::Property, node, "identifier", source);
            }
            None
        }
        "type_alias" => {
            emit_field(symbols, OutlineKind::Interface, node, "type", source);
            None
        }
        "class_body" | "enum_class_body" => Some(Scope::Type),
        "anonymous_initializer" | "function_body" | "lambda_literal" | "anonymous_function" => {
            Some(Scope::Local)
        }
        _ => Some(cx.scope),
    }
}

// =============================================================================
// Dart
// =============================================================================

scoped_outline!(DART_OUTLINE, DART_OUTLINE_IMPL, extract_dart, dart);

fn dart<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "class_declaration"
        | "mixin_declaration"
        | "enum_declaration"
        | "extension_declaration"
        | "extension_type_declaration" => {
            let kind = match node.kind() {
                "enum_declaration" => OutlineKind::Enum,
                "extension_declaration" => OutlineKind::Impl,
                _ => OutlineKind::Class,
            };
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Type)
        }
        "enum_constant" => {
            emit_field(symbols, OutlineKind::EnumVariant, node, "name", source);
            None
        }
        "type_alias" => {
            emit_child(
                symbols,
                OutlineKind::Interface,
                node,
                "type_identifier",
                source,
            );
            None
        }
        // Bodies hold only locals and closures, so they are never walked.
        "function_declaration"
        | "getter_declaration"
        | "setter_declaration"
        | "method_declaration" => {
            dart_callable(symbols, node, cx, source);
            None
        }
        "declaration" if cx.parent_kind() == "class_member" => {
            if !dart_callable(symbols, node, cx, source) {
                dart_variables(symbols, OutlineKind::Field, node, source);
            }
            None
        }
        "top_level_variable_declaration" => {
            dart_variables(symbols, OutlineKind::Constant, node, source);
            None
        }
        "function_body" => None,
        _ => Some(cx.scope),
    }
}

/// The `*_signature` node of a function, method, accessor or constructor.
fn dart_signature(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let signature = node
        .named_children(&mut cursor)
        .find(|child| child.kind().ends_with("_signature"))?;
    if signature.kind() == "method_signature" {
        return dart_signature(signature);
    }
    Some(signature)
}

fn dart_callable(symbols: &mut Vec<FlatSymbol>, node: Node<'_>, cx: Cx<'_>, source: &str) -> bool {
    let Some(signature) = dart_signature(node) else {
        return false;
    };
    let kind = match signature.kind() {
        "getter_signature" | "setter_signature" => OutlineKind::Property,
        "function_signature" => cx.pick(OutlineKind::Method, OutlineKind::Function),
        _ => OutlineKind::Method,
    };
    // Named constructors have two name parts: `C.named`.
    let names = children_in_field(signature, "name");
    let name = match (names.first(), names.last()) {
        (Some(first), Some(last)) => source
            .get(first.start_byte()..last.end_byte())
            .filter(|name| !name.contains('\n')),
        _ => signature
            .child_by_field_name("operator")
            .and_then(|operator| text(operator, source)),
    };
    if let Some(name) = name {
        symbols.push(flat_sym(kind, name, &node));
    }
    true
}

fn dart_variables(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, node: Node<'_>, source: &str) {
    let mut names = Vec::new();
    let mut cursor = node.walk();
    for list in node.named_children(&mut cursor) {
        if list.kind().ends_with("_list") {
            let mut inner = list.walk();
            names.extend(
                list.named_children(&mut inner)
                    .filter_map(|variable| variable.child_by_field_name("name")),
            );
        }
    }
    emit_names(symbols, kind, node, &names, source);
}

// =============================================================================
// Nim
// =============================================================================

scoped_outline!(NIM_OUTLINE, NIM_OUTLINE_IMPL, extract_nim, nim);

fn nim<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "type_declaration" => {
            let name = child(node, "type_symbol_declaration").map(nim_symbol_name);
            emit(symbols, nim_type_kind(node), node, name, source);
            Some(Scope::Type)
        }
        "field_declaration" => {
            let mut names = Vec::new();
            nim_symbols(node, &mut names);
            emit_names(symbols, OutlineKind::Field, node, &names, source);
            None
        }
        "enum_field_declaration" => {
            let name = child(node, "symbol_declaration").map(nim_symbol_name);
            emit(symbols, OutlineKind::EnumVariant, node, name, source);
            None
        }
        "proc_declaration"
        | "func_declaration"
        | "method_declaration"
        | "template_declaration"
        | "macro_declaration"
        | "iterator_declaration"
        | "converter_declaration" => {
            let kind = if node.kind() == "method_declaration" {
                OutlineKind::Method
            } else {
                OutlineKind::Function
            };
            let name = node.child_by_field_name("name").map(nim_bare_name);
            emit(symbols, kind, node, name, source);
            Some(Scope::Local)
        }
        "const_section" | "let_section" | "var_section" => {
            if !cx.local() {
                nim_variables(symbols, node, source);
            }
            None
        }
        _ => Some(cx.scope),
    }
}

/// `name*` is an exported symbol; the outline shows the bare name.
fn nim_bare_name(name: Node<'_>) -> Node<'_> {
    if name.kind() == "exported_symbol" {
        name.named_child(0).unwrap_or(name)
    } else {
        name
    }
}

fn nim_symbol_name(symbol: Node<'_>) -> Node<'_> {
    nim_bare_name(symbol.child_by_field_name("name").unwrap_or(symbol))
}

/// Names declared under `node`, through symbol lists and tuple unpacking.
fn nim_symbols<'tree>(node: Node<'tree>, names: &mut Vec<Node<'tree>>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "symbol_declaration" => names.push(nim_symbol_name(child)),
            "symbol_declaration_list" | "tuple_deconstruct_declaration" => {
                nim_symbols(child, names)
            }
            _ => {}
        }
    }
}

fn nim_type_kind(declaration: Node<'_>) -> OutlineKind {
    let mut cursor = declaration.walk();
    let kind = declaration
        .named_children(&mut cursor)
        .find_map(|definition| match definition.kind() {
            "object_declaration" | "tuple_type" => Some(OutlineKind::Struct),
            "enum_declaration" => Some(OutlineKind::Enum),
            "concept_declaration" => Some(OutlineKind::Trait),
            "ref_type" | "pointer_type" => {
                child(definition, "object_declaration").map(|_| OutlineKind::Struct)
            }
            _ => None,
        });
    kind.unwrap_or(OutlineKind::Interface)
}

/// `const C = 1` on one line is labelled with its keyword; entries of an
/// indented section stand alone.
fn nim_variables(symbols: &mut Vec<FlatSymbol>, section: Node<'_>, source: &str) {
    let declarations = children_of_kind(section, "variable_declaration");
    let inline = declarations.len() == 1
        && declarations[0].start_position().row == section.start_position().row;
    for declaration in declarations {
        let mut names = Vec::new();
        nim_symbols(declaration, &mut names);
        let unpacked = child(declaration, "symbol_declaration_list")
            .is_some_and(|list| child(list, "tuple_deconstruct_declaration").is_some());
        if unpacked {
            emit_each(symbols, OutlineKind::Constant, &names, source);
            continue;
        }
        let owner = if inline { section } else { declaration };
        emit_names(symbols, OutlineKind::Constant, owner, &names, source);
    }
}

// =============================================================================
// V
// =============================================================================

scoped_outline!(V_OUTLINE, V_OUTLINE_IMPL, extract_v, v);

fn v<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "module_clause" => {
            emit_child(
                symbols,
                OutlineKind::Module,
                node,
                "module_identifier",
                source,
            );
            None
        }
        "struct_declaration" | "enum_declaration" | "interface_declaration" => {
            let kind = match node.kind() {
                "struct_declaration" => OutlineKind::Struct,
                "enum_declaration" => OutlineKind::Enum,
                _ => OutlineKind::Interface,
            };
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Type)
        }
        "struct_field_declaration" => {
            emit_field(symbols, OutlineKind::Field, node, "name", source);
            None
        }
        "enum_member" => {
            emit_field(symbols, OutlineKind::EnumVariant, node, "name", source);
            None
        }
        "interface_spec" => {
            emit_field(symbols, OutlineKind::Method, node, "name", source);
            None
        }
        "function_declaration" => {
            let kind = if node.child_by_field_name("receiver").is_some() {
                OutlineKind::Method
            } else {
                OutlineKind::Function
            };
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Local)
        }
        "const_declaration" | "global_var_declaration" => {
            if !cx.local() {
                let mut cursor = node.walk();
                let names: Vec<_> = node
                    .named_children(&mut cursor)
                    .filter(|spec| matches!(spec.kind(), "const_spec" | "global_var_spec"))
                    .filter_map(|spec| spec.child_by_field_name("name"))
                    .collect();
                emit_names(symbols, OutlineKind::Constant, node, &names, source);
            }
            None
        }
        "type_declaration" => {
            emit_field(symbols, OutlineKind::Interface, node, "name", source);
            None
        }
        _ => Some(cx.scope),
    }
}

// =============================================================================
// WGSL
// =============================================================================

scoped_outline!(WGSL_OUTLINE, WGSL_OUTLINE_IMPL, extract_wgsl, wgsl);

fn wgsl<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "struct_declaration" => {
            emit_field(symbols, OutlineKind::Struct, node, "name", source);
            Some(Scope::Type)
        }
        "struct_member" | "global_variable_declaration" | "global_constant_declaration" => {
            let kind = if node.kind() == "struct_member" {
                OutlineKind::Field
            } else {
                OutlineKind::Constant
            };
            let name = descendant_of_kind(node, "variable_identifier_declaration")
                .and_then(|declaration| declaration.child_by_field_name("name"));
            emit(symbols, kind, node, name, source);
            None
        }
        "type_alias_declaration" => {
            emit_child(symbols, OutlineKind::Interface, node, "identifier", source);
            None
        }
        "function_declaration" => {
            emit_field(symbols, OutlineKind::Function, node, "name", source);
            None
        }
        // The grammar predates module-scope `const` and `alias`; both come
        // out as an error node holding the keyword and the name.
        "ERROR" if cx.parent_kind() == "source_file" => {
            let words = children_of_kind(node, "identifier");
            if let [keyword, name, ..] = words.as_slice() {
                let kind = match text(*keyword, source) {
                    Some("const" | "override") => Some(OutlineKind::Constant),
                    Some("alias") => Some(OutlineKind::Interface),
                    _ => None,
                };
                if let Some(kind) = kind {
                    emit(symbols, kind, node, Some(*name), source);
                }
            }
            Some(cx.scope)
        }
        _ => Some(cx.scope),
    }
}

// =============================================================================
// WIT
// =============================================================================

scoped_outline!(WIT_OUTLINE, WIT_OUTLINE_IMPL, extract_wit, wit);

fn wit<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "package_decl" => {
            // `package ns:name@1.0.0`
            let head = child(node, "decl_head").unwrap_or(node);
            let name = head
                .named_child(0)
                .and_then(|first| source.get(first.start_byte()..head.end_byte()))
                .map(|name| name.trim_end_matches(';').trim_end())
                .filter(|name| !name.is_empty() && !name.contains('\n'));
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::Namespace, name, &node));
            }
            None
        }
        "interface_item" | "world_item" | "record_item" | "enum_items" | "variant_items"
        | "flags_items" | "resource_item" => {
            let kind = match node.kind() {
                "interface_item" => OutlineKind::Interface,
                "world_item" => OutlineKind::Module,
                "record_item" => OutlineKind::Struct,
                "resource_item" => OutlineKind::Class,
                _ => OutlineKind::Enum,
            };
            emit_field(symbols, kind, node, "name", source);
            Some(Scope::Type)
        }
        "record_field" => {
            emit_field(symbols, OutlineKind::Field, node, "name", source);
            None
        }
        "variant_case" | "enum_case" | "flags_field" => {
            let name = node.child_by_field_name("name").unwrap_or(node);
            emit(symbols, OutlineKind::EnumVariant, node, Some(name), source);
            None
        }
        "type_item" => {
            emit_field(symbols, OutlineKind::Interface, node, "alias", source);
            None
        }
        "func_item" => {
            let kind = cx.pick(OutlineKind::Method, OutlineKind::Function);
            wit_named(symbols, kind, node, source);
            None
        }
        "resource_method" => {
            if node.child_by_field_name("name").is_some() {
                wit_named(symbols, OutlineKind::Method, node, source);
                return None;
            }
            let keyword = "constructor";
            let constructor = source
                .get(node.start_byte()..node.start_byte() + keyword.len())
                .filter(|head| *head == keyword);
            if let Some(constructor) = constructor {
                symbols.push(flat_sym(OutlineKind::Method, constructor, &node));
                return None;
            }
            // Otherwise it wraps a `func_item`.
            Some(cx.scope)
        }
        // `import log: func(…)` and `export api: interface { … }`; a bare
        // `import greeter;` is a reference, not a declaration.
        "import_item" | "export_item" => {
            let inline_interface = child(node, "extern_type")
                .is_some_and(|external| child(external, "func_type").is_none());
            let kind = if inline_interface {
                OutlineKind::Interface
            } else {
                OutlineKind::Function
            };
            wit_named(symbols, kind, node, source);
            Some(Scope::Type)
        }
        _ => Some(cx.scope),
    }
}

/// A named item, labelled through `func` when it is one (`greet: func`).
fn wit_named(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind, node: Node<'_>, source: &str) {
    let Some(name) = node
        .child_by_field_name("name")
        .and_then(|name| text(name, source))
    else {
        return;
    };
    let func = child(node, "func_type")
        .or_else(|| child(node, "extern_type").and_then(|external| child(external, "func_type")));
    let label_end = func
        .map(|func| func.start_byte() + "func".len())
        .filter(|end| {
            source
                .get(end - "func".len()..*end)
                .is_some_and(|keyword| keyword == "func")
        });
    symbols.push(match label_end {
        Some(label_end) => sym_through(kind, name, &node, label_end, source),
        None => flat_sym(kind, name, &node),
    });
}

// =============================================================================
// Pony and Protobuf: plain rules
// =============================================================================

rule_outline_behavior!(
    PONY_OUTLINE,
    PONY_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "actor_definition",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "class_definition",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "primitive_definition",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "struct_definition",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "interface_definition",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "trait_definition",
            symbol_kind: OutlineKind::Trait,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "type_alias",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "field",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "constructor",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "behavior",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "method",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("identifier")
        },
    ]
);

rule_outline_behavior!(
    PROTOBUF_OUTLINE,
    PROTOBUF_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "package",
            symbol_kind: OutlineKind::Namespace,
            name: OutlineName::Child("full_ident")
        },
        OutlineRule {
            node_kind: "message",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::Child("message_name")
        },
        OutlineRule {
            node_kind: "enum",
            symbol_kind: OutlineKind::Enum,
            name: OutlineName::Child("enum_name")
        },
        OutlineRule {
            node_kind: "enum_field",
            symbol_kind: OutlineKind::EnumVariant,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "field",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "map_field",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "oneof",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "oneof_field",
            symbol_kind: OutlineKind::Field,
            name: OutlineName::Child("identifier")
        },
        OutlineRule {
            node_kind: "extend",
            symbol_kind: OutlineKind::Impl,
            name: OutlineName::Child("full_ident")
        },
        OutlineRule {
            node_kind: "service",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Child("service_name")
        },
        OutlineRule {
            node_kind: "rpc",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Child("rpc_name")
        },
    ]
);

// =============================================================================
// Blood
// =============================================================================

scoped_outline!(BLOOD_OUTLINE, BLOOD_OUTLINE_IMPL, extract_blood, blood);

fn blood<'tree>(
    node: Node<'tree>,
    cx: Cx<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Scope> {
    match node.kind() {
        "namespace_item" => {
            if let Some(name) = blood_namespace_path(node, source) {
                symbols.push(flat_sym(OutlineKind::Namespace, name, &node));
            }
            None
        }
        "struct_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Struct, name, &node));
            }
            Some(Scope::Type)
        }
        "enum_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Enum, name, &node));
            }
            Some(Scope::Type)
        }
        "variant" if cx.scope == Scope::Type => {
            emit_field(symbols, OutlineKind::EnumVariant, node, "name", source);
            None
        }
        "field" if cx.scope == Scope::Type => {
            emit_field(symbols, OutlineKind::Field, node, "name", source);
            None
        }
        "trait_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Trait, name, &node));
            }
            Some(Scope::Type)
        }
        "impl_item" => {
            if let (Some(trait_node), Some(type_node)) = (
                node.child_by_field_name("trait"),
                node.child_by_field_name("type"),
            ) {
                let single_line = source
                    .get(trait_node.start_byte()..type_node.end_byte())
                    .map(str::trim)
                    .filter(|span| !span.is_empty() && !span.contains('\n'));
                if let Some(span) = single_line {
                    symbols.push(flat_sym(OutlineKind::Impl, span, &node));
                } else if let (Some(trait_name), Some(type_name)) =
                    (text(trait_node, source), text(type_node, source))
                {
                    let label = format!("{trait_name} for {type_name}");
                    symbols.push(flat_sym(OutlineKind::Impl, &label, &node));
                }
            }
            Some(Scope::Type)
        }
        "service_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Interface, name, &node));
            }
            Some(Scope::Type)
        }
        "layer_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Impl, name, &node));
            }
            Some(Scope::Type)
        }
        "bundle_item" | "type_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Interface, name, &node));
            }
            None
        }
        "const_item" if !cx.local() => {
            if let Some(name) = blood_field_path(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
            None
        }
        "let_member" if cx.scope == Scope::Type => {
            emit_field(symbols, OutlineKind::Field, node, "name", source);
            None
        }
        "fn_item" => {
            if let Some(name) = blood_field_path(node, "name", source) {
                let kind = cx.pick(OutlineKind::Method, OutlineKind::Function);
                symbols.push(flat_sym(kind, name, &node));
            }
            Some(Scope::Local)
        }
        "test_item" => {
            emit_field(symbols, OutlineKind::Function, node, "name", source);
            Some(Scope::Local)
        }
        "block" => Some(Scope::Local),
        _ => Some(cx.scope),
    }
}

/// Slice a dotted Blood `_bare_path` stored under repeated `field` children
/// (e.g. `Line.total`) directly from `source` so label derivation locates it.
fn blood_field_path<'a>(node: Node<'_>, field: &str, source: &'a str) -> Option<&'a str> {
    let parts = children_in_field(node, field);
    let first = parts.first()?;
    let last = parts.last()?;
    let span = source.get(first.start_byte()..last.end_byte())?.trim();
    (!span.is_empty()).then_some(span)
}

fn blood_namespace_path<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    let mut first = None;
    let mut last = None;
    for child in node.named_children(&mut cursor) {
        if matches!(child.kind(), "identifier" | "raw_identifier") {
            if first.is_none() {
                first = Some(child);
            }
            last = Some(child);
        }
    }
    let span = source.get(first?.start_byte()..last?.end_byte())?.trim();
    (!span.is_empty()).then_some(span)
}

#[cfg(test)]
mod tests {
    use crate::outline::extract::tests::outline_text;
    use crate::syntax::LanguageId;

    #[test]
    fn zig_outline() {
        let source = r#"const std = @import("std");
pub const P = struct {
    x: i32,
    pub const K = 3;
    pub fn init() P { const local = 1; return .{ .x = 0 }; }
};
const E = enum { a, b };
const Err = error{ Bad };
pub fn main() !void {}
var g: i32 = 1;
test "adds" {}
pub fn Gen(comptime T: type) type { return struct { v: T }; }
"#;
        let expected = r#"Struct pub const P
  Field x
  Constant pub const K
  Method pub fn init
Enum const E
  EnumVariant a
  EnumVariant b
Enum const Err
  EnumVariant Bad
Function pub fn main
Constant var g
Function test "adds"
Function pub fn Gen
  Field v
"#;
        assert_eq!(outline_text(LanguageId::Zig, source), expected);
    }

    #[test]
    fn odin_outline() {
        let source = "package main
Color :: enum u8 { Red = 1, Green }
Point :: struct {
\tx: int,
\ty, z: f32,
}
main :: proc() {
\tlocal := 1
\tinner :: proc() {}
}
X :: 10
y: int = 2
Alias :: distinct int
";
        let expected = "Module package main
Enum Color :: enum
  EnumVariant Red
  EnumVariant Green
Struct Point :: struct
  Field x
  Field y
  Field z
Function main :: proc
  Function inner :: proc
Constant X
Constant y
Interface Alias
";
        assert_eq!(outline_text(LanguageId::Odin, source), expected);
    }

    #[test]
    fn glsl_outline() {
        let source = "#define PI 3.14
uniform mat4 mvp;
struct Light { vec3 pos; };
in vec3 p;
layout(std140) uniform Block { mat4 m; } blk;
float sq(float x) { float l = 1.0; return x * x; }
void main() {}
";
        let expected = "Constant #define PI
Constant uniform mat4 mvp
Struct struct Light
  Field vec3 pos
Constant in vec3 p
Struct layout(std140) uniform Block
  Field mat4 m
Function float sq
Function void main
";
        assert_eq!(outline_text(LanguageId::Glsl, source), expected);
    }

    #[test]
    fn objective_c_outline() {
        let source = "#define MAXV 3
typedef struct { int a; } S;
enum Col { Red, Green };
@interface Foo : NSObject {
  int ivar;
}
@property (nonatomic) int x;
- (void)bar:(int)a with:(int)b;
+ (id)make;
@end
@interface Foo (Cat)
- (void)catm;
@end
@implementation Foo
- (void)bar:(int)a with:(int)b { int local = 1; }
@end
@protocol P <NSObject>
- (void)req;
@end
int main(void) { return 0; }
int gvar = 1;
";
        let expected = "Constant #define MAXV
Struct typedef struct { int a; } S
  Field int a
Enum enum Col
  EnumVariant Red
  EnumVariant Green
Class @interface Foo
  Field int ivar
  Property @property (nonatomic) int x
  Method - (void)bar:(int)a with:(int)b
  Method + (id)make
Class @interface Foo (Cat)
  Method - (void)catm
Impl @implementation Foo
  Method - (void)bar:(int)a with:(int)b
Interface @protocol P
  Method - (void)req
Function int main
Constant int gvar
";
        assert_eq!(outline_text(LanguageId::ObjectiveC, source), expected);
    }

    #[test]
    fn objective_c_methods_are_named_by_selector() {
        let source = "@interface Foo\n- (void)bar:(int)a with:(int)b;\n- (void)run;\n@end\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_objc::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(source, None).unwrap();
        let outline = crate::outline::extract_outline(&tree, source, LanguageId::ObjectiveC, 1);
        let names: Vec<_> = outline.roots[0]
            .children
            .iter()
            .map(|method| method.name.as_str())
            .collect();
        assert_eq!(names, ["bar:with:", "run"]);
    }

    #[test]
    fn d_outline() {
        let source = "module m.sub;
struct S {
  int a;
  string b, c;
  this(int a) { this.a = a; }
  ~this() {}
  void f() { int v; }
}
class C : B { enum K = 3; alias Q = int; }
interface I { void g(); }
enum E { A, B }
alias T = int;
template Tm(T) { T v; }
int global = 3;
auto av = 1;
unittest { }
void main() {}
";
        let expected = "Module module m.sub
Struct struct S
  Field int a
  Field string b
  Field c
  Method this
  Method ~this
  Method void f
Class class C
  Constant enum K
  Interface alias Q
Interface interface I
  Method void g
Enum enum E
  EnumVariant A
  EnumVariant B
Interface alias T
Class template Tm
  Field T v
Constant int global
Constant auto av
Function unittest
Function void main
";
        assert_eq!(outline_text(LanguageId::D, source), expected);
    }

    #[test]
    fn ada_outline() {
        let source = "package Q is
   type Color is (Red, Green);
   type T is record
      A, B : Integer;
   end record;
   X : constant Integer := 1;
   procedure D;
   function G (X : Integer) return Integer;
   task type Worker is
      entry Start;
   end Worker;
end Q;
package body Q is
   procedure D is
      L : Integer;
      procedure Nested is
      begin
         null;
      end Nested;
   begin
      null;
   end D;
end Q;
generic
   type Item is private;
procedure Swap (A, B : in out Item);
";
        let expected = "Module package Q
  Enum type Color
    EnumVariant Red
    EnumVariant Green
  Struct type T
    Field A
    Field B
  Constant X
  Function procedure D
  Function function G
  Class task type Worker
    Method entry Start
Module package body Q
  Function procedure D
    Function procedure Nested
Function procedure Swap
";
        assert_eq!(outline_text(LanguageId::Ada, source), expected);
    }

    #[test]
    fn vhdl_outline() {
        let source = "entity e is
  port (a : in bit; b : out bit);
end entity e;
architecture rtl of e is
  signal s, s2 : bit;
  constant k : integer := 1;
  type state_t is (idle, run);
  component comp is
    port (x : in bit);
  end component;
  function f(x : bit) return bit is begin return x; end function;
begin
  p : process(a)
    variable v : integer;
  begin end process p;
  u1 : comp port map (x => a);
end architecture rtl;
package pk is
  procedure pp(x : in bit);
end package pk;
";
        let expected = "Module entity e
  Field a
  Field b
Module architecture rtl of e
  Field signal s
  Field s2
  Constant constant k
  Enum type state_t
    EnumVariant idle
    EnumVariant run
  Interface component comp
  Function function f
  Function p : process
  Property u1 : comp
Module package pk
  Function procedure pp
";
        assert_eq!(outline_text(LanguageId::Vhdl, source), expected);
    }

    #[test]
    fn kotlin_outline() {
        let source = "package p

class C(val x: Int) : B() {
  val p = 1
  fun m(a: Int): Int {
    val local = 1
    return a
  }
  constructor(a: Int, b: Int) : this(a)
  companion object {
    const val K = 1
  }
}
interface I {
  fun g()
}
object O {
  fun h() {}
}
enum class E {
  A, B;
  fun ef() {}
}
data class D(val a: Int)
fun top() {}
val tp = 2
typealias T = Int
";
        let expected = "Class class C
  Property val x
  Property val p
  Method fun m
  Method constructor
  Class companion object
    Property const val K
Interface interface I
  Method fun g
Class object O
  Method fun h
Enum enum class E
  EnumVariant A
  EnumVariant B
  Method fun ef
Class data class D
  Property val a
Function fun top
Constant val tp
Interface typealias T
";
        assert_eq!(outline_text(LanguageId::Kotlin, source), expected);
    }

    #[test]
    fn dart_outline() {
        let source = "class C extends B {
  int x = 1;
  C(this.x);
  C.named(int a) : x = a;
  void m(int a) { var local = 1; }
  int get g => 1;
  set g(int v) {}
}
mixin M on C { void mm() {} }
enum E { a, b }
extension X on C { void e() {} }
typedef F = void Function();
void main() {}
int top = 1;
final t2 = 2, t3 = 3;
";
        let expected = "Class class C
  Field int x
  Method C
  Method C.named
  Method void m
  Property int get g
  Property set g
Class mixin M
  Method void mm
Enum enum E
  EnumVariant a
  EnumVariant b
Impl extension X
  Method void e
Interface typedef F
Function void main
Constant int top
Constant final t2
Constant t3
";
        assert_eq!(outline_text(LanguageId::Dart, source), expected);
    }

    #[test]
    fn nim_outline() {
        let source = "type
  P = object
    x: int
    y*, z: float
  E = enum a, b
  A = int
proc greet*(name: string): string =
  let local = 1
  name
func f(x: int): int = x
method m(p: P) = discard
template t(x: untyped) = x
const C = 1
const
  C2* = 2
var g = 2
";
        let expected = "Struct P
  Field x
  Field y
  Field z
Enum E
  EnumVariant a
  EnumVariant b
Interface A
Function proc greet
Function func f
Method method m
Function template t
Constant const C
Constant C2
Constant var g
";
        assert_eq!(outline_text(LanguageId::Nim, source), expected);
    }

    #[test]
    fn v_outline() {
        let source = "module main
struct S {
  a int
}
enum E { a b }
interface I { f() }
fn (s S) m() {}
fn greet(name string) string { return name }
const c = 1
type T = int
";
        let expected = "Module module main
Struct struct S
  Field a
Enum enum E
  EnumVariant a
  EnumVariant b
Interface interface I
  Method f
Method fn (s S) m
Function fn greet
Constant const c
Interface type T
";
        assert_eq!(outline_text(LanguageId::V, source), expected);
    }

    #[test]
    fn wgsl_outline() {
        let source = "struct S { a: f32, @location(0) b: vec3<f32> }
@group(0) @binding(0) var<uniform> u: S;
const C: f32 = 1.0;
alias A = f32;
fn greet(name: u32) -> u32 { let x = 1.0; return name; }
";
        let expected = "Struct struct S
  Field a
  Field @location(0) b
Constant @group(0) @binding(0) var<uniform> u
Constant const C
Interface alias A
Function fn greet
";
        assert_eq!(outline_text(LanguageId::Wgsl, source), expected);
    }

    #[test]
    fn wit_outline() {
        let source = "package a:b@1.0.0;
interface greeter {
  record r { a: u32 }
  enum e { x, y }
  variant v { a, b(u32) }
  flags fl { read }
  type t = u32;
  greet: func(name: string) -> string;
  resource res { constructor(a: u32); m: func(); }
}
world w {
  import greeter;
  export run: func();
}
";
        let expected = "Namespace package a:b@1.0.0
Interface interface greeter
  Struct record r
    Field a
  Enum enum e
    EnumVariant x
    EnumVariant y
  Enum variant v
    EnumVariant a
    EnumVariant b
  Enum flags fl
    EnumVariant read
  Interface type t
  Method greet: func
  Class resource res
    Method constructor
    Method m: func
Module world w
  Function export run: func
";
        assert_eq!(outline_text(LanguageId::Wit, source), expected);
    }

    #[test]
    fn pony_outline() {
        let source = "actor Main
  let x: U32 = 1
  new create(env: Env) =>
    let local: U32 = 2
    None
  be b() => None
  fun f(a: U32): U32 => a
class C
  var v: U32 = 0
interface I
  fun g()
trait T
primitive P
struct S
type A is U32
";
        let expected = "Class actor Main
  Field let x
  Method new create
  Method be b
  Method fun f
Class class C
  Field var v
Interface interface I
  Method fun g
Trait trait T
Class primitive P
Struct struct S
Interface type A
";
        assert_eq!(outline_text(LanguageId::Pony, source), expected);
    }

    #[test]
    fn protobuf_outline() {
        let source = "syntax = \"proto3\";
package p.q;
message Greeter {
  string name = 1;
  map<string, int32> m = 3;
  message Inner { int32 a = 1; }
  enum K { A = 0; }
  oneof o { int32 b = 4; }
}
service S { rpc Call (Greeter) returns (Greeter); }
";
        let expected = "Namespace package p.q
Struct message Greeter
  Field string name
  Field map<string, int32> m
  Struct message Inner
    Field int32 a
  Enum enum K
    EnumVariant A
  Struct oneof o
    Field int32 b
Interface service S
  Method rpc Call
";
        assert_eq!(outline_text(LanguageId::Protobuf, source), expected);
    }

    #[test]
    fn blood_outline() {
        let source = "namespace shop.cart
pub type Percent = u64 where self <= 100
pub const LIMIT: u64 = 10
pub struct Line {
    pub sku: str,
    qty: u64 = 1,
}
pub enum Status {
    Open,
    Paid { at: u64 },
}
pub trait Priced {
    fn total(self: Self) -> u64
}
impl Priced for Line {
    fn total(self: Line) -> u64 {
        let local = 1
        local
    }
}
pub service Clock {
    fn now() -> u64
}
pub bundle AppServices = { Clock }
pub layer FixedClock(t: u64) : Clock {
    let start: u64 = t
    fn now() -> u64 { start }
}
pub fn Line.describe(l: Line) -> str { l.sku }
test \"cart totals\" {
    assert true
}
prop \"monotonic\" (n: u64) {
    assert n == n
}
";
        let expected = "Namespace namespace shop.cart
Interface pub type Percent
Constant pub const LIMIT
Struct pub struct Line
  Field pub sku
  Field qty
Enum pub enum Status
  EnumVariant Open
  EnumVariant Paid
Trait pub trait Priced
  Method fn total
Impl impl Priced for Line
  Method fn total
Interface pub service Clock
  Method fn now
Interface pub bundle AppServices
Impl pub layer FixedClock
  Field let start
  Method fn now
Function pub fn Line.describe
Function test \"cart totals\"
Function prop \"monotonic\"
";
        assert_eq!(outline_text(LanguageId::Blood, source), expected);
    }

    #[test]
    fn broken_sources_do_not_panic() {
        let source = "}{ (( :: struct enum = é\n@interface\n- (void)\ntype = object\nconst (\n\
                      fn (\nentity is port (\npackage body is\n'\"`\n";
        for language in [
            LanguageId::D,
            LanguageId::ObjectiveC,
            LanguageId::Odin,
            LanguageId::Zig,
            LanguageId::Glsl,
            LanguageId::Ada,
            LanguageId::Kotlin,
            LanguageId::Dart,
            LanguageId::Vhdl,
            LanguageId::Wit,
            LanguageId::Nim,
            LanguageId::Wgsl,
            LanguageId::V,
            LanguageId::Pony,
            LanguageId::Protobuf,
            LanguageId::Blood,
        ] {
            outline_text(language, source);
            outline_text(language, &source.repeat(3));
        }
    }
}
