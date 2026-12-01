//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use super::*;

flat_outline!(SCHEME_OUTLINE, SCHEME_OUTLINE_IMPL, no_symbols);
flat_outline!(COMMON_LISP_OUTLINE, COMMON_LISP_OUTLINE_IMPL, no_symbols);
flat_outline!(CLOJURE_OUTLINE, CLOJURE_OUTLINE_IMPL, no_symbols);
flat_outline!(JANET_OUTLINE, JANET_OUTLINE_IMPL, no_symbols);
flat_outline!(FENNEL_OUTLINE, FENNEL_OUTLINE_IMPL, no_symbols);
flat_outline!(HASKELL_OUTLINE, HASKELL_OUTLINE_IMPL, no_symbols);
flat_outline!(OCAML_OUTLINE, OCAML_OUTLINE_IMPL, no_symbols);
flat_outline!(
    OCAML_INTERFACE_OUTLINE,
    OCAML_INTERFACE_OUTLINE_IMPL,
    no_symbols
);
flat_outline!(STANDARD_ML_OUTLINE, STANDARD_ML_OUTLINE_IMPL, no_symbols);
flat_outline!(ERLANG_OUTLINE, ERLANG_OUTLINE_IMPL, no_symbols);
flat_outline!(ROC_OUTLINE, ROC_OUTLINE_IMPL, no_symbols);
