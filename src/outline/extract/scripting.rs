//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use std::collections::HashSet;

use super::*;

flat_outline!(BASH_OUTLINE, BASH_OUTLINE_IMPL, extract_bash_symbols);
flat_outline!(FISH_OUTLINE, FISH_OUTLINE_IMPL, extract_fish_symbols);
flat_outline!(
    NUSHELL_OUTLINE,
    NUSHELL_OUTLINE_IMPL,
    extract_nushell_symbols
);
flat_outline!(TCL_OUTLINE, TCL_OUTLINE_IMPL, extract_tcl_symbols);
flat_outline!(AWK_OUTLINE, AWK_OUTLINE_IMPL, extract_awk_symbols);
flat_outline!(JUST_OUTLINE, JUST_OUTLINE_IMPL, extract_just_symbols);
flat_outline!(MAKE_OUTLINE, MAKE_OUTLINE_IMPL, extract_make_symbols);
flat_outline!(CMAKE_OUTLINE, CMAKE_OUTLINE_IMPL, extract_cmake_symbols);
flat_outline!(SQL_OUTLINE, SQL_OUTLINE_IMPL, extract_sql_symbols);
flat_outline!(
    ASSEMBLY_OUTLINE,
    ASSEMBLY_OUTLINE_IMPL,
    extract_assembly_symbols
);
flat_outline!(FORTH_OUTLINE, FORTH_OUTLINE_IMPL, extract_forth_symbols);
flat_outline!(NIX_OUTLINE, NIX_OUTLINE_IMPL, extract_nix_symbols);
flat_outline!(DHALL_OUTLINE, DHALL_OUTLINE_IMPL, extract_dhall_symbols);
flat_outline!(JULIA_OUTLINE, JULIA_OUTLINE_IMPL, extract_julia_symbols);

// =============================================================================
// Shared helpers
// =============================================================================

/// The node's source text, or `""` when it cannot be sliced.
fn text<'a>(node: Node, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or("")
}

/// Non-empty text of the child in `field`.
fn field_text<'a>(node: Node, field: &str, source: &'a str) -> Option<&'a str> {
    let name = text(node.child_by_field_name(field)?, source);
    (!name.is_empty()).then_some(name)
}

fn first_child_of_kind<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let found = node
        .children(&mut cursor)
        .find(|child| child.kind() == kind);
    found
}

fn has_parent_of_kind(node: Node, kind: &str) -> bool {
    node.parent().is_some_and(|parent| parent.kind() == kind)
}

/// A symbol that starts where `start` starts and ends where `end` ends, for
/// declarations that are not one node (`variable x` in Forth) and for
/// commands declaring several names (`export A=1 B=2`), where each name
/// needs a range of its own so the names do not nest in one another.
fn spanned_sym(kind: OutlineKind, name: &str, start: &Node, end: &Node) -> FlatSymbol {
    let mut symbol = flat_sym(kind, name, start);
    let end_position = end.end_position();
    symbol.end_byte = end.end_byte().max(symbol.start_byte);
    symbol.range.end_line = end_position.row;
    symbol.range.end_col = end_position.column;
    symbol
}

/// Scripts assign the same variable many times; the outline lists the first.
fn keep_first_definition(symbols: &mut Vec<FlatSymbol>, kind: OutlineKind) {
    let mut seen = HashSet::new();
    symbols.retain(|symbol| symbol.kind != kind || seen.insert(symbol.name.clone()));
}

fn collect<'tree>(
    root: Node<'tree>,
    source: &str,
    classify: &impl Fn(Node<'tree>, &str, &mut Vec<FlatSymbol>) -> Option<Vec<Node<'tree>>>,
) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    walk_and_collect(root, source, &mut symbols, classify);
    symbols
}

// =============================================================================
// Bash: functions, top-level variables and aliases
// =============================================================================

fn extract_bash_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = collect(root, source, &classify_bash_node);
    keep_first_definition(&mut symbols, OutlineKind::Constant);
    symbols
}

fn classify_bash_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "function_definition" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "variable_assignment" if has_parent_of_kind(node, "program") => {
            if let Some(name) = bash_variable_name(node, source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
        }
        // `export A=1 B=2`, `readonly X=1`, `declare -A MAP`
        "declaration_command" if has_parent_of_kind(node, "program") => {
            let keyword = node.child(0).map_or("", |keyword| keyword.kind());
            if keyword == "local" {
                return None;
            }
            let mut first = true;
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                let name = match child.kind() {
                    "variable_assignment" => bash_variable_name(child, source),
                    // A bare `export PATH` re-exports; it declares nothing.
                    "variable_name" if keyword != "export" => Some(text(child, source)),
                    _ => None,
                };
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    let start = if first { &node } else { &child };
                    symbols.push(spanned_sym(OutlineKind::Constant, name, start, &child));
                    first = false;
                }
            }
        }
        "command"
            if has_parent_of_kind(node, "program")
                && field_text(node, "name", source) == Some("alias") =>
        {
            let mut first = true;
            let mut cursor = node.walk();
            for argument in node.children_by_field_name("argument", &mut cursor) {
                let Some((name, _)) = text(argument, source).split_once('=') else {
                    continue;
                };
                if name.is_empty() || name.starts_with('-') {
                    continue;
                }
                let start = if first { &node } else { &argument };
                symbols.push(spanned_sym(OutlineKind::Function, name, start, &argument));
                first = false;
            }
        }
        _ => {}
    }
    None
}

/// The assigned variable; `None` for element assignments (`arr[0]=1`).
fn bash_variable_name<'a>(assignment: Node, source: &'a str) -> Option<&'a str> {
    let name = assignment.child_by_field_name("name")?;
    (name.kind() == "variable_name").then(|| text(name, source))
}

// =============================================================================
// Fish: functions, top-level `set`, `alias` and `abbr`
// =============================================================================

fn extract_fish_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = collect(root, source, &classify_fish_node);
    keep_first_definition(&mut symbols, OutlineKind::Constant);
    symbols
}

fn classify_fish_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "function_definition" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "command" if has_parent_of_kind(node, "program") => {
            let kind = match field_text(node, "name", source) {
                Some("set") => OutlineKind::Constant,
                Some("alias" | "abbr") => OutlineKind::Function,
                _ => return None,
            };
            if let Some(name) = fish_declared_name(node, source) {
                symbols.push(flat_sym(kind, name, &node));
            }
        }
        _ => {}
    }
    None
}

/// The name a `set`/`alias`/`abbr` command defines: its first operand, unless
/// the flags make the command a query, a listing or an erase.
fn fish_declared_name<'a>(command: Node, source: &'a str) -> Option<&'a str> {
    let is_abbr = field_text(command, "name", source) == Some("abbr");
    // Short flags that do something other than define a name.
    let other_modes: &[char] = if is_abbr {
        &['e', 'q', 's', 'l']
    } else {
        &['e', 'q', 'S', 'n']
    };
    let mut skip_value = false;
    let mut cursor = command.walk();
    for argument in command.children_by_field_name("argument", &mut cursor) {
        let word = text(argument, source);
        if std::mem::take(&mut skip_value) {
            continue;
        }
        if let Some(long) = word.strip_prefix("--") {
            match long {
                "erase" | "query" | "show" | "names" | "list" | "rename" => return None,
                "position" | "regex" | "function" => skip_value = is_abbr,
                _ => {}
            }
        } else if let Some(short) = word.strip_prefix('-') {
            if short.contains(other_modes) {
                return None;
            }
            // `abbr -p anywhere`, `-r REGEX`, `-f FUNCTION` take a value.
            skip_value = is_abbr && short.ends_with(['p', 'r', 'f']);
        } else {
            if argument.kind() != "word" {
                return None;
            }
            // `alias l=ls`
            let name = word.split('=').next().unwrap_or(word);
            return (!name.is_empty() && !name.contains('[')).then_some(name);
        }
    }
    None
}

// =============================================================================
// Nushell: commands, externs, aliases, modules and constants
// =============================================================================

fn extract_nushell_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_nushell_node)
}

fn classify_nushell_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let kind = match node.kind() {
        "decl_def" | "decl_extern" | "decl_alias" => OutlineKind::Function,
        "decl_module" => OutlineKind::Module,
        "stmt_const" => {
            // Constants inside a command body are locals.
            let mut ancestor = node.parent();
            while let Some(parent) = ancestor {
                if parent.kind() == "decl_def" {
                    return None;
                }
                ancestor = parent.parent();
            }
            if let Some(name) = field_text(node, "var_name", source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
            return None;
        }
        _ => return None,
    };
    let name = field_text(node, "unquoted_name", source)
        .or_else(|| field_text(node, "quoted_name", source));
    if let Some(name) = name {
        symbols.push(flat_sym(kind, name, &node));
    }
    None
}

// =============================================================================
// Tcl: procs, namespaces, TclOO classes and their methods
// =============================================================================

fn extract_tcl_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_tcl_node)
}

fn classify_tcl_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "procedure" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        // `namespace eval name { ... }`
        "namespace" => {
            let words = first_child_of_kind(node, "word_list")?;
            if words.named_child(0).map(|word| text(word, source)) == Some("eval") {
                if let Some(name) = tcl_word(words.named_child(1), source) {
                    symbols.push(flat_sym(OutlineKind::Namespace, name, &node));
                }
            }
        }
        "command" => {
            let command = node.child_by_field_name("name")?;
            let arguments = node.child_by_field_name("arguments");
            let argument = |index: usize| tcl_word(arguments?.named_child(index), source);
            match text(command, source) {
                "oo::class" | "::oo::class" if argument(0) == Some("create") => {
                    if let Some(name) = argument(1) {
                        symbols.push(flat_sym(OutlineKind::Class, name, &node));
                    }
                }
                "method" if tcl_in_class_body(node, source) => {
                    if let Some(name) = argument(0) {
                        symbols.push(flat_sym(OutlineKind::Method, name, &node));
                    }
                }
                name @ ("constructor" | "destructor") if tcl_in_class_body(node, source) => {
                    symbols.push(flat_sym(OutlineKind::Method, name, &node));
                }
                "variable"
                    if tcl_enclosing_command(node)
                        .is_some_and(|parent| parent.kind() == "namespace") =>
                {
                    if let Some(name) = argument(0) {
                        symbols.push(flat_sym(OutlineKind::Property, name, &node));
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    None
}

fn tcl_word<'a>(word: Option<Node>, source: &'a str) -> Option<&'a str> {
    let word = word.filter(|word| word.kind() == "simple_word")?;
    let name = text(word, source);
    (!name.is_empty()).then_some(name)
}

/// The command whose braced body directly contains `node`.
fn tcl_enclosing_command(node: Node) -> Option<Node> {
    let body = node.parent().filter(|body| body.kind() == "braced_word")?;
    body.parent()
        .filter(|words| words.kind() == "word_list")?
        .parent()
}

fn tcl_in_class_body(node: Node, source: &str) -> bool {
    tcl_enclosing_command(node)
        .filter(|parent| parent.kind() == "command")
        .and_then(|parent| parent.child_by_field_name("name"))
        .is_some_and(|name| {
            matches!(
                text(name, source).trim_start_matches("::"),
                "oo::class" | "oo::define" | "oo::objdefine"
            )
        })
}

// =============================================================================
// Awk: functions and pattern rules
// =============================================================================

fn extract_awk_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_awk_node)
}

fn classify_awk_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "func_def" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        // `BEGIN { }`, `/re/ { }`, `$1 > 2 { }`; a bare `{ }` has no text
        // to show and is left out.
        "rule" => {
            let pattern = first_child_of_kind(node, "pattern")?;
            let name = text(pattern, source).lines().next().unwrap_or("").trim();
            if !name.is_empty() {
                symbols.push(flat_sym(OutlineKind::Section, name, &node));
            }
        }
        _ => {}
    }
    None
}

// =============================================================================
// Just: recipes, aliases, assignments and modules
// =============================================================================

fn extract_just_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_just_node)
}

fn classify_just_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "recipe" => {
            let header = first_child_of_kind(node, "recipe_header")?;
            if let Some(name) = field_text(header, "name", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "assignment" => {
            if let Some(name) = field_text(node, "left", source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
        }
        // `export x := "1"`: one symbol, labelled from `export`.
        "export" => {
            let assignment = first_child_of_kind(node, "assignment")?;
            if let Some(name) = field_text(assignment, "left", source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
            return Some(Vec::new());
        }
        "alias" => {
            if let Some(name) = field_text(node, "left", source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "module" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Module, name, &node));
            }
        }
        _ => {}
    }
    None
}

// =============================================================================
// Make: rules by target, variables and `define` blocks
// =============================================================================

fn extract_make_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = collect(root, source, &classify_make_node);
    keep_first_definition(&mut symbols, OutlineKind::Constant);
    symbols
}

fn classify_make_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "rule" => {
            let targets = first_child_of_kind(node, "targets")?;
            let name = text(targets, source).trim();
            if !name.is_empty() && !is_special_make_target(name) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        // Target-specific variables (`target: VAR = 1`) are not definitions
        // of their own.
        "variable_assignment" if node.child_by_field_name("target_or_pattern").is_none() => {
            if let Some(name) = field_text(node, "name", source) {
                // `export X = 1`, `override X = 1`: label from the directive.
                let declaration = node
                    .parent()
                    .filter(|parent| {
                        matches!(parent.kind(), "export_directive" | "override_directive")
                    })
                    .unwrap_or(node);
                symbols.push(flat_sym(OutlineKind::Constant, name, &declaration));
            }
        }
        "define_directive" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Constant, name, &node));
            }
        }
        _ => {}
    }
    None
}

/// `.PHONY`, `.SUFFIXES`, `.DEFAULT_GOAL` and the like configure make.
fn is_special_make_target(target: &str) -> bool {
    target.strip_prefix('.').is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
    })
}

// =============================================================================
// CMake: functions, macros, project, targets, tests and options
// =============================================================================

fn extract_cmake_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_cmake_node)
}

fn classify_cmake_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        // `function(name args...)` ... `endfunction()`
        "function_def" | "macro_def" => {
            if let Some(name) = node
                .named_child(0)
                .and_then(|command| cmake_argument(command, 0, source))
            {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "normal_command" => {
            let command = text(first_child_of_kind(node, "identifier")?, source);
            const DECLARING: &[(&str, OutlineKind)] = &[
                ("project", OutlineKind::Module),
                ("add_executable", OutlineKind::Class),
                ("add_library", OutlineKind::Class),
                ("add_custom_target", OutlineKind::Class),
                ("add_test", OutlineKind::Function),
                ("option", OutlineKind::Constant),
            ];
            let (_, kind) = DECLARING
                .iter()
                .find(|(declaring, _)| command.eq_ignore_ascii_case(declaring))?;
            // `add_test(NAME name COMMAND ...)`
            let named = cmake_argument(node, 0, source) == Some("NAME");
            if let Some(name) = cmake_argument(node, usize::from(named), source) {
                symbols.push(flat_sym(*kind, name, &node));
            }
        }
        _ => {}
    }
    None
}

fn cmake_argument<'a>(command: Node, index: usize, source: &'a str) -> Option<&'a str> {
    let arguments = first_child_of_kind(command, "argument_list")?;
    let name = text(arguments.named_child(index)?, source);
    (!name.is_empty()).then_some(name)
}

// =============================================================================
// SQL: CREATE statements and table columns
// =============================================================================

fn extract_sql_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_sql_node)
}

fn classify_sql_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    let kind = match node.kind() {
        "create_table" | "create_view" | "create_materialized_view" => OutlineKind::Struct,
        "create_function" | "create_trigger" => OutlineKind::Function,
        "create_type" => OutlineKind::Enum,
        "create_schema" | "create_database" => OutlineKind::Namespace,
        "create_index" => OutlineKind::Property,
        "create_sequence" | "create_extension" | "create_role" => OutlineKind::Constant,
        // Columns of a `CREATE TABLE`, not of an `ALTER TABLE ... ADD COLUMN`.
        "column_definition" => {
            let in_create_table = node
                .parent()
                .and_then(|columns| columns.parent())
                .is_some_and(|statement| statement.kind() == "create_table");
            if !in_create_table {
                return None;
            }
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Field, name, &node));
            }
            return None;
        }
        _ => return None,
    };
    // The object's name is the first reference after the keywords
    // (`CREATE TABLE IF NOT EXISTS s.orders`).
    let mut cursor = node.walk();
    let name = node
        .children(&mut cursor)
        .find(|child| matches!(child.kind(), "object_reference" | "identifier"))
        .map(|name| text(name, source))
        .filter(|name| !name.is_empty());
    if let Some(name) = name {
        symbols.push(flat_sym(kind, name, &node));
    }
    None
}

// =============================================================================
// Assembly: sections, labels, constants and macros
// =============================================================================

fn extract_assembly_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = collect(root, source, &classify_assembly_node);

    // A section runs until the next one, so the labels in it nest under it.
    let root_end = root.end_position();
    let mut end = (root.end_byte(), root_end.row, root_end.column);
    for symbol in symbols.iter_mut().rev() {
        if symbol.kind == OutlineKind::Section {
            let start = (
                symbol.start_byte,
                symbol.range.start_line,
                symbol.range.start_col,
            );
            if end.0 > symbol.end_byte {
                symbol.end_byte = end.0;
                symbol.range.end_line = end.1;
                symbol.range.end_col = end.2;
            }
            end = start;
        }
    }
    symbols
}

fn classify_assembly_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "label" => {
            let name = text(node.named_child(0)?, source);
            if is_assembly_label(name) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        // GAS directives: `.section .text`, `.data`, `.set NAME, 1`, `.macro m`
        "meta" => {
            let directive = field_text(node, "kind", source)?;
            let operand = node.named_child(1).map(|operand| text(operand, source));
            let (kind, name) = match directive.to_ascii_lowercase().as_str() {
                ".section" | ".segment" | ".pushsection" => (OutlineKind::Section, operand?),
                ".text" | ".data" | ".bss" | ".rodata" => (OutlineKind::Section, directive),
                ".set" | ".equ" | ".equiv" | ".eqv" => (OutlineKind::Constant, operand?),
                ".macro" => (OutlineKind::Function, operand?),
                _ => return None,
            };
            if !name.is_empty() {
                symbols.push(flat_sym(kind, name, &node));
            }
        }
        "instruction" => {
            let mnemonic = field_text(node, "kind", source)?;
            let operand = node.named_child(1)?;
            let operand_text = text(operand, source);
            // `msg: .ascii "hi"`: the grammar reads a label followed by a
            // directive on one line as an instruction with a stray colon.
            if operand.is_error() && operand_text.trim() == ":" {
                if is_assembly_label(mnemonic) {
                    symbols.push(flat_sym(OutlineKind::Function, mnemonic, &node));
                }
                return None;
            }
            // NASM `section .text`, `%macro name 1`, `%define NAME 1`
            let preprocessor = node
                .prev_sibling()
                .filter(|previous| previous.is_error() && text(*previous, source) == "%");
            let declared = match mnemonic.to_ascii_lowercase().as_str() {
                "section" | "segment" => Some((OutlineKind::Section, node)),
                "macro" => preprocessor.map(|percent| (OutlineKind::Function, percent)),
                "define" => preprocessor.map(|percent| (OutlineKind::Constant, percent)),
                _ => None,
            };
            if let Some((kind, start)) = declared {
                if !operand_text.is_empty() {
                    symbols.push(spanned_sym(kind, operand_text, &start, &node));
                }
                return None;
            }
            // `NAME equ 4`, MASM `name proc` / `name macro` / `name struct`
            let kind = match operand_text.to_ascii_lowercase().as_str() {
                "equ" => OutlineKind::Constant,
                "proc" | "macro" => OutlineKind::Function,
                "struc" | "struct" => OutlineKind::Struct,
                _ => return None,
            };
            symbols.push(flat_sym(kind, mnemonic, &node));
        }
        _ => {}
    }
    None
}

/// Compiler-generated `.L` labels and numeric local labels are noise.
fn is_assembly_label(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(".L") && !name.bytes().all(|byte| byte.is_ascii_digit())
}

// =============================================================================
// Forth: colon definitions and defining words
// =============================================================================

/// Words that define the word following them.
const FORTH_DEFINING_WORDS: &[(&str, OutlineKind)] = &[
    ("variable", OutlineKind::Property),
    ("2variable", OutlineKind::Property),
    ("fvariable", OutlineKind::Property),
    ("value", OutlineKind::Property),
    ("2value", OutlineKind::Property),
    ("fvalue", OutlineKind::Property),
    ("create", OutlineKind::Property),
    ("buffer:", OutlineKind::Property),
    ("constant", OutlineKind::Constant),
    ("2constant", OutlineKind::Constant),
    ("fconstant", OutlineKind::Constant),
    ("defer", OutlineKind::Function),
];

fn extract_forth_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    collect_forth_symbols(root, source, &mut symbols);
    symbols
}

/// Definitions only happen at the top level; the body of a colon definition
/// is not searched.
fn collect_forth_symbols(parent: Node, source: &str, symbols: &mut Vec<FlatSymbol>) {
    let mut cursor = parent.walk();
    for node in parent.named_children(&mut cursor) {
        match node.kind() {
            "ERROR" => collect_forth_symbols(node, source, symbols),
            "word_definition" => {
                let mut inner = node.walk();
                let name = node
                    .named_children(&mut inner)
                    .find(|child| !matches!(child.kind(), "start_definition" | "comment"))
                    .filter(|child| child.kind() != "end_definition")
                    .map(|child| text(child, source));
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    symbols.push(flat_sym(OutlineKind::Function, name, &node));
                }
            }
            "word" | "builtin" => {
                let word = text(node, source);
                let Some((_, kind)) = FORTH_DEFINING_WORDS
                    .iter()
                    .find(|(defining, _)| word.eq_ignore_ascii_case(defining))
                else {
                    continue;
                };
                let Some(defined) = node.next_named_sibling().filter(|defined| {
                    defined.start_position().row == node.start_position().row
                        && matches!(defined.kind(), "word" | "builtin")
                }) else {
                    continue;
                };
                let name = text(defined, source);
                if !name.is_empty() {
                    symbols.push(spanned_sym(*kind, name, &node, &defined));
                }
            }
            _ => {}
        }
    }
}

// =============================================================================
// Nix: attribute bindings, nested through attrsets
// =============================================================================

/// Bindings nested deeper than this are not listed.
const NIX_MAX_DEPTH: usize = 5;

fn extract_nix_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    collect_nix_symbols(root, source, 0, &mut symbols);
    symbols
}

/// Follows the expressions that lead to an attribute set (function bodies,
/// `with`, `let ... in`, the argument of a call such as `mkDerivation { }`)
/// and lists the bindings found there. `depth` counts enclosing bindings;
/// the bindings of a `let` are listed only at the top level, where they are
/// the file's definitions rather than a value's locals.
fn collect_nix_symbols(node: Node, source: &str, depth: usize, symbols: &mut Vec<FlatSymbol>) {
    let follow = match node.kind() {
        "binding" => {
            if depth >= NIX_MAX_DEPTH {
                return;
            }
            let value = node.child_by_field_name("expression");
            if let Some(name) = field_text(node, "attrpath", source) {
                let kind = if value.is_some_and(|value| value.kind() == "function_expression") {
                    OutlineKind::Function
                } else {
                    OutlineKind::Property
                };
                symbols.push(flat_sym(kind, name, &node));
            }
            if let Some(value) = value {
                collect_nix_symbols(value, source, depth + 1, symbols);
            }
            return;
        }
        "function_expression" | "with_expression" | "assert_expression" => "body",
        "apply_expression" => "argument",
        "let_expression" if depth > 0 => "body",
        "source_code"
        | "let_expression"
        | "binding_set"
        | "attrset_expression"
        | "rec_attrset_expression"
        | "let_attrset_expression"
        | "parenthesized_expression"
        | "ERROR" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_nix_symbols(child, source, depth, symbols);
            }
            return;
        }
        _ => return,
    };
    if let Some(child) = node.child_by_field_name(follow) {
        collect_nix_symbols(child, source, depth, symbols);
    }
}

// =============================================================================
// Dhall: let bindings, record fields and union alternatives
// =============================================================================

/// Record fields nested deeper than this are not listed.
const DHALL_MAX_DEPTH: usize = 6;

fn extract_dhall_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    let mut symbols = Vec::new();
    collect_dhall_symbols(root, source, 0, &mut symbols);
    symbols
}

/// Lists the top-level `let` chain and the record/union entries reachable
/// from it and from the final expression. `depth` counts enclosing symbols;
/// lets and lambdas inside a binding's value are its locals and are skipped.
fn collect_dhall_symbols(node: Node, source: &str, depth: usize, symbols: &mut Vec<FlatSymbol>) {
    let mut cursor = node.walk();
    match node.kind() {
        "let_binding" => {
            if depth > 0 {
                return;
            }
            // The value is the unnamed expression; `type:` is the annotation.
            let value = node
                .children(&mut cursor)
                .enumerate()
                .filter(|(_, child)| child.kind() == "expression")
                .filter(|(index, _)| node.field_name_for_child(*index as u32).is_none())
                .map(|(_, child)| child)
                .last();
            if let Some(name) = field_text(node, "label", source) {
                let is_function = value
                    .and_then(|value| value.named_child(0))
                    .is_some_and(|value| value.kind() == "lambda_expression");
                let kind = if is_function {
                    OutlineKind::Function
                } else {
                    OutlineKind::Constant
                };
                symbols.push(flat_sym(kind, name, &node));
            }
            if let Some(value) = value {
                collect_dhall_symbols(value, source, depth + 1, symbols);
            }
        }
        "record_literal_entry" | "record_type_entry" | "union_type_entry" => {
            if depth >= DHALL_MAX_DEPTH {
                return;
            }
            let kind = match node.kind() {
                "record_literal_entry" => OutlineKind::Property,
                "record_type_entry" => OutlineKind::Field,
                _ => OutlineKind::EnumVariant,
            };
            if let Some(name) = dhall_entry_name(node, source) {
                symbols.push(flat_sym(kind, name, &node));
            }
            for child in node.children(&mut cursor) {
                if child.kind() == "expression" {
                    collect_dhall_symbols(child, source, depth + 1, symbols);
                }
            }
        }
        // A top-level function: its body is the file's content.
        "lambda_expression" => {
            if let Some(body) = node
                .child_by_field_name("expression")
                .filter(|_| depth == 0)
            {
                collect_dhall_symbols(body, source, depth, symbols);
            }
        }
        "expression"
        | "primitive_expression"
        | "let_expression"
        | "record_literal"
        | "record_type"
        | "union_type"
        | "completion"
        | "prefer_expression"
        | "ERROR" => {
            for (index, child) in node.children(&mut cursor).enumerate() {
                if node.field_name_for_child(index as u32) != Some("type") {
                    collect_dhall_symbols(child, source, depth, symbols);
                }
            }
        }
        _ => {}
    }
}

/// An entry's key: its label plus any dotted selectors (`a.b = 1`).
fn dhall_entry_name<'a>(entry: Node, source: &'a str) -> Option<&'a str> {
    let label = first_child_of_kind(entry, "label")?;
    let mut end = label.end_byte();
    let mut next = label.next_sibling();
    while let Some(selector) = next.filter(|selector| selector.kind() == "selector") {
        end = selector.end_byte();
        next = selector.next_sibling();
    }
    source
        .get(label.start_byte()..end)
        .filter(|name| !name.is_empty())
}

// =============================================================================
// Julia: modules, types and their fields, functions, macros, constants
// =============================================================================

fn extract_julia_symbols(root: Node, source: &str) -> Vec<FlatSymbol> {
    collect(root, source, &classify_julia_node)
}

fn classify_julia_node<'tree>(
    node: Node<'tree>,
    source: &str,
    symbols: &mut Vec<FlatSymbol>,
) -> Option<Vec<Node<'tree>>> {
    match node.kind() {
        "module_definition" => {
            if let Some(name) = field_text(node, "name", source) {
                symbols.push(flat_sym(OutlineKind::Module, name, &node));
            }
        }
        "struct_definition" | "abstract_definition" | "primitive_definition" => {
            let kind = if node.kind() == "abstract_definition" {
                OutlineKind::Interface
            } else {
                OutlineKind::Struct
            };
            if let Some(name) = julia_type_name(node, source) {
                symbols.push(flat_sym(kind, name, &node));
            }
            if node.kind() == "struct_definition" {
                let mut cursor = node.walk();
                for member in node.named_children(&mut cursor) {
                    if let Some(name) = julia_field_name(member, source) {
                        symbols.push(flat_sym(OutlineKind::Field, name, &member));
                    }
                }
            }
        }
        "function_definition" | "macro_definition" => {
            let signature = first_child_of_kind(node, "signature")?;
            if let Some(name) = julia_callee(signature.named_child(0), true, source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        // Short form: `f(x) = x + 1`, `Base.show(io::IO, p::P) = ...`
        "assignment" => {
            if let Some(name) = julia_callee(node.named_child(0), false, source) {
                symbols.push(flat_sym(OutlineKind::Function, name, &node));
            }
        }
        "const_statement" => {
            let assignment = first_child_of_kind(node, "assignment")?;
            let mut target = assignment.named_child(0)?;
            if target.kind() == "typed_expression" {
                target = target.named_child(0)?;
            }
            // `const A, B = 1, 2` is one row named by the whole tuple.
            if matches!(target.kind(), "identifier" | "open_tuple") {
                let name = text(target, source);
                if !name.is_empty() {
                    symbols.push(flat_sym(OutlineKind::Constant, name, &node));
                }
            }
            return Some(Vec::new());
        }
        // `@enum Color red green`
        "macrocall_expression" => {
            let is_enum = first_child_of_kind(node, "macro_identifier")
                .is_some_and(|name| text(name, source) == "@enum");
            if is_enum {
                let arguments = first_child_of_kind(node, "macro_argument_list")?;
                let mut cursor = arguments.walk();
                let names = arguments
                    .named_children(&mut cursor)
                    .take_while(|name| name.kind() == "identifier");
                for (index, name) in names.enumerate() {
                    let (kind, range) = if index == 0 {
                        (OutlineKind::Enum, &node)
                    } else {
                        (OutlineKind::EnumVariant, &name)
                    };
                    let name = text(name, source);
                    if !name.is_empty() {
                        symbols.push(flat_sym(kind, name, range));
                    }
                }
            }
        }
        _ => {}
    }
    None
}

/// `W` in `struct W{T} <: A`.
fn julia_type_name<'a>(definition: Node, source: &'a str) -> Option<&'a str> {
    let mut node = first_child_of_kind(definition, "type_head")?;
    // type_head → `<:` expression → parametrized type → identifier
    for _ in 0..8 {
        if node.kind() == "identifier" {
            let name = text(node, source);
            return (!name.is_empty()).then_some(name);
        }
        node = node.named_child(0)?;
    }
    None
}

/// The field a struct member declares: `x`, `x::Int`, `x::Int = 1`.
fn julia_field_name<'a>(member: Node, source: &'a str) -> Option<&'a str> {
    let mut node = member;
    if node.kind() == "assignment" {
        node = node.named_child(0)?;
    }
    if node.kind() == "typed_expression" {
        node = node.named_child(0)?;
    }
    let name = text(node, source);
    (node.kind() == "identifier" && !name.is_empty()).then_some(name)
}

/// The function a signature defines: the callee of the call it wraps, seen
/// through `where` clauses and return types. `function name end` declares a
/// bare name, which `bare` allows.
fn julia_callee<'a>(signature: Option<Node>, bare: bool, source: &'a str) -> Option<&'a str> {
    let mut node = signature?;
    for _ in 0..8 {
        match node.kind() {
            "where_expression" | "typed_expression" => node = node.named_child(0)?,
            "call_expression" => {
                let name = text(node.named_child(0)?, source);
                return (!name.is_empty()).then_some(name);
            }
            "identifier" if bare => return Some(text(node, source)),
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::outline::extract::tests::outline_text;
    use crate::syntax::LanguageId;

    #[test]
    fn bash_outline() {
        let source = "\
#!/bin/bash
NAME=app
NAME=other
export PATH
export A=1 B=2
readonly Z=3
declare -A MAP
alias ll='ls -l' gs='git status'
arr[0]=1
build() {
  local dir=out
  helper() { :; }
}
function deploy {
  TARGET=prod
}
if true; then
  COND=1
fi
FOO=1 cmd arg
";
        assert_eq!(
            outline_text(LanguageId::Bash, source),
            "\
Constant NAME
Constant export A
Constant B
Constant readonly Z
Constant declare -A MAP
Function alias ll
Function gs
Function build
  Function helper
Function function deploy
"
        );
    }

    #[test]
    fn fish_outline() {
        let source = "\
set -gx EDITOR vim
set -e OLD
set -q MAYBE
set EDITOR nano
alias l=ls
alias ll 'ls -l'
abbr -a gco git checkout
abbr --add --position anywhere L '| less'
function greet -a name
  set -l local 1
  function inner
    echo $name
  end
end
if status is-interactive
  set -g NESTED 1
end
";
        assert_eq!(
            outline_text(LanguageId::Fish, source),
            "\
Constant set -gx EDITOR
Function alias l
Function alias ll
Function abbr -a gco
Function abbr --add --position anywhere L
Function function greet
  Function function inner
"
        );
    }

    #[test]
    fn nushell_outline() {
        let source = "\
const VERSION = 1
export const NAME = 'x'
let scratch = 2
alias l = ls
def greet [name: string] {
  const LOCAL = 1
  def nested [] {}
}
def \"sub cmd\" [] { }
export def --env pub [] { }
extern \"git push\" [remote: string]
module m {
  export def inner [] {}
  const IN_MODULE = 1
}
use std
";
        assert_eq!(
            outline_text(LanguageId::Nushell, source),
            "\
Constant const VERSION
Constant export const NAME
Function alias l
Function def greet
  Function def nested
Function def \"sub cmd\"
Function export def --env pub
Function extern \"git push\"
Module module m
  Function export def inner
  Constant const IN_MODULE
"
        );
    }

    #[test]
    fn tcl_outline() {
        let source = "\
set x 1
variable top 2
proc sq {a} { return [expr {$a*$a}] }
namespace eval ::app::util {
  variable counter 0
  proc bump {} {}
  namespace eval deep { proc d {} {} }
}
proc app::qualified {a b} {
  set local 1
}
oo::class create Stack {
  variable items
  constructor {} {}
  method push {item} {}
  destructor {}
}
method stray {} {}
";
        assert_eq!(
            outline_text(LanguageId::Tcl, source),
            "\
Function proc sq
Namespace namespace eval ::app::util
  Property variable counter
  Function proc bump
  Namespace namespace eval deep
    Function proc d
Function proc app::qualified
Class oo::class create Stack
  Method constructor
  Method method push
  Method destructor
"
        );
    }

    #[test]
    fn awk_outline() {
        let source = "\
function sq(x) { return x * x }
BEGIN { FS = \",\" }
/pat/ { print $1 }
$1 > 2 { n++ }
NR == 1, NR == 3 { print }
{ total += $2 }
END { print n }
func old(a) { return a }
";
        assert_eq!(
            outline_text(LanguageId::Awk, source),
            "\
Function function sq
Section BEGIN
Section /pat/
Section $1 > 2
Section NR == 1, NR == 3
Section END
Function func old
"
        );
    }

    #[test]
    fn just_outline() {
        let source = "\
set shell := [\"bash\"]
version := \"1\"
export RUST_LOG := \"debug\"
alias b := build
mod sub
import 'other.just'

# Build it
build target=\"a\": deps
    echo hi

deps:
    echo

[private]
_hidden:
    echo

@quiet *args:
    echo
";
        assert_eq!(
            outline_text(LanguageId::Just, source),
            "\
Constant version
Constant export RUST_LOG
Function alias b
Module mod sub
Function build
Function deps
Function _hidden
Function @quiet
"
        );
    }

    #[test]
    fn make_outline() {
        let source = "\
CC = gcc
CFLAGS := -O2
CFLAGS += -Wall
export PREFIX ?= /usr
override DEBUG = 1
.PHONY: all clean

all: build test

build: main.o
\t$(CC) -o app main.o

%.o: %.c
\t$(CC) -c $<

a b: c

build: CFLAGS = -g

define HELP
usage
endef

clean:
\trm -f app
";
        assert_eq!(
            outline_text(LanguageId::Make, source),
            "\
Constant CC
Constant CFLAGS
Constant export PREFIX
Constant override DEBUG
Function all
Function build
Function %.o
Function a b
Constant define HELP
Function clean
"
        );
    }

    #[test]
    fn cmake_outline() {
        let source = "\
cmake_minimum_required(VERSION 3.10)
project(Demo LANGUAGES C)
option(BUILD_DOCS \"Build docs\" OFF)
set(SOURCES main.c)
function(my_fn arg)
  message(${arg})
  add_library(${arg}_lib STATIC a.c)
endfunction()
MACRO(my_macro)
ENDMACRO()
add_executable(app main.c)
if(WIN32)
  add_library(winlib SHARED w.c)
endif()
add_custom_target(docs COMMAND echo)
add_test(NAME smoke COMMAND app)
add_test(legacy app)
add_subdirectory(src)
add_library()
";
        assert_eq!(
            outline_text(LanguageId::Cmake, source),
            "\
Module project(Demo
Constant option(BUILD_DOCS
Function function(my_fn
  Class add_library(${arg}_lib
Function MACRO(my_macro
Class add_executable(app
Class add_library(winlib
Class add_custom_target(docs
Function add_test(NAME smoke
Function add_test(legacy
"
        );
    }

    #[test]
    fn sql_outline() {
        let source = "\
CREATE SCHEMA shop;
CREATE TYPE mood AS ENUM ('ok');
CREATE TABLE IF NOT EXISTS shop.users (
  id INT PRIMARY KEY,
  name TEXT,
  CONSTRAINT uq UNIQUE (name)
);
CREATE UNIQUE INDEX users_name ON shop.users (name);
CREATE OR REPLACE VIEW shop.active AS SELECT * FROM shop.users;
CREATE MATERIALIZED VIEW mv AS SELECT 1;
CREATE FUNCTION f(a INT) RETURNS INT AS $$ SELECT 1 $$ LANGUAGE sql;
CREATE TRIGGER t BEFORE INSERT ON shop.users FOR EACH ROW EXECUTE FUNCTION f();
CREATE SEQUENCE seq;
ALTER TABLE shop.users ADD COLUMN age INT;
SELECT * FROM shop.users;
INSERT INTO shop.users VALUES (1, 'a');
DROP TABLE shop.users;
";
        assert_eq!(
            outline_text(LanguageId::Sql, source),
            "\
Namespace CREATE SCHEMA shop
Enum CREATE TYPE mood
Struct CREATE TABLE IF NOT EXISTS shop.users
  Field id
  Field name
Property CREATE UNIQUE INDEX users_name
Struct CREATE OR REPLACE VIEW shop.active
Struct CREATE MATERIALIZED VIEW mv
Function CREATE FUNCTION f
Function CREATE TRIGGER t
Constant CREATE SEQUENCE seq
"
        );
    }

    #[test]
    fn assembly_outline() {
        let source = "\
orphan:
.equ SIZE, 16
.macro save reg
.endm
.section .text
.global _start
_start:
  mov $1, %eax
.L1:
  jmp .L1
1:
  ret
.data
msg: .ascii \"hi\"
section .bss
buf: resb 16
LIMIT equ 4
%macro twice 1
%endmacro
";
        assert_eq!(
            outline_text(LanguageId::Assembly, source),
            "\
Function orphan
Constant .equ SIZE
Function .macro save
Section .section .text
  Function _start
Section .data
  Function msg
Section section .bss
  Function buf
  Constant LIMIT
  Function %macro twice
"
        );
    }

    #[test]
    fn forth_outline() {
        let source = "\
: sq ( n -- n ) dup * ;
variable x
10 constant ten
create buf 10 allot
5 value v
defer hook
2variable dv
: main ( -- )
  variable-like sq . ;
";
        assert_eq!(
            outline_text(LanguageId::Forth, source),
            "\
Function : sq
Property variable x
Constant constant ten
Property create buf
Property value v
Function defer hook
Property 2variable dv
Function : main
"
        );
    }

    #[test]
    fn nix_outline() {
        let source = "\
{ pkgs ? import <nixpkgs> {}, lib }:
let
  version = \"1\";
  helper = a: let local = 1; in a + local;
  inherit (pkgs) stdenv;
in stdenv.mkDerivation rec {
  pname = \"demo\";
  inherit version;
  buildInputs = [ { inList = 1; } ];
  meta = with lib; {
    description = \"d\";
    a = { b = { c = { d = { e = 1; }; }; }; };
  };
  passthru.tests = lib.mkIf true { smoke = 1; };
  \"quoted\" = 2;
  shellHook = let x = 1; in { hooked = x; };
}
";
        assert_eq!(
            outline_text(LanguageId::Nix, source),
            "\
Property version
Function helper
Property pname
Property buildInputs
Property meta
  Property description
  Property a
    Property b
      Property c
        Property d
Property passthru.tests
  Property smoke
Property \"quoted\"
Property shellHook
  Property hooked
"
        );
    }

    #[test]
    fn dhall_outline() {
        let source = "\
let Prelude = https://prelude.dhall-lang.org/package.dhall
let Mode = < Dev | Prod : Natural >
let Config : Type = { name : Text, limits : { cpu : Natural } }
let mk = \\(name : Text) ->
      let inner = name
      in  { hidden = inner }
in  \\(mode : Mode) ->
      let port = 80
      in  { name = \"p\", server = { port, host.name = \"h\" }, tags = [ { t = 1 } ] }
";
        assert_eq!(
            outline_text(LanguageId::Dhall, source),
            "\
Constant let Prelude
Constant let Mode
  EnumVariant Dev
  EnumVariant Prod
Constant let Config
  Field name
  Field limits
    Field cpu
Function let mk
Constant let port
Property name
Property server
  Property port
  Property host.name
Property tags
"
        );
    }

    #[test]
    fn julia_outline() {
        let source = "\
module Geometry
export area
const SCALE = 2
const A, B = 1, 2
abstract type Shape end
primitive type Bits8 8 end
@enum Color red green
struct Point{T} <: Shape
  x::T
  y
  Point(x) = new(x, x)
end
Base.@kwdef mutable struct Opts
  depth::Int = 1
end
function area(s::Shape)::Float64
  helper(v) = v * SCALE
  local_value = 1
  helper(1.0)
end
function Base.show(io::IO, p::Point) where {T}
end
function stub end
double(x) = 2x
Base.length(p::Point) = 2
plain = 4
anon = x -> x
macro twice(e)
  e
end
module Inner
end
end
";
        assert_eq!(
            outline_text(LanguageId::Julia, source),
            "\
Module module Geometry
  Constant const SCALE
  Constant const A, B
  Interface abstract type Shape
  Struct primitive type Bits8
  Enum @enum Color
    EnumVariant red
    EnumVariant green
  Struct struct Point
    Field x
    Field y
    Function Point
  Struct mutable struct Opts
    Field depth
  Function function area
    Function helper
  Function function Base.show
  Function function stub
  Function double
  Function Base.length
  Function macro twice
  Module module Inner
"
        );
    }

    #[test]
    fn broken_sources_do_not_panic() {
        let broken = [
            (LanguageId::Bash, "foo() {\nexport =\nalias =x\ndeclare"),
            (LanguageId::Fish, "function\nset\nalias\nabbr -a"),
            (LanguageId::Nushell, "def [\nmodule {\nconst = "),
            (LanguageId::Tcl, "proc {\nnamespace eval\noo::class create"),
            (LanguageId::Awk, "function (\nBEGIN {\n/x"),
            (LanguageId::Just, "export :=\nalias :=\n[x\nbuild target=:"),
            (LanguageId::Make, "define\n: :\nexport =\n\t$("),
            (LanguageId::Cmake, "function(\nadd_library(\nproject("),
            (LanguageId::Sql, "CREATE TABLE (\nCREATE INDEX\nCREATE"),
            (LanguageId::Assembly, ": :\n.section\n%macro\nequ equ"),
            (LanguageId::Forth, ": ;\nvariable\n: unterminated\nconstant"),
            (LanguageId::Nix, "{ a = { b = ; c. = 1; \nlet in"),
            (LanguageId::Dhall, "let = \nlet x : = { a = , . = 1 <"),
            (
                LanguageId::Julia,
                "struct\nfunction (\nconst =\n@enum\nmodule",
            ),
        ];
        for (language, source) in broken {
            outline_text(language, source);
            // Multi-byte text right at the cut must not break slicing.
            outline_text(language, &format!("{source} é\n{source}"));
        }
    }
}
