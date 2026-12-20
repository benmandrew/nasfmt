use crate::ast::{Body, Label, Line, is_section_directive};
use crate::keywords::is_keyword;
use std::collections::HashSet;

const DATA_DIRECTIVES: &[&str] = &[
    "db", "dw", "dd", "dq", "dt", "ddq", "do", "resb", "resw", "resd", "resq", "rest", "resdq",
    "equ", "times", "incbin", "dy", "dz", "reso", "resy", "resz",
];

/// Directives that define a macro, whose name follows.
const MACRO_DIRECTIVES: &[&str] = &[
    "macro",
    "imacro",
    "rmacro",
    "irmacro",
    "define",
    "idefine",
    "xdefine",
    "ixdefine",
    "assign",
    "iassign",
    "defstr",
    "idefstr",
    "deftok",
    "ideftok",
    "defalias",
    "idefalias",
];

pub fn parse(source: &str) -> Vec<Line> {
    let mut lines = vec![];
    let mut source_lines = source.lines();
    while let Some(line) = source_lines.next() {
        if line.trim_end().ends_with('\\') {
            lines.push(Line::Verbatim(read_continued(line, &mut source_lines)));
        } else {
            parse_line(line, &mut lines);
        }
    }
    keep_macro_case(source, &mut lines);
    lines
}

/// Reads a line that ends in `\`, with the lines it continues on. NASM joins
/// them before it looks for strings and comments, so they are left alone. A
/// `\` with a space after it joins nothing, and trimming it would.
fn read_continued<'a>(first: &str, rest: &mut impl Iterator<Item = &'a str>) -> String {
    let mut text = first.to_string();
    while text.ends_with('\\') {
        let Some(next) = rest.next() else { break };
        text.push('\n');
        text.push_str(next);
    }
    text
}

/// Gives a call to a macro of the file its own case back, if the macro has the
/// name of an instruction.
fn keep_macro_case(source: &str, lines: &mut [Line]) {
    let names: HashSet<String> = source.lines().filter_map(macro_name).collect();
    if names.is_empty() {
        return;
    }
    for line in lines {
        if let Line::Statement { body: Some(b), .. } = line
            && names.contains(&b.mnemonic.to_ascii_lowercase())
        {
            b.mnemonic.clone_from(&b.source_mnemonic);
            b.is_macro = true;
        }
    }
}

/// The name, in lower case, that a preprocessor line gives to a macro.
fn macro_name(line: &str) -> Option<String> {
    let (directive, rest) = line
        .trim_start()
        .strip_prefix('%')?
        .split_once(char::is_whitespace)?;
    let is_definition = MACRO_DIRECTIVES.contains(&directive.to_ascii_lowercase().as_str());
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '(')
        .unwrap_or(rest.len());
    (is_definition && end > 0).then(|| rest[..end].to_ascii_lowercase())
}

fn find_comment_start(s: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        at += match c {
            ';' => return Some(at),
            '"' | '\'' | '`' => string_len(&s[at..]),
            _ => c.len_utf8(),
        };
    }
    None
}

/// Parses one line of source. `label: instruction` gives two lines, since that
/// is how it is printed.
fn parse_line(line: &str, lines: &mut Vec<Line>) {
    let trimmed_end = line.trim_end();
    if trimmed_end.is_empty() {
        lines.push(Line::Blank);
        return;
    }
    if trimmed_end.trim_start().starts_with('%') {
        lines.push(Line::Preprocessor(trimmed_end.to_string()));
        return;
    }
    let (code, comment) = match find_comment_start(trimmed_end) {
        Some(pos) => {
            let raw = &trimmed_end[pos + 1..];
            let text = raw.strip_prefix(' ').unwrap_or(raw).to_string();
            (&trimmed_end[..pos], Some(text))
        }
        None => (trimmed_end, None),
    };
    if let (true, Some(text)) = (code.trim().is_empty(), &comment) {
        lines.push(Line::CommentOnly {
            indent: code.len(),
            text: text.clone(),
        });
        return;
    }
    let mut code = code.trim();
    while let Some((name, rest)) = split_colon_label(code) {
        if starts_with_equ(rest) {
            // NASM needs the label and its `equ` on one line.
            lines.push(Line::Statement {
                label: Some(Label {
                    name: format!("{name}:"),
                    has_colon: false,
                }),
                body: Some(parse_body(rest)),
                comment,
            });
            return;
        }
        let label = Some(Label {
            name: name.to_string(),
            has_colon: true,
        });
        if rest.is_empty() {
            lines.push(Line::Statement {
                label,
                body: None,
                comment,
            });
            return;
        }
        lines.push(Line::Statement {
            label,
            body: None,
            comment: None,
        });
        code = rest;
    }
    lines.push(parse_statement(code, comment));
}

/// Splits `name: rest`. Like NASM, this ignores the indentation and allows
/// spaces before the colon.
fn split_colon_label(code: &str) -> Option<(&str, &str)> {
    let (name, rest) = split_first_word(code);
    let rest = rest.trim_start().strip_prefix(':')?;
    (!name.is_empty()).then(|| (name, rest.trim()))
}

fn starts_with_equ(code: &str) -> bool {
    split_first_word(code).0.eq_ignore_ascii_case("equ")
}

fn is_data_directive(word: &str) -> bool {
    DATA_DIRECTIVES.contains(&word.to_ascii_lowercase().as_str())
}

/// Parses a statement that has no colon label. The indentation plays no part,
/// as in NASM: only the words say what the statement is.
fn parse_statement(code: &str, comment: Option<String>) -> Line {
    let (first, rest) = split_first_word(code);
    // Data definitions: `label db ...` / `label equ ...`. A keyword cannot be
    // a label, so `times 4 db 0` and `call do` are not definitions.
    let is_symbol = !first.is_empty() && !is_keyword(first) && !is_section_directive(first);
    if is_symbol && is_data_directive(split_first_word(rest.trim_start()).0) {
        return Line::Statement {
            label: Some(Label {
                name: first.to_string(),
                has_colon: false,
            }),
            body: Some(parse_body(rest.trim())),
            comment,
        };
    }
    Line::Statement {
        label: None,
        body: Some(parse_body(code)),
        comment,
    }
}

/// The length of the `%[name]` or `%{1}` at the start of `s`, which is part of
/// the word it stands in.
pub fn expansion_len(s: &str) -> Option<usize> {
    let (open, close) = match s.get(..2)? {
        "%[" => ('[', ']'),
        "%{" => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0;
    for (at, c) in s.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}

/// Splits the word that starts a statement from its operands, which need no
/// space between: `push[rax]`, `db"text"`, `db-1`.
fn split_first_word(s: &str) -> (&str, &str) {
    let mut end = 0;
    while let Some(c) = s[end..].chars().next() {
        if let Some(len) = expansion_len(&s[end..]) {
            end += len;
        } else if c.is_whitespace() || matches!(c, ':' | '[' | '(' | '"' | '\'' | '`' | ',') {
            break;
        } else {
            end += c.len_utf8();
        }
    }
    // An operator ends a keyword, but not a word of the user's. In a macro,
    // `%` belongs to the word: `j%-1` is a mnemonic.
    let is_operator = |c: char| !c.is_alphanumeric() && !"_.$@?#~%".contains(c);
    let end = match s[..end].find(is_operator) {
        Some(op) if is_keyword(&s[..op]) => op,
        _ => end,
    };
    (&s[..end], &s[end..])
}

fn parse_body(code: &str) -> Body {
    // The primitive form of a directive, `[section .text]`, takes its operands
    // as they are.
    if let Some(inner) = code.strip_prefix('[') {
        let inner = inner.trim_start();
        let end = inner
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(inner.len());
        let (name, rest) = inner.split_at(end);
        let name = format!("[{}", name.to_ascii_lowercase());
        return match rest.strip_prefix(|c: char| c.is_whitespace()) {
            Some(rest) => Body {
                mnemonic: name,
                operands: vec![rest.trim().to_string()],
                ..Body::default()
            },
            None => Body {
                mnemonic: name + rest,
                ..Body::default()
            },
        };
    }
    let (first, rest) = split_first_word(code);
    if first.is_empty() {
        // Not a statement, so leave it alone.
        return Body {
            mnemonic: code.to_string(),
            ..Body::default()
        };
    }
    let mnemonic = if is_keyword(first) || is_section_directive(first) {
        first.to_ascii_lowercase()
    } else {
        first.to_string()
    };
    Body {
        mnemonic,
        source_mnemonic: first.to_string(),
        operands: split_operands(rest.trim()),
        is_macro: false,
    }
}

/// The length of the string literal at the start of `s`. Only a backquoted
/// string has escapes.
pub fn string_len(s: &str) -> usize {
    let mut chars = s.char_indices();
    let quote = chars.next().map(|(_, c)| c);
    while let Some((i, c)) = chars.next() {
        if Some(c) == quote {
            return i + c.len_utf8();
        }
        if c == '\\' && quote == Some('`') {
            chars.next();
        }
    }
    s.len()
}

/// The length of the `{...}` at the start of `s`, which is one token.
pub fn brace_len(s: &str) -> usize {
    let mut depth = 0;
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        at += match c {
            '"' | '\'' | '`' => string_len(&s[at..]),
            _ => c.len_utf8(),
        };
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return at,
            '}' => depth -= 1,
            _ => {}
        }
    }
    1
}

fn split_operands(s: &str) -> Vec<String> {
    let mut operands = vec![];
    let mut start = 0;
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let rest = &s[at..];
        match c {
            ',' if depth == 0 => {
                operands.push(s[start..at].trim().to_string());
                start = at + 1;
            }
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += match c {
            '"' | '\'' | '`' => string_len(rest),
            '{' => brace_len(rest),
            _ => c.len_utf8(),
        };
    }
    // An empty argument after a comma still counts in a macro call.
    let last = s[start..].trim();
    if !last.is_empty() || !operands.is_empty() {
        operands.push(last.to_string());
    }
    operands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Line;

    // --- find_comment_start ---

    #[test]
    fn comment_start_no_semicolon() {
        assert_eq!(find_comment_start("mov rax, rbx"), None);
    }

    #[test]
    fn comment_start_simple() {
        assert_eq!(find_comment_start("mov rax, rbx ; comment"), Some(13));
    }

    #[test]
    fn comment_start_at_beginning() {
        assert_eq!(find_comment_start("; comment"), Some(0));
    }

    #[test]
    fn comment_start_semicolon_in_double_quoted_string() {
        assert_eq!(find_comment_start("db \"; not a comment\""), None);
    }

    #[test]
    fn comment_start_semicolon_in_single_quoted_string() {
        assert_eq!(find_comment_start("db '; not'"), None);
    }

    #[test]
    fn comment_start_semicolon_in_backtick_string() {
        assert_eq!(find_comment_start("db `; not`"), None);
    }

    #[test]
    fn comment_start_after_string() {
        assert_eq!(find_comment_start("db \"hi\" ; real"), Some(8));
    }

    #[test]
    fn comment_start_empty_string() {
        assert_eq!(find_comment_start(""), None);
    }

    // --- split_first_word ---

    #[test]
    fn split_first_two_words() {
        assert_eq!(split_first_word("mov rax"), ("mov", " rax"));
    }

    #[test]
    fn split_first_single_word() {
        assert_eq!(split_first_word("ret"), ("ret", ""));
    }

    #[test]
    fn split_first_empty() {
        assert_eq!(split_first_word(""), ("", ""));
    }

    #[test]
    fn split_first_with_tab() {
        assert_eq!(split_first_word("mov\trax"), ("mov", "\trax"));
    }

    // --- split_operands ---

    #[test]
    fn split_operands_empty() {
        assert_eq!(split_operands(""), Vec::<String>::new());
    }

    #[test]
    fn split_operands_single() {
        assert_eq!(split_operands("rax"), vec!["rax"]);
    }

    #[test]
    fn split_operands_two() {
        assert_eq!(split_operands("rax, rbx"), vec!["rax", "rbx"]);
    }

    #[test]
    fn split_operands_three() {
        assert_eq!(split_operands("rax, rbx, rcx"), vec!["rax", "rbx", "rcx"]);
    }

    #[test]
    fn split_operands_no_space_after_comma() {
        assert_eq!(split_operands("rax,rbx"), vec!["rax", "rbx"]);
    }

    #[test]
    fn split_operands_nested_brackets() {
        assert_eq!(
            split_operands("[rax + rbx], rcx"),
            vec!["[rax + rbx]", "rcx"]
        );
    }

    #[test]
    fn split_operands_comma_in_double_quoted_string() {
        assert_eq!(
            split_operands("\"hello, world\", 0"),
            vec!["\"hello, world\"", "0"]
        );
    }

    #[test]
    fn split_operands_comma_in_single_quoted_string() {
        assert_eq!(split_operands("',', 0x0a"), vec!["','", "0x0a"]);
    }

    #[test]
    fn split_operands_whitespace_trimmed() {
        assert_eq!(split_operands("  rax ,  rbx  "), vec!["rax", "rbx"]);
    }

    // --- parse_line ---

    fn parse_line(line: &str) -> Line {
        let mut lines = vec![];
        super::parse_line(line, &mut lines);
        assert_eq!(lines.len(), 1, "{line:?}");
        lines.remove(0)
    }

    #[test]
    fn parse_blank_line() {
        assert!(matches!(parse_line(""), Line::Blank));
    }

    #[test]
    fn parse_whitespace_only() {
        assert!(matches!(parse_line("   "), Line::Blank));
    }

    #[test]
    fn parse_preprocessor_define() {
        let result = parse_line("%define SIZE 10");
        assert!(matches!(result, Line::Preprocessor(_)));
        if let Line::Preprocessor(s) = result {
            assert_eq!(s, "%define SIZE 10");
        }
    }

    #[test]
    fn parse_preprocessor_preserves_leading_whitespace() {
        // trimmed_end is used, so leading whitespace before '%' is kept
        let result = parse_line("  %ifdef X");
        if let Line::Preprocessor(s) = result {
            assert_eq!(s, "  %ifdef X");
        }
    }

    #[test]
    fn parse_comment_only_unindented() {
        let result = parse_line("; this is a comment");
        if let Line::CommentOnly { indent, text } = result {
            assert_eq!(indent, 0);
            assert_eq!(text, "this is a comment");
        } else {
            panic!("expected CommentOnly");
        }
    }

    #[test]
    fn parse_comment_only_indented() {
        let result = parse_line("    ; indented");
        if let Line::CommentOnly { indent, text } = result {
            assert_eq!(indent, 4);
            assert_eq!(text, "indented");
        } else {
            panic!("expected CommentOnly");
        }
    }

    #[test]
    fn parse_bare_semicolon() {
        let result = parse_line(";");
        if let Line::CommentOnly { indent, text } = result {
            assert_eq!(indent, 0);
            assert_eq!(text, "");
        } else {
            panic!("expected CommentOnly with empty text");
        }
    }

    #[test]
    fn parse_code_label_bare() {
        let result = parse_line("main:");
        if let Line::Statement {
            label: Some(lbl),
            body: None,
            comment: None,
        } = result
        {
            assert_eq!(lbl.name, "main");
            assert!(lbl.has_colon);
        } else {
            panic!("expected Statement with colon label");
        }
    }

    #[test]
    fn parse_code_label_with_body() {
        let lines = parse("main: mov rax, 0 ; zero");
        let [
            Line::Statement {
                label: Some(lbl),
                body: None,
                comment: None,
            },
            Line::Statement {
                label: None,
                body: Some(b),
                comment: Some(c),
            },
        ] = lines.as_slice()
        else {
            panic!("expected a label and an instruction, got {lines:?}");
        };
        assert_eq!(lbl.name, "main");
        assert!(lbl.has_colon);
        assert_eq!(b.mnemonic, "mov");
        assert_eq!(b.operands, vec!["rax", "0"]);
        assert_eq!(c, "zero");
    }

    #[test]
    fn parse_code_label_with_comment() {
        let result = parse_line("main: ; entry");
        if let Line::Statement {
            label: Some(lbl),
            body: None,
            comment: Some(c),
        } = result
        {
            assert_eq!(lbl.name, "main");
            assert_eq!(c, "entry");
        } else {
            panic!("expected Statement with label and comment");
        }
    }

    #[test]
    fn parse_indented_instruction_no_label() {
        let result = parse_line("    mov rax, rbx");
        if let Line::Statement {
            label: None,
            body: Some(b),
            comment: None,
        } = result
        {
            assert_eq!(b.mnemonic, "mov");
            assert_eq!(b.operands, vec!["rax", "rbx"]);
        } else {
            panic!("expected instruction without label");
        }
    }

    #[test]
    fn parse_indented_instruction_with_comment() {
        let result = parse_line("    ret ; return");
        if let Line::Statement {
            label: None,
            body: Some(b),
            comment: Some(c),
        } = result
        {
            assert_eq!(b.mnemonic, "ret");
            assert_eq!(c, "return");
        } else {
            panic!("expected instruction with comment");
        }
    }

    #[test]
    fn parse_section_directive() {
        let result = parse_line("section .text");
        if let Line::Statement {
            label: None,
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(b.mnemonic, "section");
            assert_eq!(b.operands, vec![".text"]);
            assert!(b.is_section_level());
        } else {
            panic!("expected section directive");
        }
    }

    #[test]
    fn parse_global_directive() {
        let result = parse_line("global main");
        if let Line::Statement {
            label: None,
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(b.mnemonic, "global");
            assert!(b.is_section_level());
        } else {
            panic!("expected global directive");
        }
    }

    #[test]
    fn parse_bits_directive_uppercased() {
        // BITS should be treated as section-level (after lowercasing)
        let result = parse_line("BITS 64");
        if let Line::Statement {
            label: None,
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(b.mnemonic, "bits");
            assert!(b.is_section_level());
        } else {
            panic!("expected bits directive");
        }
    }

    #[test]
    fn parse_extern_directive() {
        let result = parse_line("extern printf");
        if let Line::Statement {
            label: None,
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(b.mnemonic, "extern");
            assert!(b.is_section_level());
        } else {
            panic!("expected extern directive");
        }
    }

    #[test]
    fn parse_indented_data_definition() {
        // "msg db ..." indented → data label (no colon)
        let result = parse_line("    msg db \"Hello\", 0");
        if let Line::Statement {
            label: Some(lbl),
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(lbl.name, "msg");
            assert!(!lbl.has_colon);
            assert_eq!(b.mnemonic, "db");
        } else {
            panic!("expected data definition");
        }
    }

    #[test]
    fn parse_indented_equ_definition() {
        let result = parse_line("    msg_len equ $ - msg");
        if let Line::Statement {
            label: Some(lbl),
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(lbl.name, "msg_len");
            assert!(!lbl.has_colon);
            assert_eq!(b.mnemonic, "equ");
        } else {
            panic!("expected equ data definition");
        }
    }

    #[test]
    fn parse_indented_resb_definition() {
        let result = parse_line("    buf resb 64");
        if let Line::Statement {
            label: Some(lbl),
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(lbl.name, "buf");
            assert!(!lbl.has_colon);
            assert_eq!(b.mnemonic, "resb");
            assert_eq!(b.operands, vec!["64"]);
        } else {
            panic!("expected resb data definition");
        }
    }

    #[test]
    fn parse_inline_comment_not_in_string() {
        // semicolon inside string: not a comment
        let result = parse_line("    db \"hello; world\"");
        if let Line::Statement {
            comment: None,
            body: Some(b),
            ..
        } = result
        {
            assert_eq!(b.mnemonic, "db");
            assert_eq!(b.operands, vec!["\"hello; world\""]);
        } else {
            panic!("expected db with string containing semicolon, no comment");
        }
    }

    // --- parse (multi-line) ---

    #[test]
    fn parse_empty_source() {
        assert_eq!(parse("").len(), 0);
    }

    #[test]
    fn parse_two_lines() {
        let lines = parse("    mov rax, 0\n    ret\n");
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn parse_blank_line_in_source() {
        let lines = parse("    ret\n\n    ret\n");
        assert_eq!(lines.len(), 3);
        assert!(matches!(lines[1], Line::Blank));
    }
}
