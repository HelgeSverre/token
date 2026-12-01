//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use std::collections::{HashMap, HashSet};

use super::*;

flat_outline!(SCHEME_OUTLINE, SCHEME_OUTLINE_IMPL, extract_scheme_symbols);
flat_outline!(
    COMMON_LISP_OUTLINE,
    COMMON_LISP_OUTLINE_IMPL,
    extract_common_lisp_symbols
);
flat_outline!(
    CLOJURE_OUTLINE,
    CLOJURE_OUTLINE_IMPL,
    extract_clojure_symbols
);
flat_outline!(JANET_OUTLINE, JANET_OUTLINE_IMPL, extract_janet_symbols);
flat_outline!(FENNEL_OUTLINE, FENNEL_OUTLINE_IMPL, extract_fennel_symbols);
flat_outline!(
    HASKELL_OUTLINE,
    HASKELL_OUTLINE_IMPL,
    extract_haskell_symbols
);
flat_outline!(OCAML_OUTLINE, OCAML_OUTLINE_IMPL, extract_ocaml_symbols);
flat_outline!(
    OCAML_INTERFACE_OUTLINE,
    OCAML_INTERFACE_OUTLINE_IMPL,
    extract_ocaml_symbols
);
flat_outline!(
    STANDARD_ML_OUTLINE,
    STANDARD_ML_OUTLINE_IMPL,
    extract_sml_symbols
);
flat_outline!(ERLANG_OUTLINE, ERLANG_OUTLINE_IMPL, extract_erlang_symbols);
flat_outline!(ROC_OUTLINE, ROC_OUTLINE_IMPL, extract_roc_symbols);

// =============================================================================
// Shared helpers
// =============================================================================

fn child_of_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let child = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == kind);
    child
}

/// Stretches an already emitted symbol over a later node: the next clause or
/// equation of the same function.
fn extend_symbol(symbol: &mut FlatSymbol, node: &Node) {
    if node.end_byte() > symbol.end_byte {
        symbol.end_byte = node.end_byte();
        symbol.range.end_line = node.end_position().row;
        symbol.range.end_col = node.end_position().column;
    }
}

/// Emits one symbol per binding of a `let … and …` style declaration. The
/// first binding's symbol starts at the declaration keyword and each later
/// one at its `and`, so the labels read `let f` and `and g` and the bindings
/// stay siblings.
fn push_bindings<'tree>(
    declaration: Node<'tree>,
    binding_kinds: &[&str],
    symbols: &mut Vec<FlatSymbol>,
    symbol_for: impl Fn(Node<'tree>) -> Option<FlatSymbol>,
) {
    let mut start = declaration;
    let mut cursor = declaration.walk();
    for child in declaration.children(&mut cursor) {
        if child.kind() == "and" {
            start = child;
        } else if binding_kinds.contains(&child.kind()) {
            if let Some(mut symbol) = symbol_for(child) {
                symbol.start_byte = start.start_byte();
                symbol.range.start_line = start.start_position().row;
                symbol.range.start_col = start.start_position().column;
                symbols.push(symbol);
            }
        }
    }
}

// =============================================================================
// Lisps: definition forms only
// =============================================================================
//
// Only forms at the top level, or inside a wrapper that keeps its body at the
// top level (`begin`, `progn`, `eval-when`, a module), are definitions worth
// listing. Quoted data, function bodies and data literals are never entered:
// the walk only follows list nodes whose head the dialect names.

const MAX_FORM_DEPTH: usize = 32;

/// Classifies one list form, pushing its symbols. Returns whether the forms
/// nested in it are still top-level definitions.
type LispForm = for<'tree> fn(Node<'tree>, &str, &mut Vec<FlatSymbol>) -> bool;

fn walk_forms(
    parent: Node,
    source: &str,
    list_kind: &str,
    form: LispForm,
    depth: usize,
    symbols: &mut Vec<FlatSymbol>,
) {
    if depth > MAX_FORM_DEPTH {
        return;
    }
    let mut cursor = parent.walk();
    for child in parent.named_children(&mut cursor) {
        let descend = if child.kind() == list_kind {
            form(child, source, symbols)
        } else {
            // Reader conditionals hold one top-level form per platform.
            child.is_error() || matches!(child.kind(), "read_cond_lit" | "splicing_read_cond_lit")
        };
        if descend {
            walk_forms(child, source, list_kind, form, depth + 1, symbols);
        }
    }
}

/// The elements of a list form, without comments and discarded forms.
fn lisp_items<'tree>(node: Node<'tree>) -> Vec<Node<'tree>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| {
            !child.is_extra() && !child.kind().contains("comment") && child.kind() != "dis_expr"
        })
        .collect()
}

fn lisp_head<'a>(items: &[Node], kind: &str, source: &'a str) -> Option<&'a str> {
    items
        .first()
        .filter(|head| head.kind() == kind)
        .and_then(|head| node_name(head, source))
}

/// Whether `node` is a list form headed by one of `heads` (`(lambda …)`).
fn is_form_of(
    node: Node,
    list_kind: &str,
    symbol_kind: &str,
    heads: &[&str],
    source: &str,
) -> bool {
    node.kind() == list_kind
        && node
            .named_child(0)
            .filter(|head| head.kind() == symbol_kind)
            .and_then(|head| node_name(&head, source))
            .is_some_and(|head| heads.contains(&head))
}

fn extract_scheme_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_forms(root, source, "list", scheme_form, 0, &mut symbols);
    symbols
}

fn scheme_form<'tree>(node: Node<'tree>, source: &str, symbols: &mut Vec<FlatSymbol>) -> bool {
    let items = lisp_items(node);
    let Some(head) = lisp_head(&items, "symbol", source) else {
        return false;
    };
    let kind = match head {
        "begin" | "begin-for-syntax" | "eval-when" => return true,
        "module" | "module*" | "module+" | "define-library" | "library" | "define-module" => {
            OutlineKind::Module
        }
        "define-record-type" | "define-structure" | "define-struct" | "struct" | "define-class" => {
            OutlineKind::Struct
        }
        "define-syntax" | "define-syntax-rule" | "define-macro" | "defmacro" | "define-method"
        | "define-generic" => OutlineKind::Function,
        // These bind several names at once.
        "define-values" | "define-syntaxes" => return false,
        _ if head == "define" || head == "define*" || head.starts_with("define-") => {
            OutlineKind::Constant
        }
        _ => return false,
    };
    let Some(target) = items.get(1).copied() else {
        return false;
    };
    let is_module = kind == OutlineKind::Module;
    // `(define-library (my lib) …)` is named by the whole list,
    // `(define ((curried a) b) …)` by the innermost head.
    let name_node = if is_module && target.kind() == "list" {
        Some(target)
    } else {
        scheme_name(target)
    };
    let Some(name) = name_node.and_then(|name| node_name(&name, source)) else {
        return false;
    };
    let kind = if kind == OutlineKind::Constant
        && (target.kind() == "list"
            || items.get(2).is_some_and(|value| {
                is_form_of(
                    *value,
                    "list",
                    "symbol",
                    &["lambda", "λ", "case-lambda", "named-lambda"],
                    source,
                )
            })) {
        OutlineKind::Function
    } else {
        kind
    };
    symbols.push(flat_sym(kind, name, &node));
    if head == "define-record-type" {
        // (define-record-type name (constructor …) predicate (field accessor …)…)
        for field in items.iter().skip(4).filter(|item| item.kind() == "list") {
            if let Some(name) = scheme_name(*field).and_then(|name| node_name(&name, source)) {
                symbols.push(flat_sym(OutlineKind::Field, name, field));
            }
        }
    }
    is_module
}

fn scheme_name(mut node: Node) -> Option<Node> {
    for _ in 0..8 {
        match node.kind() {
            "symbol" => return Some(node),
            "list" => node = lisp_items(node).first().copied()?,
            _ => return None,
        }
    }
    None
}

fn extract_common_lisp_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_forms(root, source, "list_lit", common_lisp_form, 0, &mut symbols);
    symbols
}

fn common_lisp_form<'tree>(node: Node<'tree>, source: &str, symbols: &mut Vec<FlatSymbol>) -> bool {
    let items = lisp_items(node);
    let Some(first) = items.first().copied() else {
        return false;
    };
    // The grammar parses `defun`, `defmacro`, `defgeneric` and `defmethod`
    // (and `lambda`, which has no name) into a dedicated node.
    if first.kind() == "defun" {
        if let Some(header) = child_of_kind(first, "defun_header") {
            let is_method = header
                .child_by_field_name("keyword")
                .and_then(|keyword| node_name(&keyword, source))
                .is_some_and(|keyword| keyword.eq_ignore_ascii_case("defmethod"));
            let kind = if is_method {
                OutlineKind::Method
            } else {
                OutlineKind::Function
            };
            if let Some(name) = header
                .child_by_field_name("function_name")
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(kind, name, &node));
            }
        }
        return false;
    }
    // `cl:defvar` is the same form as `defvar`.
    let head = if first.kind() == "package_lit" {
        first.child_by_field_name("symbol")
    } else {
        Some(first)
    };
    let Some(head) = head
        .filter(|head| head.kind() == "sym_lit")
        .and_then(|head| node_name(&head, source))
    else {
        return false;
    };
    let head = head.to_ascii_lowercase();
    let kind = match head.as_str() {
        "progn" | "eval-when" | "let" | "let*" | "flet" | "labels" | "macrolet"
        | "symbol-macrolet" | "locally" | "when" | "unless" => return true,
        "defvar" | "defparameter" | "defvar-local" | "defcustom" => OutlineKind::Property,
        "defconstant" | "defconst" => OutlineKind::Constant,
        "defclass" | "define-condition" => OutlineKind::Class,
        "defstruct" | "cl-defstruct" => OutlineKind::Struct,
        "defpackage" | "define-package" => OutlineKind::Module,
        "deftype" => OutlineKind::Interface,
        "cl-defmethod" => OutlineKind::Method,
        // Any other defining macro: `deftest`, `define-compiler-macro`, …
        _ if head.starts_with("def") => {
            if items.get(2).is_some_and(|item| item.kind() == "list_lit") {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            }
        }
        _ => return false,
    };
    let Some(target) = items.get(1).copied() else {
        return false;
    };
    let name_node = match target.kind() {
        "sym_lit" | "kwd_lit" | "str_lit" | "package_lit" => Some(target),
        // `(defstruct (name options…) …)` or `(cl-defun (setf name) …)`.
        "list_lit" => lisp_items(target)
            .first()
            .filter(|inner| inner.kind() == "sym_lit")
            .map(|inner| {
                let is_setf = node_name(inner, source)
                    .is_some_and(|inner| inner.eq_ignore_ascii_case("setf"));
                if is_setf {
                    target
                } else {
                    *inner
                }
            }),
        _ => None,
    };
    let Some(name) = name_node.and_then(|name| node_name(&name, source)) else {
        return false;
    };
    symbols.push(flat_sym(kind, name, &node));

    let slots = match head.as_str() {
        // (defclass name (supers…) (slots…) options…)
        "defclass" | "define-condition" => items
            .get(3)
            .filter(|slots| slots.kind() == "list_lit")
            .map(|slots| lisp_items(*slots))
            .unwrap_or_default(),
        // (defstruct name slots…)
        "defstruct" | "cl-defstruct" => items.get(2..).unwrap_or_default().to_vec(),
        _ => Vec::new(),
    };
    for slot in slots {
        let name_node = match slot.kind() {
            "sym_lit" => Some(slot),
            "list_lit" => lisp_items(slot)
                .first()
                .copied()
                .filter(|name| name.kind() == "sym_lit"),
            _ => None,
        };
        if let Some(name) = name_node.and_then(|name| node_name(&name, source)) {
            symbols.push(flat_sym(OutlineKind::Field, name, &slot));
        }
    }
    false
}

fn extract_clojure_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_forms(root, source, "list_lit", clojure_form, 0, &mut symbols);
    symbols
}

/// The name part of a Clojure symbol, without its namespace and metadata.
fn clojure_symbol(node: Node) -> Option<Node> {
    (node.kind() == "sym_lit")
        .then(|| node.child_by_field_name("name"))
        .flatten()
}

fn clojure_form<'tree>(node: Node<'tree>, source: &str, symbols: &mut Vec<FlatSymbol>) -> bool {
    let items = lisp_items(node);
    // `s/def` and `clojure.core/defn` classify by their unqualified name.
    let Some(head) = items
        .first()
        .and_then(|head| clojure_symbol(*head))
        .and_then(|head| node_name(&head, source))
    else {
        return false;
    };
    let kind = match head {
        "do" | "when" | "when-not" | "if" | "if-not" | "let" | "binding" | "locking" => {
            return true
        }
        "ns" => OutlineKind::Module,
        "defn" | "defn-" | "defmacro" | "defmulti" | "deftest" | "definline" => {
            OutlineKind::Function
        }
        "defmethod" => OutlineKind::Method,
        "defprotocol" | "definterface" => OutlineKind::Interface,
        "defrecord" | "deftype" | "defstruct" => OutlineKind::Struct,
        "extend-type" | "extend-protocol" => OutlineKind::Impl,
        // `def`, `defonce` and any other defining macro (`defroutes`, `s/def`).
        _ if head.starts_with("def") => {
            let is_function = items.iter().skip(2).any(|item| item.kind() == "vec_lit")
                || items.last().is_some_and(|value| {
                    value.kind() == "anon_fn_lit"
                        || (value.kind() == "list_lit"
                            && lisp_items(*value)
                                .first()
                                .and_then(|head| clojure_symbol(*head))
                                .and_then(|head| node_name(&head, source))
                                .is_some_and(|head| matches!(head, "fn" | "fn*")))
                });
            if is_function {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            }
        }
        _ => return false,
    };
    let Some(target) = items.get(1).copied() else {
        return false;
    };
    let name_node = match target.kind() {
        "sym_lit" => clojure_symbol(target),
        // `(s/def ::spec …)`
        "kwd_lit" if kind == OutlineKind::Constant => Some(target),
        _ => None,
    };
    let Some(name_node) = name_node else {
        return false;
    };
    // A multimethod implementation is told apart by its dispatch value:
    // `(defmethod area :circle`.
    let with_dispatch = items
        .get(2)
        .filter(|dispatch| {
            kind == OutlineKind::Method
                && dispatch.end_position().row == name_node.start_position().row
                && dispatch.end_byte().saturating_sub(name_node.start_byte()) <= 80
        })
        .and_then(|dispatch| source.get(name_node.start_byte()..dispatch.end_byte()));
    let Some(name) = with_dispatch.or_else(|| node_name(&name_node, source)) else {
        return false;
    };
    symbols.push(flat_sym(kind, name, &node));

    if matches!(
        kind,
        OutlineKind::Interface | OutlineKind::Struct | OutlineKind::Impl
    ) {
        // Protocol signatures and inline method implementations: `(name [args] …)`.
        for member in items
            .iter()
            .skip(2)
            .filter(|item| item.kind() == "list_lit")
        {
            if let Some(name) = lisp_items(*member)
                .first()
                .and_then(|name| clojure_symbol(*name))
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::Method, name, member));
            }
        }
    }
    false
}

fn extract_janet_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    janet_forms(root, source, 0, &mut symbols);
    symbols
}

fn janet_forms(parent: Node, source: &str, depth: usize, symbols: &mut Vec<FlatSymbol>) {
    if depth > MAX_FORM_DEPTH {
        return;
    }
    let mut cursor = parent.walk();
    for node in parent.named_children(&mut cursor) {
        match node.kind() {
            // The grammar has nodes for `def`, `var` and the `defn` family
            // (`defn`, `defn-`, `defmacro`, `defmacro-`, `varfn`).
            "def" | "var" | "extra_defs" => {
                let is_function = node
                    .child_by_field_name("value")
                    .is_some_and(|value| value.kind() == "fn");
                let kind = match node.kind() {
                    "extra_defs" => OutlineKind::Function,
                    _ if is_function => OutlineKind::Function,
                    "var" => OutlineKind::Property,
                    _ => OutlineKind::Constant,
                };
                // Destructuring definitions have a pattern instead of a name.
                if let Some(name) = node
                    .child_by_field_name("name")
                    .filter(|name| name.kind() == "symbol")
                    .and_then(|name| node_name(&name, source))
                {
                    symbols.push(flat_sym(kind, name, &node));
                }
            }
            "tuple" => {
                let items = lisp_items(node);
                match lisp_head(&items, "symbol", source) {
                    Some(head @ ("def-" | "var-" | "defglobal" | "varglobal")) => {
                        let kind = if head.starts_with("var") {
                            OutlineKind::Property
                        } else {
                            OutlineKind::Constant
                        };
                        if let Some(name) = items
                            .get(1)
                            .filter(|name| matches!(name.kind(), "symbol" | "str_literal"))
                            .and_then(|name| node_name(name, source))
                        {
                            symbols.push(flat_sym(kind, name, &node));
                        }
                    }
                    Some("when" | "unless" | "if" | "comptime" | "compwhen" | "compif") => {
                        janet_forms(node, source, depth + 1, symbols);
                    }
                    _ => {}
                }
            }
            "do" | "upscope" | "body" => janet_forms(node, source, depth + 1, symbols),
            _ if node.is_error() => janet_forms(node, source, depth + 1, symbols),
            _ => {}
        }
    }
}

/// Fennel bindings are block scoped, so only the file's own forms count.
fn extract_fennel_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        match node.kind() {
            "local_form" | "var_form" | "global_form" => {
                let mut pairs = node.walk();
                for pair in node
                    .named_children(&mut pairs)
                    .filter(|pair| pair.kind() == "binding_pair")
                {
                    let is_function = pair.child_by_field_name("rhs").is_some_and(|value| {
                        matches!(value.kind(), "fn_form" | "lambda_form" | "hashfn_form")
                    });
                    let kind = if is_function {
                        OutlineKind::Function
                    } else if node.kind() == "var_form" {
                        OutlineKind::Property
                    } else {
                        OutlineKind::Constant
                    };
                    // Destructuring binds several names; those are skipped.
                    if let Some(name) = pair
                        .child_by_field_name("lhs")
                        .filter(|name| name.kind() == "symbol_binding")
                        .and_then(|name| node_name(&name, source))
                    {
                        symbols.push(flat_sym(kind, name, &node));
                    }
                }
            }
            "fn_form" | "lambda_form" | "macro_form" => {
                if let Some(name) = node
                    .child_by_field_name("name")
                    .and_then(|name| node_name(&name, source))
                {
                    symbols.push(flat_sym(OutlineKind::Function, name, &node));
                }
            }
            // (macros {:name (fn [] …)})
            "list" => {
                let is_macros = node
                    .child_by_field_name("call")
                    .and_then(|call| node_name(&call, source))
                    == Some("macros");
                let Some(table) = child_of_kind(node, "table").filter(|_| is_macros) else {
                    continue;
                };
                let mut pairs = table.walk();
                for pair in table
                    .named_children(&mut pairs)
                    .filter(|pair| pair.kind() == "table_pair")
                {
                    if let Some(name) = pair
                        .child_by_field_name("key")
                        .and_then(|key| node_name(&key, source))
                    {
                        symbols.push(flat_sym(OutlineKind::Function, name, &pair));
                    }
                }
            }
            _ => {}
        }
    }
    symbols
}

// =============================================================================
// Haskell
// =============================================================================

fn extract_haskell_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        match node.kind() {
            "header" => {
                if let Some(name) = node
                    .child_by_field_name("module")
                    .and_then(|name| node_name(&name, source))
                {
                    symbols.push(haskell_sym(OutlineKind::Module, name, &node, source));
                }
            }
            "declarations" => haskell_declarations(node, source, false, &mut symbols),
            _ => {}
        }
    }
    symbols
}

/// The grammar starts some nodes at the layout whitespace before them; a
/// symbol starts at the first character of the declaration.
fn haskell_sym(kind: OutlineKind, name: &str, node: &Node, source: &str) -> FlatSymbol {
    let mut symbol = flat_sym(kind, name, node);
    let text = source
        .get(symbol.start_byte..symbol.end_byte)
        .unwrap_or_default();
    let blank = &text[..text.len() - text.trim_start().len()];
    symbol.start_byte += blank.len();
    match blank.rfind('\n') {
        Some(newline) => {
            symbol.range.start_line += blank.matches('\n').count();
            symbol.range.start_col = blank.len() - newline - 1;
        }
        None => symbol.range.start_col += blank.len(),
    }
    symbol
}

/// A binder as `(key, shown)`: `(<+>)` and `` `op` `` are shown as written
/// but looked up by the bare operator, which is how equations spell them.
fn haskell_binder<'a>(node: Node, source: &'a str) -> Option<(&'a str, &'a str)> {
    let shown = node_name(&node, source)?;
    let key = match node.kind() {
        "prefix_id" | "infix_id" => node
            .named_child(0)
            .and_then(|inner| node_name(&inner, source))
            .unwrap_or(shown),
        _ => shown,
    };
    Some((key, shown))
}

/// The head of an instance-like declaration: `C Int` in `instance C Int where`.
fn haskell_head<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let name = node.child_by_field_name("name")?;
    let end = node
        .child_by_field_name("patterns")
        .map_or(name.end_byte(), |patterns| patterns.end_byte());
    source
        .get(name.start_byte()..end)
        .filter(|head| !head.contains('\n'))
        .or_else(|| node_name(&name, source))
}

/// One declaration list: a module's, or the body of a class or instance.
/// A function is one symbol however many signatures and equations spell it.
fn haskell_declarations(list: Node, source: &str, members: bool, symbols: &mut Vec<FlatSymbol>) {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut cursor = list.walk();
    for node in list.named_children(&mut cursor) {
        haskell_declaration(node, source, members, &mut seen, symbols);
    }
}

fn haskell_declaration<'a>(
    node: Node,
    source: &'a str,
    members: bool,
    seen: &mut HashMap<&'a str, usize>,
    symbols: &mut Vec<FlatSymbol>,
) {
    let named = |kind: OutlineKind, symbols: &mut Vec<FlatSymbol>| {
        if let Some(name) = node
            .child_by_field_name("name")
            .and_then(|name| node_name(&name, source))
        {
            symbols.push(haskell_sym(kind, name, &node, source));
        }
    };
    match node.kind() {
        "signature" => {
            let kind = if members {
                OutlineKind::Method
            } else if node
                .child_by_field_name("type")
                .is_some_and(|ty| matches!(ty.kind(), "function" | "context" | "forall"))
            {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            };
            // `names` is checked first: a field lookup for `name` also finds
            // the first name inside the list.
            if let Some(names) = node.child_by_field_name("names") {
                // `a, b :: Int` declares each name; each is its own symbol.
                let mut cursor = names.walk();
                for name in names.children_by_field_name("name", &mut cursor) {
                    if let Some((key, shown)) = haskell_binder(name, source) {
                        if !seen.contains_key(key) {
                            seen.insert(key, symbols.len());
                            symbols.push(haskell_sym(kind, shown, &name, source));
                        }
                    }
                }
            } else if let Some((key, shown)) = node
                .child_by_field_name("name")
                .and_then(|name| haskell_binder(name, source))
            {
                if !seen.contains_key(key) {
                    seen.insert(key, symbols.len());
                    symbols.push(haskell_sym(kind, shown, &node, source));
                }
            }
        }
        "function" | "bind" => {
            // `a <+> b = …` defines the operator between its operands.
            let binder = node.child_by_field_name("name").or_else(|| {
                child_of_kind(node, "infix").and_then(|infix| infix.child_by_field_name("operator"))
            });
            // Pattern bindings such as `(a, b) = …` have no single name.
            let Some((key, shown)) = binder.and_then(|binder| haskell_binder(binder, source))
            else {
                return;
            };
            let is_function = node.kind() == "function";
            match seen.get(key).copied() {
                Some(index) => {
                    let last = symbols.len() - 1;
                    if let Some(symbol) = symbols.get_mut(index) {
                        if is_function && symbol.kind == OutlineKind::Constant {
                            symbol.kind = OutlineKind::Function;
                        }
                        // Only while nothing else was declared in between.
                        if index == last {
                            extend_symbol(symbol, &node);
                        }
                    }
                }
                None => {
                    let kind = if members {
                        OutlineKind::Method
                    } else if is_function {
                        OutlineKind::Function
                    } else {
                        OutlineKind::Constant
                    };
                    seen.insert(key, symbols.len());
                    symbols.push(haskell_sym(kind, shown, &node, source));
                }
            }
        }
        "data_type" => {
            named(OutlineKind::Enum, symbols);
            haskell_constructors(node, source, 0, symbols);
        }
        "newtype" => {
            named(OutlineKind::Struct, symbols);
            haskell_constructors(node, source, 0, symbols);
        }
        "data_instance" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                haskell_declaration(child, source, members, seen, symbols);
            }
        }
        "type_synomym" | "type_family" | "data_family" => named(OutlineKind::Interface, symbols),
        "class" | "instance" | "deriving_instance" | "type_instance" => {
            let kind = match node.kind() {
                "class" => OutlineKind::Trait,
                "type_instance" => OutlineKind::Interface,
                _ => OutlineKind::Impl,
            };
            if node.kind() == "class" {
                named(kind, symbols);
            } else if let Some(head) = haskell_head(node, source) {
                symbols.push(haskell_sym(kind, head, &node, source));
            }
            if let Some(body) = node.child_by_field_name("declarations") {
                haskell_declarations(body, source, true, symbols);
            }
        }
        "foreign_import" => {
            if let Some(name) = node
                .child_by_field_name("signature")
                .and_then(|signature| signature.child_by_field_name("name"))
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(haskell_sym(OutlineKind::Function, name, &node, source));
            }
        }
        "pattern_synonym" => {
            let synonym = node
                .named_child(0)
                .and_then(|inner| inner.child_by_field_name("synonym"))
                .filter(|synonym| synonym.kind() != "binding_list")
                .and_then(|synonym| haskell_binder(synonym, source));
            if let Some((key, shown)) = synonym {
                match seen.get(key).copied() {
                    Some(index) if index + 1 == symbols.len() => {
                        extend_symbol(&mut symbols[index], &node);
                    }
                    Some(_) => {}
                    None => {
                        seen.insert(key, symbols.len());
                        symbols.push(haskell_sym(OutlineKind::Constant, shown, &node, source));
                    }
                }
            }
        }
        _ => {}
    }
}

/// Constructors and record fields of a `data` or `newtype` declaration.
fn haskell_constructors(node: Node, source: &str, depth: usize, symbols: &mut Vec<FlatSymbol>) {
    if depth > 8 {
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "data_constructor" => {
                let name = child.child_by_field_name("constructor").and_then(|shape| {
                    shape
                        .child_by_field_name("name")
                        .or_else(|| shape.child_by_field_name("operator"))
                });
                if let Some(name) = name.and_then(|name| node_name(&name, source)) {
                    symbols.push(haskell_sym(OutlineKind::EnumVariant, name, &child, source));
                }
            }
            "gadt_constructor" => {
                if let Some(name) = child
                    .child_by_field_name("name")
                    .and_then(|name| node_name(&name, source))
                {
                    symbols.push(haskell_sym(OutlineKind::EnumVariant, name, &child, source));
                }
            }
            "field" => {
                let mut names = child.walk();
                for name in child.children_by_field_name("name", &mut names) {
                    if let Some(text) = node_name(&name, source) {
                        symbols.push(haskell_sym(OutlineKind::Field, text, &name, source));
                    }
                }
                continue;
            }
            "deriving" | "context" | "type_params" | "type_patterns" => continue,
            _ => {}
        }
        haskell_constructors(child, source, depth + 1, symbols);
    }
}

// =============================================================================
// OCaml (implementation and interface files)
// =============================================================================

fn extract_ocaml_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_ocaml_node);
    symbols
}

/// A value's name: an identifier other than `_`, or an operator in parentheses.
fn ocaml_value_name<'a>(node: Option<Node>, source: &'a str) -> Option<&'a str> {
    node.filter(|name| matches!(name.kind(), "value_name" | "parenthesized_operator"))
        .and_then(|name| node_name(&name, source))
        .filter(|name| *name != "_")
}

fn classify_ocaml_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let child_named = |kind: OutlineKind, name_kind: &str, symbols: &mut Vec<FlatSymbol>| {
        if let Some(name) = child_of_kind(node, name_kind).and_then(|name| node_name(&name, source))
        {
            symbols.push(flat_sym(kind, name, &node));
        }
    };
    let bindings =
        |kind: OutlineKind, binding_kind: &str, name_kind: &str, symbols: &mut Vec<FlatSymbol>| {
            push_bindings(node, &[binding_kind], symbols, |binding| {
                let name = child_of_kind(binding, name_kind)?;
                Some(flat_sym(kind, node_name(&name, source)?, &binding))
            });
        };
    match node.kind() {
        // Bodies are expressions: a `let … in` inside is local.
        "value_definition" => {
            push_bindings(node, &["let_binding"], symbols, |binding| {
                let name = ocaml_value_name(binding.child_by_field_name("pattern"), source)?;
                let is_function = child_of_kind(binding, "parameter").is_some()
                    || binding.child_by_field_name("body").is_some_and(|body| {
                        matches!(body.kind(), "fun_expression" | "function_expression")
                    });
                let kind = if is_function {
                    OutlineKind::Function
                } else {
                    OutlineKind::Constant
                };
                Some(flat_sym(kind, name, &binding))
            });
            Some(Vec::new())
        }
        "module_definition" => {
            bindings(
                OutlineKind::Module,
                "module_binding",
                "module_name",
                symbols,
            );
            None
        }
        "module_type_definition" => {
            child_named(OutlineKind::Interface, "module_type_name", symbols);
            None
        }
        "type_definition" => {
            push_bindings(node, &["type_binding"], symbols, |binding| {
                let name = binding.child_by_field_name("name")?;
                let kind = match binding.child_by_field_name("body").map(|body| body.kind()) {
                    Some("variant_declaration") => OutlineKind::Enum,
                    Some("record_declaration") => OutlineKind::Struct,
                    _ => OutlineKind::Interface,
                };
                Some(flat_sym(kind, node_name(&name, source)?, &binding))
            });
            None
        }
        "constructor_declaration" => {
            child_named(OutlineKind::EnumVariant, "constructor_name", symbols);
            None
        }
        "field_declaration" => {
            child_named(OutlineKind::Field, "field_name", symbols);
            Some(Vec::new())
        }
        "exception_definition" => {
            if let Some(name) = child_of_kind(node, "constructor_declaration")
                .and_then(|constructor| child_of_kind(constructor, "constructor_name"))
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::Class, name, &node));
            }
            Some(Vec::new())
        }
        "class_definition" => {
            bindings(OutlineKind::Class, "class_binding", "class_name", symbols);
            None
        }
        "class_type_definition" => {
            bindings(
                OutlineKind::Interface,
                "class_type_binding",
                "class_type_name",
                symbols,
            );
            None
        }
        "method_definition" | "method_specification" => {
            child_named(OutlineKind::Method, "method_name", symbols);
            Some(Vec::new())
        }
        "instance_variable_definition" | "instance_variable_specification" => {
            child_named(OutlineKind::Field, "instance_variable_name", symbols);
            Some(Vec::new())
        }
        "value_specification" | "external" => {
            let is_function = node.kind() == "external"
                || node
                    .child_by_field_name("type")
                    .is_some_and(|ty| ty.kind() == "function_type");
            let kind = if is_function {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            };
            let mut cursor = node.walk();
            let name = node
                .named_children(&mut cursor)
                .find_map(|child| ocaml_value_name(Some(child), source));
            if let Some(name) = name {
                symbols.push(flat_sym(kind, name, &node));
            }
            Some(Vec::new())
        }
        "let_binding" | "expression_item" | "class_initializer" => Some(Vec::new()),
        kind if kind.ends_with("_expression") && kind != "object_expression" => Some(Vec::new()),
        _ => None,
    }
}

// =============================================================================
// Standard ML
// =============================================================================

fn extract_sml_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, &classify_sml_node);
    symbols
}

fn classify_sml_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let bindings = |kind: OutlineKind, binding_kinds: &[&str], symbols: &mut Vec<FlatSymbol>| {
        push_bindings(node, binding_kinds, symbols, |binding| {
            let name = binding.child_by_field_name("name")?;
            Some(flat_sym(kind, node_name(&name, source)?, &binding))
        });
    };
    match node.kind() {
        "structure_strdec" | "structure_spec" => {
            bindings(OutlineKind::Module, &["strbind", "strdesc"], symbols);
            None
        }
        "functor_fctdec" => {
            bindings(OutlineKind::Module, &["fctbind"], symbols);
            None
        }
        "signature_sigdec" => {
            bindings(OutlineKind::Interface, &["sigbind"], symbols);
            None
        }
        "datatype_dec" | "datatype_spec" | "abstype_dec" => {
            bindings(OutlineKind::Enum, &["datbind", "datdesc"], symbols);
            None
        }
        // datatype t = datatype u
        "datarepl_dec" | "datarepl_spec" => {
            if let Some(name) = node
                .child_by_field_name("name")
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::Enum, name, &node));
            }
            Some(Vec::new())
        }
        "conbind" | "condesc" => {
            if let Some(name) = node
                .child_by_field_name("name")
                .and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::EnumVariant, name, &node));
            }
            Some(Vec::new())
        }
        "type_dec" | "type_spec" | "eqtype_spec" => {
            bindings(OutlineKind::Interface, &["typbind", "typedesc"], symbols);
            Some(Vec::new())
        }
        "exception_dec" | "exception_spec" => {
            bindings(OutlineKind::Class, &["exbind", "exdesc"], symbols);
            Some(Vec::new())
        }
        // One symbol per function, named by its first clause.
        "fun_dec" => {
            push_bindings(node, &["fvalbind"], symbols, |binding| {
                let name = child_of_kind(binding, "fmrule")?.child_by_field_name("name")?;
                Some(flat_sym(
                    OutlineKind::Function,
                    node_name(&name, source)?,
                    &binding,
                ))
            });
            Some(Vec::new())
        }
        "val_dec" => {
            push_bindings(node, &["valbind"], symbols, |binding| {
                // Tuple, record and wildcard patterns have no single name.
                let name = binding
                    .child_by_field_name("pat")
                    .filter(|pattern| pattern.kind() == "vid_pat")?;
                let is_function = binding
                    .child_by_field_name("def")
                    .is_some_and(|value| value.kind() == "fn_exp");
                let kind = if is_function {
                    OutlineKind::Function
                } else {
                    OutlineKind::Constant
                };
                Some(flat_sym(kind, node_name(&name, source)?, &binding))
            });
            Some(Vec::new())
        }
        "val_spec" => {
            push_bindings(node, &["valdesc"], symbols, |binding| {
                let name = binding.child_by_field_name("name")?;
                let is_function = binding
                    .child_by_field_name("ty")
                    .is_some_and(|ty| ty.kind() == "fn_ty");
                let kind = if is_function {
                    OutlineKind::Function
                } else {
                    OutlineKind::Constant
                };
                Some(flat_sym(kind, node_name(&name, source)?, &binding))
            });
            Some(Vec::new())
        }
        // `local … in … end` only exports the declarations after `in`.
        "local_dec" | "local_strdec" => {
            let mut cursor = node.walk();
            Some(node.children_by_field_name("body", &mut cursor).collect())
        }
        kind if kind.ends_with("_exp") => Some(Vec::new()),
        _ => None,
    }
}

// =============================================================================
// Erlang
// =============================================================================

fn extract_erlang_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    // The function the last symbol belongs to, as (name, arity).
    let mut last_function: Option<(&str, usize)> = None;
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        let field_name = |field: &str| {
            node.child_by_field_name(field)
                .and_then(|name| node_name(&name, source))
        };
        let function = match node.kind() {
            // Each clause of `f(0) -> …; f(N) -> ….` is its own form.
            "fun_decl" => node.child_by_field_name("clause").and_then(|clause| {
                let name = clause.child_by_field_name("name")?;
                let arity = clause
                    .child_by_field_name("args")
                    .map_or(0, |args| args.named_child_count());
                Some((node_name(&name, source)?, arity))
            }),
            _ => None,
        };
        match node.kind() {
            "fun_decl" => match (function, symbols.last_mut()) {
                (Some(_), Some(symbol)) if function == last_function => {
                    extend_symbol(symbol, &node);
                }
                (Some((name, _)), _) => {
                    symbols.push(flat_sym(OutlineKind::Function, name, &node));
                }
                _ => {}
            },
            "module_attribute" => {
                if let Some(name) = field_name("name") {
                    symbols.push(flat_sym(OutlineKind::Module, name, &node));
                }
            }
            "record_decl" => {
                if let Some(name) = field_name("name") {
                    symbols.push(flat_sym(OutlineKind::Struct, name, &node));
                }
                let mut fields = node.walk();
                for field in node.children_by_field_name("fields", &mut fields) {
                    if let Some(name) = field
                        .child_by_field_name("name")
                        .and_then(|name| node_name(&name, source))
                    {
                        symbols.push(flat_sym(OutlineKind::Field, name, &field));
                    }
                }
            }
            "pp_define" => {
                if let Some(lhs) = node.child_by_field_name("lhs") {
                    let kind = if lhs.child_by_field_name("args").is_some() {
                        OutlineKind::Function
                    } else {
                        OutlineKind::Constant
                    };
                    if let Some(name) = lhs
                        .child_by_field_name("name")
                        .and_then(|name| node_name(&name, source))
                    {
                        symbols.push(flat_sym(kind, name, &node));
                    }
                }
            }
            "type_alias" | "opaque" | "nominal" => {
                if let Some(name) = node
                    .child_by_field_name("name")
                    .and_then(|name| name.child_by_field_name("name"))
                    .and_then(|name| node_name(&name, source))
                {
                    symbols.push(flat_sym(OutlineKind::Interface, name, &node));
                }
            }
            "callback" => {
                if let Some(name) = field_name("fun") {
                    symbols.push(flat_sym(OutlineKind::Method, name, &node));
                }
            }
            _ => {}
        }
        last_function = function;
    }
    symbols
}

// =============================================================================
// Roc
// =============================================================================

fn extract_roc_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    // Values with a body, and the annotations that stand alone.
    let mut defined: HashSet<&str> = HashSet::new();
    let mut annotated: Vec<(&str, Node)> = Vec::new();
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        // The grammar does not track indentation, so definitions local to a
        // function body surface as siblings of the top-level ones.
        if node.start_position().column != 0 {
            continue;
        }
        match node.kind() {
            "value_declaration" => {
                let name = child_of_kind(node, "decl_left")
                    .and_then(|left| child_of_kind(left, "identifier_pattern"))
                    .and_then(|name| node_name(&name, source))
                    .filter(|name| *name != "_");
                if let Some(name) = name {
                    let is_function = node
                        .child_by_field_name("body")
                        .and_then(|body| body.named_child(0))
                        .is_some_and(|value| value.kind() == "anon_fun_expr");
                    let kind = if is_function {
                        OutlineKind::Function
                    } else {
                        OutlineKind::Constant
                    };
                    defined.insert(name);
                    symbols.push(flat_sym(kind, name, &node));
                }
            }
            "annotation_type_def" => {
                if let Some(name) = child_of_kind(node, "annotation_pre_colon")
                    .and_then(|name| node_name(&name, source))
                {
                    annotated.push((name, node));
                }
            }
            "alias_type_def" | "nominal_type_def" | "opaque_type_def" => {
                roc_type(node, source, &mut symbols);
            }
            _ => {}
        }
    }
    // An annotation directly above its definition is part of that node; one
    // that stands alone is listed unless the name is defined elsewhere.
    for (name, node) in annotated {
        if defined.insert(name) {
            let kind = if child_of_kind(node, "function_type").is_some() {
                OutlineKind::Function
            } else {
                OutlineKind::Constant
            };
            symbols.push(flat_sym(kind, name, &node));
        }
    }
    symbols
}

fn roc_type(node: Node, source: &str, symbols: &mut Vec<FlatSymbol>) {
    let Some(name) = child_of_kind(node, "apply_type")
        .and_then(|head| child_of_kind(head, "concrete_type"))
        .and_then(|name| node_name(&name, source))
    else {
        return;
    };
    let record = child_of_kind(node, "record_type");
    let tags = child_of_kind(node, "tags_type");
    let kind = match (record, tags) {
        (Some(_), _) => OutlineKind::Struct,
        (_, Some(_)) => OutlineKind::Enum,
        _ => OutlineKind::Interface,
    };
    symbols.push(flat_sym(kind, name, &node));
    if let Some(record) = record {
        let mut cursor = record.walk();
        for field in record
            .named_children(&mut cursor)
            .filter(|field| field.kind() == "record_field_type")
        {
            if let Some(name) =
                child_of_kind(field, "field_name").and_then(|name| node_name(&name, source))
            {
                symbols.push(flat_sym(OutlineKind::Field, name, &field));
            }
        }
    } else if let Some(tags) = tags {
        let mut cursor = tags.walk();
        for tag in tags
            .named_children(&mut cursor)
            .filter(|tag| tag.kind() == "tag_type")
        {
            // `Pair(a, b)` is named by the tag alone.
            let name = node_name(&tag, source)
                .and_then(|text| {
                    text.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                })
                .filter(|name| !name.is_empty());
            if let Some(name) = name {
                symbols.push(flat_sym(OutlineKind::EnumVariant, name, &tag));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::outline::extract::tests::outline_text;
    use crate::syntax::LanguageId;

    fn assert_outline(language: LanguageId, source: &str, expected: &str) {
        let actual = outline_text(language, source);
        assert_eq!(actual, expected, "\n{actual}");
    }

    /// Every prefix of a source is a file someone is in the middle of typing.
    #[test]
    fn unfinished_sources_do_not_panic() {
        let sources = [
            (LanguageId::Scheme, "(define (f x) 'y)\n(define-record-type p (mk x) p? (x px))\n"),
            (LanguageId::CommonLisp, "(defun f (x) x)\n(defclass c () ((s :initarg :s)))\n(defstruct (p) x)\n"),
            (LanguageId::Clojure, "(defn f [x] x)\n(defmethod area :circle [c] 1)\n(defprotocol P (f [a]))\n"),
            (LanguageId::Janet, "(defn f [x] x)\n(def- y 1)\n(when x (def z 1))\n"),
            (LanguageId::Fennel, "(fn f [x] x)\n(local y 1)\n(macros {:m (fn [] 1)})\n"),
            (LanguageId::Haskell, "module M where\ndata T = A | B { f :: Int }\nclass C a where\n  op, é :: a\nf :: Int\nf = 1\n"),
            (LanguageId::Ocaml, "module M = struct\n  let f x = x\nend\ntype t = A | B of int\nand u = { é : int }\n"),
            (LanguageId::OcamlInterface, "module M : sig\n  val f : int\nend\ntype t = { a : int }\n"),
            (LanguageId::StandardMl, "structure S = struct\n  fun f x = x\n  val y = 1\nend\ndatatype t = A | B\n"),
            (LanguageId::Erlang, "-module(m).\n-record(r, {a}).\n-type t() :: ok.\nf(0) -> 0;\nf(N) -> N.\n"),
            (LanguageId::Roc, "Point : { x : I64 }\nColor := [Red]\nadd : I64 -> I64\nadd = |a| a\n"),
        ];
        for (language, source) in sources {
            for (end, _) in source.char_indices() {
                outline_text(language, &source[..end]);
            }
        }
    }

    #[test]
    fn scheme_outline() {
        assert_outline(
            LanguageId::Scheme,
            r#"(define-library (geometry shapes)
  (export area)
  (begin
    (define pi 3.14159)
    (define (area r) (* pi r r))))

(define-record-type point
  (make-point x y)
  point?
  (x point-x)
  (y point-y set-point-y!))

(define-syntax swap!
  (syntax-rules () ((_ a b) (let ((tmp a)) (set! a b) (set! b tmp)))))

(define ((adder n) m) (+ n m))
(define square (lambda (x) (* x x)))
(define-values (q r) (floor/ 7 2))

(define (outer)
  (define inner 1)
  inner)

'(define quoted 1)
`(define quasi ,pi)
(quote (define also-quoted 1))
#;(define commented 1)
(display (area 2))
"#,
            "\
Module (define-library (geometry shapes)
  Constant (define pi
  Function (define (area
Struct (define-record-type point
  Field (x
  Field (y
Function (define-syntax swap!
Function (define ((adder
Function (define square
Function (define (outer
",
        );
    }

    #[test]
    fn common_lisp_outline() {
        assert_outline(
            LanguageId::CommonLisp,
            r#"(defpackage :shapes
  (:use :cl)
  (:export #:area))
(in-package :shapes)

(defconstant +pi+ 3.14159)
(defvar *count* 0)
(defparameter *scale* 1.0 "Scale factor.")

(defstruct point x (y 0))

(defclass circle (shape)
  ((radius :initarg :radius :accessor radius)
   center))

(defgeneric area (shape))
(defmethod area ((c circle))
  (* +pi+ (radius c) (radius c)))
(defun (setf scale) (value) (setf *scale* value))

(defmacro with-scale ((s) &body body)
  `(let ((*scale* ,s)) ,@body))

(deftype radius () '(real 0))
(define-condition bad-shape (error) ((why :initarg :why)))

(eval-when (:compile-toplevel :load-toplevel)
  (defun helper () (defvar *local* 1)))

(let ((counter 0))
  (defun next () (incf counter)))

'(defun quoted () 1)
`(defvar quasi ,x)
(quote (defvar also-quoted 1))
(print (lambda (x) x))
"#,
            "\
Module (defpackage :shapes
Constant (defconstant +pi+
Property (defvar *count*
Property (defparameter *scale*
Struct (defstruct point
  Field x
  Field (y
Class (defclass circle
  Field (radius
  Field center
Function (defgeneric area
Method (defmethod area
Function (defun (setf scale)
Function (defmacro with-scale
Interface (deftype radius
Class (define-condition bad-shape
  Field (why
Function (defun helper
Function (defun next
",
        );
    }

    #[test]
    fn clojure_outline() {
        assert_outline(
            LanguageId::Clojure,
            r#"(ns shapes.core
  (:require [clojure.string :as str]))

(def ^:const pi 3.14159)
(defonce state (atom {}))
(def square #(* % %))

(defn area
  "Area of a circle."
  [r]
  (* pi r r))

(defn- helper [x]
  (def nested 1)
  (let [f (fn inner [] x)] (f)))

(defmacro unless [c & body] `(if ~c nil (do ~@body)))

(defprotocol Shape
  (area-of [this])
  (scale [this k] "Scale by k."))

(defrecord Circle [r]
  Shape
  (area-of [_] (area r))
  (scale [_ k] (->Circle (* k r))))

(defmulti describe :kind)
(defmethod describe :circle [c] "circle")
(defmethod describe :default [_] "shape")

(deftest area-test (is (= 0.0 (area 0))))
(s/def ::radius number?)

#?(:clj (def platform :jvm)
   :cljs (def platform :js))

(comment (def scratch 1))
'(def quoted 1)
#_(def discarded 1)
(println (area 2))
"#,
            "\
Module (ns shapes.core
Constant (def ^:const pi
Constant (defonce state
Function (def square
Function (defn area
Function (defn- helper
Function (defmacro unless
Interface (defprotocol Shape
  Method (area-of
  Method (scale
Struct (defrecord Circle
  Method (area-of
  Method (scale
Function (defmulti describe
Method (defmethod describe :circle
Method (defmethod describe :default
Function (deftest area-test
Constant (s/def ::radius
Constant (def platform
Constant (def platform
",
        );
    }

    #[test]
    fn janet_outline() {
        assert_outline(
            LanguageId::Janet,
            r#"(def pi 3.14159)
(def- secret 42)
(var counter 0)
(var- hidden 1)

(defn area
  "Area of a circle."
  [r]
  (* pi r r))

(defn- helper [x]
  (def local 1)
  (+ x local))

(defmacro unless2 [c & body] ~(if ,c nil (do ,;body)))
(varfn later [x] x)
(def square (fn [x] (* x x)))
(def [a b] [1 2])

(when (dyn :debug)
  (defn debug-dump [] (print counter)))

'(def quoted 1)
~(def quasi 1)
(defn main [& args]
  (print (area 2)))
"#,
            "\
Constant (def pi
Constant (def- secret
Property (var counter
Property (var- hidden
Function (defn area
Function (defn- helper
Function (defmacro unless2
Function (varfn later
Function (def square
Function (defn debug-dump
Function (defn main
",
        );
    }

    #[test]
    fn fennel_outline() {
        assert_outline(
            LanguageId::Fennel,
            r#"(local M {})
(local pi 3.14159)
(var counter 0)
(global VERSION "1.0")
(local {: insert} table)

(fn area [r]
  (local squared (* r r))
  (* pi squared))

(fn M.scale [shape k]
  (fn inner [] k)
  (* shape (inner)))

(lambda checked [x] x)
(macro unless [c ...] `(if ,c nil (do ,...)))
(local square (fn [x] (* x x)))

(macros {:twice (fn [x] `(do ,x ,x))})

(when debug
  (global leaked 1))

'(local quoted 1)
(print (area 2))
M
"#,
            "\
Constant (local M
Constant (local pi
Property (var counter
Constant (global VERSION
Function (fn area
Function (fn M.scale
Function (lambda checked
Function (macro unless
Function (local square
Function :twice
",
        );
    }

    #[test]
    fn haskell_outline() {
        assert_outline(
            LanguageId::Haskell,
            r#"{-# LANGUAGE GADTs #-}
module Shapes.Core (area, Shape(..)) where

import Data.List (sort)

data Shape
  = Circle Double
  | Rect { width :: Double, height :: Double }
  | Shape :+: Shape

data Expr a where
  Lit :: Int -> Expr Int
  IsZero :: Expr Int -> Expr Bool

newtype Radius = Radius { unRadius :: Double }

type Name = String

type family Elem c where
  Elem [a] = a

class Show a => HasArea a where
  area :: a -> Double
  perimeter, diameter :: a -> Double
  describe :: a -> String
  describe x = show x

instance HasArea Shape where
  area (Circle r) = pi * r * r
  area (Rect w h) = w * h
  perimeter = const 0

instance Show a => Show (Expr a) where
  show _ = "expr"

deriving instance Eq Radius

scale :: Double -> Shape -> Shape
scale k (Circle r) = Circle (k * r)
scale k s = go s
  where
    go x = x
    unused = 1

origin = (0, 0)

lo, hi :: Int
lo = 0
hi = 10

(<+>) :: Shape -> Shape -> Shape
a <+> b = a :+: b
infixl 6 <+>

x `plus` y = x + y

(left, right) = (1, 2)

foreign import ccall "math.h sin" c_sin :: Double -> Double

noSignature 0 = 1
noSignature n = n
"#,
            "\
Module module Shapes.Core
Enum data Shape
  EnumVariant Circle
  EnumVariant Rect
    Field width
    Field height
  EnumVariant Shape :+:
Enum data Expr
  EnumVariant Lit
  EnumVariant IsZero
Struct newtype Radius
  Field unRadius
Interface type Name
Interface type family Elem
Trait class Show a => HasArea
  Method area
  Method perimeter
  Method diameter
  Method describe
Impl instance HasArea Shape
  Method area
  Method perimeter
Impl instance Show a => Show (Expr a)
  Method show
Impl deriving instance Eq Radius
Function scale
Constant origin
Constant lo
Constant hi
Function (<+>)
Function x `plus`
Function foreign import ccall \"math.h sin\" c_sin
Function noSignature
",
        );
    }

    #[test]
    fn ocaml_outline() {
        assert_outline(
            LanguageId::Ocaml,
            r#"open Printf

module Geometry = struct
  type point = { x : float; mutable y : float }

  let origin = { x = 0.; y = 0. }

  module Inner = struct
    let depth = 2
  end
end

type shape =
  | Circle of float
  | Rect of float * float

and 'a tree = Leaf | Node of 'a tree * 'a * 'a tree

type id = int

exception Bad_shape of string

let pi = 3.14159

let rec area = function
  | Circle r -> pi *. r *. r
  | Rect (w, h) -> w *. h

and scale k s =
  let helper x = x *. k in
  let unused = 1 in
  ignore unused;
  match s with Circle r -> Circle (helper r) | s -> s

let ( +! ) a b = a + b
let (first, second) = (1, 2)
let () = printf "%f\n" (area (Circle 1.))
let _ = 1

external sin : float -> float = "caml_sin"

class counter = object (self)
  val mutable count = 0
  method incr = count <- count + 1
  method private reset = count <- 0
end

class type printable = object
  method print : unit
end

module type SHAPE = sig
  type t
  val area : t -> float
  val name : string
end

module Make (S : SHAPE) = struct
  let total xs = List.fold_left (fun acc x -> acc +. S.area x) 0. xs
end
"#,
            "\
Module module Geometry
  Struct type point
    Field x
    Field mutable y
  Constant let origin
  Module module Inner
    Constant let depth
Enum type shape
  EnumVariant Circle
  EnumVariant Rect
Enum and 'a tree
  EnumVariant Leaf
  EnumVariant Node
Interface type id
Class exception Bad_shape
Constant let pi
Function let rec area
Function and scale
Function let ( +! )
Function external sin
Class class counter
  Field val mutable count
  Method method incr
  Method method private reset
Interface class type printable
  Method method print
Interface module type SHAPE
  Interface type t
  Function val area
  Constant val name
Module module Make
  Function let total
",
        );
    }

    #[test]
    fn ocaml_interface_outline() {
        assert_outline(
            LanguageId::OcamlInterface,
            r#"(** Shapes. *)

type t
type point = { x : float; y : float }
type shape = Circle of float | Rect of float * float

exception Bad_shape of string

val pi : float
val area : shape -> float
val ( +! ) : int -> int -> int

external sin : float -> float = "caml_sin"

module Geometry : sig
  type vector
  val origin : point
  val add : vector -> vector -> vector
end

module type SHAPE = sig
  type t
  val area : t -> float
end

module Make (S : SHAPE) : sig
  val total : S.t list -> float
end

class counter : object
  val mutable count : int
  method incr : unit
end

class type printable = object
  method print : unit
end
"#,
            "\
Interface type t
Struct type point
  Field x
  Field y
Enum type shape
  EnumVariant Circle
  EnumVariant Rect
Class exception Bad_shape
Constant val pi
Function val area
Function val ( +! )
Function external sin
Module module Geometry
  Interface type vector
  Constant val origin
  Function val add
Interface module type SHAPE
  Interface type t
  Function val area
Module module Make
  Function val total
Class class counter
  Field val mutable count
  Method method incr
Interface class type printable
  Method method print
",
        );
    }

    #[test]
    fn standard_ml_outline() {
        assert_outline(
            LanguageId::StandardMl,
            r#"signature SHAPE = sig
  type t
  eqtype id
  datatype kind = Round | Square
  exception Bad of string
  val pi : real
  val area : t -> real
  structure Util : sig val twice : real -> real end
end

structure Circle :> SHAPE = struct
  type t = real
  type id = int
  datatype kind = Round | Square
  exception Bad of string
  val pi = 3.14159
  fun area r = pi * r * r
  structure Util = struct fun twice x = 2.0 * x end
end

functor MakeSet (S : SHAPE) = struct
  val empty = []
end

datatype 'a tree = Leaf | Node of 'a tree * 'a * 'a tree
and forest = Forest of int tree list

type name = string

exception Empty

fun depth Leaf = 0
  | depth (Node (l, _, r)) = 1 + Int.max (depth l, depth r)
and size t =
  let
    val unused = 1
    fun helper x = x
  in
    helper 0
  end

val limit = 10
val (first, second) = (1, 2)
val rec loop = fn x => loop x
val _ = print "done\n"

local
  val hidden = 1
in
  val shown = hidden + 1
end
"#,
            "\
Interface signature SHAPE
  Interface type t
  Interface eqtype id
  Enum datatype kind
    EnumVariant Round
    EnumVariant Square
  Class exception Bad
  Constant val pi
  Function val area
  Module structure Util
    Function val twice
Module structure Circle
  Interface type t
  Interface type id
  Enum datatype kind
    EnumVariant Round
    EnumVariant Square
  Class exception Bad
  Constant val pi
  Function fun area
  Module structure Util
    Function fun twice
Module functor MakeSet
  Constant val empty
Enum datatype 'a tree
  EnumVariant Leaf
  EnumVariant Node
Enum and forest
  EnumVariant Forest
Interface type name
Class exception Empty
Function fun depth
Function and size
Constant val limit
Function val rec loop
Constant val shown
",
        );
    }

    #[test]
    fn erlang_outline() {
        assert_outline(
            LanguageId::Erlang,
            r#"-module(shapes).
-behaviour(gen_server).
-export([area/1, scale/2]).
-include("shapes.hrl").

-define(PI, 3.14159).
-define(SQUARE(X), (X) * (X)).

-record(circle, {radius = 0 :: number(), label}).

-type shape() :: #circle{} | {rect, number(), number()}.
-opaque handle() :: reference().
-callback describe(shape()) -> string().

-spec area(shape()) -> number().
area(#circle{radius = R}) ->
    ?PI * ?SQUARE(R);
area({rect, W, H}) ->
    W * H.

scale(K, #circle{radius = R} = C) ->
    Double = fun(X) -> X * K end,
    C#circle{radius = Double(R)}.

scale(S) -> scale(2, S).

-ifdef(TEST).
area_test() -> 0 = area({rect, 0, 1}).
-endif.
"#,
            "\
Module -module(shapes
Constant -define(PI
Function -define(SQUARE
Struct -record(circle
  Field radius
  Field label
Interface -type shape
Interface -opaque handle
Method -callback describe
Function area
Function scale
Function scale
Function area_test
",
        );
    }

    #[test]
    fn roc_outline() {
        assert_outline(
            LanguageId::Roc,
            r#"app [main!] { pf: platform "https://example.com/platform.tar.br" }

import pf.Stdout

Point : { x : I64, y : I64 }

Color := [Red, Green, Blue]

Id := U64

origin : Point
origin = { x: 0, y: 0 }

add : I64, I64 -> I64
add = |a, b| a + b

double = |n|
    two = 2
    n * two

limit = 10

expect add(1, 2) == 3

main! = |_args|
    Stdout.line!("hi")
"#,
            "\
Struct Point
  Field x
  Field y
Enum Color
  EnumVariant Red
  EnumVariant Green
  EnumVariant Blue
Interface Id
Constant origin
Function add
Function double
Constant limit
Function main!
",
        );
    }
}
