//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use super::*;

flat_outline!(CSS_OUTLINE, CSS_OUTLINE_IMPL, no_symbols);
flat_outline!(SCSS_OUTLINE, SCSS_OUTLINE_IMPL, no_symbols);
flat_outline!(JSON_OUTLINE, JSON_OUTLINE_IMPL, no_symbols);
flat_outline!(TOML_OUTLINE, TOML_OUTLINE_IMPL, no_symbols);
flat_outline!(INI_OUTLINE, INI_OUTLINE_IMPL, no_symbols);
flat_outline!(XML_OUTLINE, XML_OUTLINE_IMPL, no_symbols);
flat_outline!(KDL_OUTLINE, KDL_OUTLINE_IMPL, no_symbols);
flat_outline!(HCL_OUTLINE, HCL_OUTLINE_IMPL, no_symbols);
flat_outline!(CUE_OUTLINE, CUE_OUTLINE_IMPL, no_symbols);
flat_outline!(GRAPHQL_OUTLINE, GRAPHQL_OUTLINE_IMPL, no_symbols);
rule_outline_behavior!(
    PKL_OUTLINE,
    PKL_OUTLINE_IMPL,
    [
        OutlineRule {
            node_kind: "clazz",
            symbol_kind: OutlineKind::Class,
            name: OutlineName::DescendantKind("identifier")
        },
        OutlineRule {
            node_kind: "classMethod",
            symbol_kind: OutlineKind::Method,
            name: OutlineName::DescendantKind("identifier")
        },
        OutlineRule {
            node_kind: "typeAlias",
            symbol_kind: OutlineKind::Struct,
            name: OutlineName::DescendantKind("identifier")
        },
    ]
);
flat_outline!(DOCKERFILE_OUTLINE, DOCKERFILE_OUTLINE_IMPL, no_symbols);
flat_outline!(HURL_OUTLINE, HURL_OUTLINE_IMPL, no_symbols);
flat_outline!(TYPST_OUTLINE, TYPST_OUTLINE_IMPL, no_symbols);
flat_outline!(TERA_OUTLINE, TERA_OUTLINE_IMPL, no_symbols);
flat_outline!(ASTRO_OUTLINE, ASTRO_OUTLINE_IMPL, no_symbols);
flat_outline!(PEST_OUTLINE, PEST_OUTLINE_IMPL, no_symbols);
