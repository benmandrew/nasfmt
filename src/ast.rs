use crate::keywords::is_keyword;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub enum Line {
    Blank,
    Preprocessor(String),
    /// Source that is printed as it is, and can span lines.
    Verbatim(String),
    CommentOnly {
        indent: usize,
        text: String,
    },
    Statement {
        label: Option<Label>,
        body: Option<Body>,
        comment: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Label {
    pub name: String,
    pub has_colon: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Body {
    /// In lower case if NASM knows the word, else as in the source.
    pub mnemonic: String,
    /// As in the source.
    pub source_mnemonic: String,
    /// The macros that the file defines, in lower case.
    pub macros: Rc<HashSet<String>>,
    pub operands: Vec<String>,
}

pub const SECTION_DIRECTIVES: &[&str] = &[
    "section", "segment", "global", "extern", "common", "default", "bits", "use16", "use32",
    "use64", "cpu", "org", "absolute", "struc", "endstruc", "istruc", "iend", "align", "alignb",
];

/// Whether `word` is a directive that is printed at the left margin, in any case.
pub fn is_section_directive(word: &str) -> bool {
    SECTION_DIRECTIVES.contains(&word.to_ascii_lowercase().as_str())
}

/// Directives whose operands hold names, such as `.note.GNU-stack`.
const NAME_DIRECTIVES: &[&str] = &[
    "section", "segment", "global", "extern", "common", "struc", "istruc",
];

impl Body {
    pub fn is_section_level(&self) -> bool {
        self.is_primitive_directive() || is_section_directive(&self.mnemonic)
    }

    /// Whether the operands must be printed as they are, since a `-` or `+` in
    /// them can be part of a name.
    pub fn has_raw_operands(&self) -> bool {
        self.is_primitive_directive() || NAME_DIRECTIVES.contains(&self.mnemonic.as_str())
    }

    /// A directive in square brackets, such as `[bits 64]`.
    fn is_primitive_directive(&self) -> bool {
        self.mnemonic.starts_with('[')
    }

    /// The mnemonic as it is printed. A macro's name is the user's, and keeps
    /// its case.
    pub fn cased_mnemonic(&self, upper: bool) -> String {
        let known = if self.is_primitive_directive() {
            !self.operands.is_empty()
        } else {
            is_section_directive(&self.mnemonic) || is_keyword(&self.mnemonic)
        };
        if self.macros.contains(&self.mnemonic.to_ascii_lowercase()) {
            self.source_mnemonic.clone()
        } else if upper && known {
            self.mnemonic.to_uppercase()
        } else {
            self.mnemonic.clone()
        }
    }
}
