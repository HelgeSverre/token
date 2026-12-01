//! Outline rules for one family of languages. See `super` for the rule
//! engine (`OutlineRule`, `OutlineName`) and `flat_sym` for custom extractors.

use super::*;

flat_outline!(BASH_OUTLINE, BASH_OUTLINE_IMPL, no_symbols);
flat_outline!(FISH_OUTLINE, FISH_OUTLINE_IMPL, no_symbols);
flat_outline!(NUSHELL_OUTLINE, NUSHELL_OUTLINE_IMPL, no_symbols);
flat_outline!(TCL_OUTLINE, TCL_OUTLINE_IMPL, no_symbols);
flat_outline!(AWK_OUTLINE, AWK_OUTLINE_IMPL, no_symbols);
flat_outline!(JUST_OUTLINE, JUST_OUTLINE_IMPL, no_symbols);
flat_outline!(MAKE_OUTLINE, MAKE_OUTLINE_IMPL, no_symbols);
flat_outline!(CMAKE_OUTLINE, CMAKE_OUTLINE_IMPL, no_symbols);
flat_outline!(SQL_OUTLINE, SQL_OUTLINE_IMPL, no_symbols);
flat_outline!(ASSEMBLY_OUTLINE, ASSEMBLY_OUTLINE_IMPL, no_symbols);
flat_outline!(FORTH_OUTLINE, FORTH_OUTLINE_IMPL, no_symbols);
flat_outline!(NIX_OUTLINE, NIX_OUTLINE_IMPL, no_symbols);
flat_outline!(DHALL_OUTLINE, DHALL_OUTLINE_IMPL, no_symbols);
flat_outline!(JULIA_OUTLINE, JULIA_OUTLINE_IMPL, no_symbols);
