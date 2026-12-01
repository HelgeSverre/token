//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use super::*;

flat_outline!(D_OUTLINE, D_OUTLINE_IMPL, no_symbols);
flat_outline!(OBJECTIVE_C_OUTLINE, OBJECTIVE_C_OUTLINE_IMPL, no_symbols);
flat_outline!(ODIN_OUTLINE, ODIN_OUTLINE_IMPL, no_symbols);
flat_outline!(ZIG_OUTLINE, ZIG_OUTLINE_IMPL, no_symbols);
flat_outline!(GLSL_OUTLINE, GLSL_OUTLINE_IMPL, no_symbols);
flat_outline!(ADA_OUTLINE, ADA_OUTLINE_IMPL, no_symbols);
rule_outline_behavior!(
    KOTLIN_OUTLINE,
    KOTLIN_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "class_declaration",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "function_declaration",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
    ]
);
rule_outline_behavior!(
    DART_OUTLINE,
    DART_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "class_declaration",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "function_signature",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::DescendantKind("identifier")
        },
    ]
);
rule_outline_behavior!(
    VHDL_OUTLINE,
    VHDL_OUTLINE_IMPL,
    [OutlineRule {
        node_kind: "entity_declaration",
        symbol_kind: OutlineKind::Class,
        name: OutlineName::Field("entity")
    },]
);
rule_outline_behavior!(
    PROTOBUF_OUTLINE,
    PROTOBUF_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "message",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::DescendantKind("message_name")
        },
        OutlineRule {
            node_kind: "enum",
            symbol_kind: OutlineKind::Enum,
            name: OutlineName::DescendantKind("enum_name")
        },
        OutlineRule {
            node_kind: "service",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::DescendantKind("service_name")
        },
        OutlineRule {
            node_kind: "rpc",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::DescendantKind("rpc_name")
        },
    ]
);
rule_outline_behavior!(
    WIT_OUTLINE,
    WIT_OUTLINE_IMPL,
    [OutlineRule {
        node_kind: "interface_item",
        symbol_kind: OutlineKind::Interface,
        name: OutlineName::Field("name")
    },]
);
rule_outline_behavior!(
    NIM_OUTLINE,
    NIM_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "proc_declaration",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "method_declaration",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::Field("name")
        },
    ]
);
rule_outline_behavior!(
    WGSL_OUTLINE,
    WGSL_OUTLINE_IMPL,
    [OutlineRule {
        node_kind: "function_declaration",
        symbol_kind: OutlineKind::Function,
        name: OutlineName::Field("name")
    },]
);
rule_outline_behavior!(
    V_OUTLINE,
    V_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "function_declaration",
            symbol_kind: OutlineKind::Function,
            name: OutlineName::Field("name")
        },
        OutlineRule {
            node_kind: "interface_declaration",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::Field("name")
        },
    ]
);
rule_outline_behavior!(
    PONY_OUTLINE,
    PONY_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "class",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::DescendantKind("identifier")
        },
        OutlineRule {
            node_kind: "interface",
            symbol_kind: OutlineKind::Interface,
            name: OutlineName::DescendantKind("identifier")
        },
        OutlineRule {
            node_kind: "method",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::DescendantKind("identifier")
        },
    ]
);
