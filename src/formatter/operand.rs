use super::util::rtrim;
use crate::parser::{brace_len, expansion_len, string_len};
use std::collections::HashSet;

const REGISTERS: &[&str] = &[
    "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rsp", "rbp", "r8", "r9", "r10", "r11", "r12", "r13",
    "r14", "r15", "eax", "ebx", "ecx", "edx", "esi", "edi", "esp", "ebp", "r8d", "r9d", "r10d",
    "r11d", "r12d", "r13d", "r14d", "r15d", "ax", "bx", "cx", "dx", "si", "di", "sp", "bp", "r8w",
    "r9w", "r10w", "r11w", "r12w", "r13w", "r14w", "r15w", "al", "bl", "cl", "dl", "sil", "dil",
    "spl", "bpl", "ah", "bh", "ch", "dh", "r8b", "r9b", "r10b", "r11b", "r12b", "r13b", "r14b",
    "r15b", "cs", "ds", "es", "fs", "gs", "ss", "cr0", "cr2", "cr3", "cr4", "cr8", "dr0", "dr1",
    "dr2", "dr3", "dr6", "dr7", "mm0", "mm1", "mm2", "mm3", "mm4", "mm5", "mm6", "mm7", "xmm0",
    "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7", "xmm8", "xmm9", "xmm10", "xmm11",
    "xmm12", "xmm13", "xmm14", "xmm15", "ymm0", "ymm1", "ymm2", "ymm3", "ymm4", "ymm5", "ymm6",
    "ymm7", "ymm8", "ymm9", "ymm10", "ymm11", "ymm12", "ymm13", "ymm14", "ymm15", "rip", "eip",
    "st0", "st1", "st2", "st3", "st4", "st5", "st6", "st7", "rel", "abs", "nosplit",
];

const SIZE_PREFIXES: &[&str] = &[
    "byte", "word", "dword", "qword", "tword", "oword", "yword", "zword", "short", "near", "far",
];

/// How the words of an operand are printed.
#[derive(Clone, Copy)]
struct Case<'a> {
    upper: bool,
    /// The macros that the file defines, in lower case.
    macros: &'a HashSet<String>,
}

impl Case<'_> {
    /// Whether `word`, with `rest` after it, can be the name of a macro. One
    /// from an included file can have the name of a register, so any word with
    /// arguments counts as a call.
    fn may_be_macro(self, word: &str, rest: &str) -> bool {
        rest.trim_start().starts_with('(') || self.macros.contains(&word.to_ascii_lowercase())
    }
}

pub(super) fn format_operands(
    operands: &[String],
    macros: &HashSet<String>,
    upper: bool,
) -> String {
    let case = Case { upper, macros };
    operands
        .iter()
        .map(|op| format_operand(op, case))
        .collect::<Vec<_>>()
        .join(", ")
        .trim_end()
        .to_string()
}

fn format_operand(s: &str, case: Case) -> String {
    let s = s.trim();
    let end = s.find(|c| !is_word_char(c) && c != '%').unwrap_or(s.len());
    let (first, rest) = s.split_at(end);
    if SIZE_PREFIXES.contains(&first.to_ascii_lowercase().as_str())
        && !rest.is_empty()
        && !case.macros.contains(&first.to_ascii_lowercase())
    {
        return format!(
            "{} {}",
            format_word(first, rest, case),
            format_operand(rest, case)
        );
    }
    format_operand_inner(s, case)
}

fn format_operand_inner(s: &str, case: Case) -> String {
    if s.starts_with('[') && s.ends_with(']') {
        return format!("[{}]", format_expr(&s[1..s.len() - 1], case));
    }
    let has_operator = s.chars().any(|c| matches!(c, '+' | '-' | '*' | '/'));
    if has_operator {
        format_expr(s, case)
    } else {
        format_word(s, "", case)
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '@' | '?' | '#' | '~')
}

/// The length of the name or number at the start of `s`. The sign in a
/// floating-point exponent, as in `1.5e+10`, is part of the number.
fn word_len(s: &str) -> usize {
    let run = |s: &str| s.find(|c| !is_word_char(c)).unwrap_or(s.len());
    let mut end = run(s);
    let word = s[..end].to_ascii_lowercase();
    let digits = word.trim_start_matches('$');
    let is_number = digits.starts_with(|c: char| c.is_ascii_digit());
    let is_hex = word.contains(['$', 'x', 'h']);
    let has_exponent = (word.ends_with('e') && !is_hex) || word.ends_with('p');
    if is_number && has_exponent && s[end..].starts_with(['+', '-']) {
        end += 1;
        end += run(&s[end..]);
    }
    end
}

/// The length of the name at the start of `s`, of which `len` is known. A name
/// can have expansions in it: `fs%{1}` is one name, and not the register.
fn pasted_len(s: &str, mut len: usize) -> usize {
    while let Some(more) = expansion_len(&s[len..]) {
        len += more;
        len += s[len..].find(|c| !is_word_char(c)).unwrap_or(s.len() - len);
    }
    len
}

/// Puts one space around each binary operator, and keeps the other spaces of
/// the source as one space each, because some of them matter: `x % 1` is a
/// remainder, and `x %1` holds a macro parameter.
fn format_expr(s: &str, case: Case) -> String {
    let mut result = String::new();
    let mut rest = s.trim();
    let mut gap = false;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() {
            gap = true;
            rest = rest.trim_start();
            continue;
        }
        let last = result.trim_end().chars().last();
        let after_value = last
            .is_some_and(|lc| is_word_char(lc) || matches!(lc, ')' | ']' | '}' | '\'' | '"' | '`'));
        let is_operator = match c {
            '+' | '-' => after_value,
            '*' | '/' => true,
            _ => false,
        };
        if is_operator {
            let len = if rest.starts_with("//") { 2 } else { 1 };
            rtrim(&mut result);
            result.push_str(&format!(" {} ", &rest[..len]));
            rest = rest[len..].trim_start();
            gap = false;
            continue;
        }
        let opens = matches!(last, None | Some('[' | '('));
        let closes = matches!(c, ']' | ')' | ',');
        if gap && !opens && !closes && !result.ends_with(' ') {
            result.push(' ');
        }
        gap = false;
        let len = match c {
            '%' if expansion_len(rest).is_some() => pasted_len(rest, 0),
            '"' | '\'' | '`' => string_len(rest),
            // A decorator such as `{rn-sae}`, or a macro's grouped argument.
            '{' => brace_len(rest),
            // `%+` and `%-1` in a macro, which the sign belongs to.
            '%' if rest[1..].starts_with(['+', '-']) => 2,
            _ if is_word_char(c) => pasted_len(rest, word_len(rest)),
            _ => c.len_utf8(),
        };
        let (token, after) = rest.split_at(len);
        if is_word_char(c) {
            result.push_str(&format_word(token, after, case));
        } else {
            result.push_str(token);
        }
        rest = after;
        if matches!(c, '+' | '-') {
            rest = rest.trim_start();
        }
    }
    result.trim().to_string()
}

/// Formats `word`, which has `rest` after it. The name of a macro keeps its case.
fn format_word(word: &str, rest: &str, case: Case) -> String {
    if case.may_be_macro(word, rest) {
        word.to_string()
    } else {
        format_token(word, case.upper)
    }
}

fn format_token(s: &str, upper: bool) -> String {
    let lower = s.to_lowercase();
    if REGISTERS.contains(&lower.as_str()) || SIZE_PREFIXES.contains(&lower.as_str()) {
        if upper { lower.to_uppercase() } else { lower }
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn format_operands(operands: &[String], upper: bool) -> String {
        super::format_operands(operands, &HashSet::new(), upper)
    }

    // --- format_token ---

    #[test]
    fn token_register_lowercased() {
        assert_eq!(format_token("RAX", false), "rax");
    }

    #[test]
    fn token_already_lowercase_register() {
        assert_eq!(format_token("rax", false), "rax");
    }

    #[test]
    fn token_non_register_symbol_preserved() {
        assert_eq!(format_token("MyLabel", false), "MyLabel");
    }

    #[test]
    fn token_size_prefix_lowercased() {
        assert_eq!(format_token("BYTE", false), "byte");
    }

    #[test]
    fn token_number_unchanged() {
        assert_eq!(format_token("42", false), "42");
    }

    #[test]
    fn token_hex_lowercase_unchanged() {
        assert_eq!(format_token("0xff", false), "0xff");
    }

    #[test]
    fn token_register_uppercased() {
        assert_eq!(format_token("rax", true), "RAX");
    }

    #[test]
    fn token_size_prefix_uppercased() {
        assert_eq!(format_token("byte", true), "BYTE");
    }

    #[test]
    fn token_non_register_symbol_preserved_upper() {
        assert_eq!(format_token("MyLabel", true), "MyLabel");
    }

    // --- format_operands ---

    #[test]
    fn operands_empty_list() {
        assert_eq!(format_operands(&[], false), "");
    }

    #[test]
    fn operands_single_register() {
        assert_eq!(format_operands(&ops(&["rax"]), false), "rax");
    }

    #[test]
    fn operands_two_registers() {
        assert_eq!(format_operands(&ops(&["rax", "rbx"]), false), "rax, rbx");
    }

    #[test]
    fn operands_three_items() {
        assert_eq!(
            format_operands(&ops(&["rax", "rbx", "rcx"]), false),
            "rax, rbx, rcx"
        );
    }

    #[test]
    fn operands_uppercase_register_lowercased() {
        assert_eq!(format_operands(&ops(&["RAX", "RBX"]), false), "rax, rbx");
    }

    #[test]
    fn operands_non_register_symbol_preserved() {
        assert_eq!(format_operands(&ops(&["MyLabel"]), false), "MyLabel");
    }

    #[test]
    fn operands_registers_uppercased() {
        assert_eq!(format_operands(&ops(&["rax", "rbx"]), true), "RAX, RBX");
    }

    #[test]
    fn operands_non_register_symbol_preserved_upper() {
        assert_eq!(format_operands(&ops(&["MyLabel"]), true), "MyLabel");
    }

    // --- size prefix ---

    #[test]
    fn operands_size_prefix_byte() {
        assert_eq!(format_operands(&ops(&["byte [rax]"]), false), "byte [rax]");
    }

    #[test]
    fn operands_size_prefix_qword() {
        assert_eq!(
            format_operands(&ops(&["qword [rbp - 8]"]), false),
            "qword [rbp - 8]"
        );
    }

    #[test]
    fn operands_size_prefix_uppercase_lowercased() {
        assert_eq!(format_operands(&ops(&["BYTE [RAX]"]), false), "byte [rax]");
    }

    #[test]
    fn operands_size_prefix_uppercased() {
        assert_eq!(format_operands(&ops(&["byte [rax]"]), true), "BYTE [RAX]");
    }

    // --- memory references ---

    #[test]
    fn operands_plain_memory_ref() {
        assert_eq!(format_operands(&ops(&["[rax]"]), false), "[rax]");
    }

    #[test]
    fn operands_memory_arithmetic_adds_spaces() {
        assert_eq!(format_operands(&ops(&["[rbp-8]"]), false), "[rbp - 8]");
    }

    #[test]
    fn operands_memory_multiplication() {
        assert_eq!(
            format_operands(&ops(&["[rax+rbx*4]"]), false),
            "[rax + rbx * 4]"
        );
    }

    #[test]
    fn operands_memory_complex_expression() {
        assert_eq!(format_operands(&ops(&["[rbp - 8]"]), false), "[rbp - 8]");
    }

    #[test]
    fn operands_unary_minus() {
        assert_eq!(format_operands(&ops(&["-1"]), false), "-1");
    }

    #[test]
    fn operands_memory_ref_uppercased() {
        assert_eq!(format_operands(&ops(&["[rbp - 8]"]), true), "[RBP - 8]");
    }

    // --- adjacent tokens in memory (rel, abs, nosplit) ---

    #[test]
    fn operands_rel_keyword_space_preserved() {
        assert_eq!(format_operands(&ops(&["[rel msg]"]), false), "[rel msg]");
    }

    #[test]
    fn operands_abs_keyword_space_preserved() {
        assert_eq!(
            format_operands(&ops(&["[abs label]"]), false),
            "[abs label]"
        );
    }

    #[test]
    fn operands_rel_keyword_uppercased() {
        assert_eq!(format_operands(&ops(&["[rel msg]"]), true), "[REL msg]");
    }

    // --- string literals ---

    #[test]
    fn operands_double_quoted_string() {
        assert_eq!(format_operands(&ops(&["\"Hello\""]), false), "\"Hello\"");
    }

    #[test]
    fn operands_string_with_uppercase_not_changed() {
        assert_eq!(format_operands(&ops(&["\"HELLO\""]), false), "\"HELLO\"");
    }

    // --- expressions ---

    fn check(input: &str, expected: &str) {
        assert_eq!(format_operands(&ops(&[input]), false), expected);
        assert_eq!(format_operands(&ops(&[expected]), false), expected);
    }

    #[test]
    fn operands_size_prefix_is_a_whole_word() {
        check("near_f", "near_f");
        check("byte_count", "byte_count");
        check("byte[RAX]", "byte [rax]");
        check("word", "word");
        check("word-1", "word -1");
    }

    #[test]
    fn operands_signed_operators_stay_whole() {
        check("7//2", "7 // 2");
        check("-7 %% 2", "-7 %% 2");
        check("7 %% -2", "7 %% -2");
        check("7 * -2", "7 * -2");
    }

    #[test]
    fn operands_spaces_around_percent_are_kept() {
        // NASM reads `x %1` as a macro parameter, and `x % 1` as a remainder.
        check("x % 1+2", "x % 1 + 2");
        check("x-%1", "x - %1");
        check("a%+b", "a%+b");
    }

    #[test]
    fn operands_exponents_stay_whole() {
        check("1.5e+1", "1.5e+1");
        check("-1E-10", "-1E-10");
        check("0x1.8p-3", "0x1.8p-3");
        check("$1.0p+1", "$1.0p+1");
        // These are hexadecimal integers, so the sign is an operator.
        check("0x1e+5", "0x1e + 5");
        check("1eh-5", "1eh - 5");
    }

    #[test]
    fn operands_macro_calls_keep_their_case() {
        check("ABS(5-1)", "ABS(5 - 1)");
        check("ABS (5-1)", "ABS (5 - 1)");
        check("[AX(2)+RBX]", "[AX(2) + rbx]");
        check("BYTE(3)", "BYTE (3)");
        assert_eq!(format_operands(&ops(&["abs(5-1)"]), true), "abs(5 - 1)");
    }

    #[test]
    fn operands_macros_of_the_file_keep_their_case() {
        let macros = HashSet::from(["word".to_string(), "ax".to_string()]);
        let format = |s: &str, upper| super::format_operands(&ops(&[s]), &macros, upper);
        assert_eq!(format("WORD*4", false), "WORD * 4");
        assert_eq!(format("WORD(4)", false), "WORD(4)");
        assert_eq!(format("AX", false), "AX");
        assert_eq!(format("[ax+rbx]", true), "[ax + RBX]");
    }

    #[test]
    fn operands_backslash_escapes_only_in_backquotes() {
        check(r#"("\")+"a-b""#, r#"("\") + "a-b""#);
        check(r"`\`-`+1", r"`\`-` + 1");
    }
}
