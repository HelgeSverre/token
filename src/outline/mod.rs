//! Code outline extraction
//!
//! Provides structural symbol extraction from tree-sitter parse trees.
//! Used by the outline panel to show a collapsible tree of document symbols.

pub(crate) mod extract;

pub use extract::extract_outline;

/// Symbol kind for display and categorization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutlineKind {
    Heading { level: u8 },
    Module,
    Class,
    Struct,
    Enum,
    Interface,
    Trait,
    Function,
    Method,
    Property,
    Field,
    Constant,
    EnumVariant,
    Impl,
    Namespace,
    Element,
    Section,
    Directive,
}

/// A range in the document (line/col are 0-based)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutlineRange {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

/// The declaration text shown for a symbol: everything from the start of
/// the declaration up to and including its name (`pub fn run`,
/// `impl Display for Token`, `## Heading`), taken verbatim from one source
/// line so the document's syntax colours can be laid over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineLabel {
    /// Keyword inherited from an enclosing grouped declaration (`const` for
    /// a member of Go's `const ( … )`), shown before `text`. Empty otherwise.
    pub context: &'static str,
    pub text: String,
    /// 0-based line the text was taken from.
    pub line: usize,
    /// Character column of the first character of `text` on that line.
    pub col: usize,
}

/// A single node in the outline tree
#[derive(Debug, Clone)]
pub struct OutlineNode {
    pub kind: OutlineKind,
    pub name: String,
    /// `None` when the name is synthesised rather than present in the
    /// source (HTML element summaries, Blade directives).
    pub label: Option<OutlineLabel>,
    pub range: OutlineRange,
    pub children: Vec<OutlineNode>,
}

impl OutlineNode {
    /// Whether this node has children (can be expanded/collapsed)
    pub fn is_collapsible(&self) -> bool {
        !self.children.is_empty()
    }
}

/// Complete outline for a document
#[derive(Debug, Clone)]
pub struct OutlineData {
    pub revision: u64,
    pub roots: Vec<OutlineNode>,
}

impl OutlineData {
    /// Create an empty outline
    pub fn empty(revision: u64) -> Self {
        Self {
            revision,
            roots: Vec::new(),
        }
    }

    /// Check if the outline has any symbols
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}
