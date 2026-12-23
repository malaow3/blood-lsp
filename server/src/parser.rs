use tower_lsp::lsp_types::{FoldingRange, FoldingRangeKind, Range, SymbolKind};

use crate::text::LineIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    DocComment,
    Comment,
    String,
    Number,
    Bool,
    Keyword,
    TypeBuiltin,
    Attribute,
    Ident,
    RawIdent,
    Operator,
    Punct,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclKind {
    Function,
    Method,
    Struct,
    Enum,
    Variant,
    Field,
    Trait,
    Impl,
    TypeAlias,
    Const,
    Service,
    Layer,
    Bundle,
    Test,
    Local,
    Param,
}

impl DeclKind {
    pub fn to_lsp_symbol_kind(self) -> SymbolKind {
        match self {
            DeclKind::Function => SymbolKind::FUNCTION,
            DeclKind::Method => SymbolKind::METHOD,
            DeclKind::Struct => SymbolKind::STRUCT,
            DeclKind::Enum => SymbolKind::ENUM,
            DeclKind::Variant => SymbolKind::ENUM_MEMBER,
            DeclKind::Field => SymbolKind::FIELD,
            DeclKind::Trait => SymbolKind::INTERFACE,
            DeclKind::Impl => SymbolKind::CLASS,
            DeclKind::TypeAlias => SymbolKind::TYPE_PARAMETER,
            DeclKind::Const => SymbolKind::CONSTANT,
            DeclKind::Service => SymbolKind::INTERFACE,
            DeclKind::Layer | DeclKind::Bundle => SymbolKind::MODULE,
            DeclKind::Test => SymbolKind::FUNCTION,
            DeclKind::Local | DeclKind::Param => SymbolKind::VARIABLE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParamDecl {
    pub name: String,
    pub modifier: Option<String>, // "mut" | "move" | "view"
    pub ty: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub name: String,
    pub ty: String,
    pub visibility: Option<String>,
    pub default_value: Option<String>,
    pub doc: Option<String>,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct VariantDecl {
    pub name: String,
    pub payload: Option<String>,
    pub doc: Option<String>,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct Decl {
    pub name: String,
    /// For `Type.method` declarations, `receiver_type` is `Some("Type")` and `name` is `"method"`.
    pub receiver_type: Option<String>,
    pub namespace: Option<String>,
    pub kind: DeclKind,
    pub visibility: Option<String>,
    pub signature: String,
    pub params: Vec<ParamDecl>,
    pub return_type: Option<String>,
    pub needs: Vec<String>,
    pub fails: Vec<String>,
    pub fields: Vec<FieldDecl>,
    pub variants: Vec<VariantDecl>,
    pub doc: Option<String>,
    pub start: usize,
    pub end: usize,
    pub name_start: usize,
    pub name_end: usize,
}

#[derive(Debug, Clone)]
pub struct LocalBinding {
    pub name: String,
    pub explicit_type: Option<String>,
    pub inferred_type: Option<String>,
    /// Destructuring applied to `rhs_expr` before this binding receives its
    /// value: `some`, `ok`, `err`, `field:<name>`, or `tuple:<index>`.
    /// `None` for a plain `let name = expr` (value used as-is).
    pub pattern: Option<String>,
    pub rhs_expr: String,
    pub start: usize,
    pub end: usize,
    pub name_start: usize,
    pub name_end: usize,
    pub scope_start: usize,
    pub scope_end: usize,
}

#[derive(Debug, Clone)]
pub struct CallSite {
    pub callee: String,
    pub receiver: Option<String>,
    pub args: Vec<CallArg>,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub text: String,
    pub has_mut: bool,
    pub has_move: bool,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct IdentOccurrence {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub is_write: bool,
    pub is_member: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedDoc {
    pub namespace: Option<String>,
    pub tokens: Vec<Token>,
    pub decls: Vec<Decl>,
    pub locals: Vec<LocalBinding>,
    pub calls: Vec<CallSite>,
    pub occurrences: Vec<IdentOccurrence>,
    pub folding_ranges: Vec<FoldingRange>,
    pub line_index: LineIndex,
}

pub const BLOOD_KEYWORDS: &[&str] = &[
    "namespace",
    "pub",
    "priv",
    "struct",
    "enum",
    "const",
    "test",
    "prop",
    "trait",
    "impl",
    "type",
    "service",
    "shareable",
    "extern",
    "default",
    "layer",
    "bundle",
    "linear",
    "dyn",
    "requires",
    "ensures",
    "needs",
    "fails",
    "where",
    "let",
    "mut",
    "move",
    "view",
    "is",
    "in",
    "from",
    "catch",
    "provide",
    "defer",
    "errdefer",
    "fn",
    "if",
    "else",
    "match",
    "loop",
    "while",
    "for",
    "continue",
    "return",
    "break",
    "try",
    "assert",
    "fail",
    "scope",
    "fork",
    "all",
    "race",
    "race_ok",
    "with_timeout",
];

pub const BLOOD_SCALAR_TYPES: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f16",
    "f32", "f64", "bool", "str", "char", "Self", "simd", "buf",
];

pub fn is_keyword(s: &str) -> bool {
    BLOOD_KEYWORDS.contains(&s)
}

pub fn is_scalar_type(s: &str) -> bool {
    BLOOD_SCALAR_TYPES.contains(&s)
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        let b = bytes[i];

        // Skip whitespace
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Shebang at start of file
        if i == 0 && src.starts_with("#!") {
            let start = i;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Comment,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Line & doc comments (`//` and `///`, Blood has no `/* */`)
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let start = i;
            let is_doc =
                i + 2 < len && bytes[i + 2] == b'/' && (i + 3 >= len || bytes[i + 3] != b'/');
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            tokens.push(Token {
                kind: if is_doc {
                    TokenKind::DocComment
                } else {
                    TokenKind::Comment
                },
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Raw strings `r"..."` or `r#"..."#`
        if b == b'r' {
            if let Some(end) = scan_raw_string(bytes, i) {
                tokens.push(Token {
                    kind: TokenKind::String,
                    start: i,
                    end,
                    text: src[i..end].to_string(),
                });
                i = end;
                continue;
            }
            // Raw identifier `r#ident`
            if i + 2 < len && bytes[i + 1] == b'#' && is_ident_start_byte(bytes[i + 2]) {
                let start = i;
                i += 2;
                while i < len && is_ident_continue_byte(bytes[i]) {
                    i += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::RawIdent,
                    start,
                    end: i,
                    text: src[start..i].to_string(),
                });
                continue;
            }
        }

        // Byte/C string literals `b"..."`, `c"..."`
        if (b == b'b' || b == b'c') && i + 1 < len && bytes[i + 1] == b'"' {
            let start = i;
            i = scan_quoted_string(bytes, i + 1);
            tokens.push(Token {
                kind: TokenKind::String,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Block strings `"""..."""` or regular strings `"..."`
        if b == b'"' {
            let start = i;
            if i + 2 < len && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                i += 3;
                while i + 2 < len {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(len);
                        continue;
                    }
                    if bytes[i] == b'"' && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                        i += 3;
                        break;
                    }
                    i += 1;
                }
            } else {
                i = scan_quoted_string(bytes, i);
            }
            tokens.push(Token {
                kind: TokenKind::String,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Char literal `'a'`
        if b == b'\'' {
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == b'\'' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    break;
                }
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::String,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Attributes `@derive`, `@overflow`, `@budget`, `@ptr`, `@export`
        if b == b'@' && i + 1 < len && is_ident_start_byte(bytes[i + 1]) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue_byte(bytes[i]) {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Attribute,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Numbers (`0x`, `0b`, `0o`, decimal, floats, typed suffixes like `0u64`, `1_024i64`)
        if b.is_ascii_digit() {
            let start = i;
            if b == b'0'
                && i + 1 < len
                && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            {
                i += 2;
                while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
            } else {
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
                if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                }
                if i < len && matches!(bytes[i], b'e' | b'E') {
                    let save = i;
                    i += 1;
                    if i < len && matches!(bytes[i], b'+' | b'-') {
                        i += 1;
                    }
                    if i < len && bytes[i].is_ascii_digit() {
                        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                            i += 1;
                        }
                    } else {
                        i = save;
                    }
                }
            }
            // Optional scalar suffix (`u64`, `i32`, `f64`, etc.)
            while i < len && is_ident_continue_byte(bytes[i]) {
                i += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Number,
                start,
                end: i,
                text: src[start..i].to_string(),
            });
            continue;
        }

        // Identifiers, keywords, booleans, built-in scalar types
        if is_ident_start_byte(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue_byte(bytes[i]) {
                i += 1;
            }
            let word = &src[start..i];
            let kind = if word == "true" || word == "false" {
                TokenKind::Bool
            } else if is_keyword(word) {
                TokenKind::Keyword
            } else if is_scalar_type(word) {
                TokenKind::TypeBuiltin
            } else {
                TokenKind::Ident
            };
            tokens.push(Token {
                kind,
                start,
                end: i,
                text: word.to_string(),
            });
            continue;
        }

        // Multi-char operators & punctuation
        let start = i;
        let rest = &src[i..];
        let matched_op = [
            "..=", "...", "<<=", ">>=", "->", "=>", "==", "!=", "<=", ">=", "<<", ">>", "&&", "||",
            "??", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "..", "::",
        ]
        .iter()
        .find(|op| rest.starts_with(**op));

        if let Some(op) = matched_op {
            i += op.len();
            tokens.push(Token {
                kind: if *op == "::" {
                    TokenKind::Punct
                } else {
                    TokenKind::Operator
                },
                start,
                end: i,
                text: (*op).to_string(),
            });
            continue;
        }

        // Single-char punctuation / operator
        let ch = rest.chars().next().unwrap();
        i += ch.len_utf8();
        let kind = match ch {
            '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '.' => TokenKind::Punct,
            _ => TokenKind::Operator,
        };
        tokens.push(Token {
            kind,
            start,
            end: i,
            text: ch.to_string(),
        });
    }

    tokens
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_quoted_string(bytes: &[u8], start_quote: usize) -> usize {
    let mut i = start_quote + 1;
    let len = bytes.len();
    while i < len {
        if bytes[i] == b'\\' {
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == b'"' {
            return i + 1;
        }
        if bytes[i] == b'\n' {
            return i;
        }
        i += 1;
    }
    len
}

fn scan_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let mut i = start + 1;
    let mut hashes = 0usize;
    while i < len && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if i >= len || bytes[i] != b'"' {
        return None;
    }
    i += 1;
    while i < len {
        if bytes[i] == b'"' {
            let mut h = 0;
            let mut j = i + 1;
            while h < hashes && j < len && bytes[j] == b'#' {
                h += 1;
                j += 1;
            }
            if h == hashes {
                return Some(j);
            }
        }
        i += 1;
    }
    Some(len)
}

/// Parse a Blood source document into declarations, locals, calls, occurrences, and folding ranges.
pub fn parse_document(src: &str) -> ParsedDoc {
    let line_index = LineIndex::new(src);
    let tokens = tokenize(src);

    // Filter out non-doc comments for structural parsing while keeping indices into `tokens`
    let code_indices: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t.kind, TokenKind::Comment | TokenKind::DocComment))
        .map(|(i, _)| i)
        .collect();

    let mut namespace: Option<String> = None;
    let mut decls = Vec::new();
    let mut locals = Vec::new();
    let mut calls = Vec::new();

    // Precompute matching `{ ... }` spans for all code tokens
    let brace_matches = compute_brace_matches(&tokens, &code_indices);

    // Collect folding ranges from matched braces and consecutive comment blocks
    let folding_ranges =
        collect_folding_ranges(src, &tokens, &code_indices, &brace_matches, &line_index);

    // Walk top-level & impl-level declarations
    let mut ci = 0usize;
    let mut brace_depth = 0i32;
    let mut impl_stack: Vec<(i32, String)> = Vec::new();
    let mut scope_stack: Vec<(usize, usize)> = vec![(0, src.len())];

    while ci < code_indices.len() {
        let ti = code_indices[ci];
        let tok = &tokens[ti];

        if tok.text == "{" {
            brace_depth += 1;
            if let Some(&close_ci) = brace_matches.get(&ci) {
                let close_ti = code_indices[close_ci];
                scope_stack.push((tok.start, tokens[close_ti].end));
            }
            ci += 1;
            continue;
        }
        if tok.text == "}" {
            brace_depth = (brace_depth - 1).max(0);
            if scope_stack.len() > 1 {
                scope_stack.pop();
            }
            while impl_stack.last().is_some_and(|(d, _)| *d > brace_depth) {
                impl_stack.pop();
            }
            ci += 1;
            continue;
        }

        // `namespace foo.bar`
        if brace_depth == 0 && tok.kind == TokenKind::Keyword && tok.text == "namespace" {
            let mut j = ci + 1;
            let mut parts = Vec::new();
            while j < code_indices.len() {
                let t = &tokens[code_indices[j]];
                if matches!(
                    t.kind,
                    TokenKind::Ident | TokenKind::RawIdent | TokenKind::Keyword
                ) && !is_decl_starter(&t.text)
                {
                    parts.push(t.text.clone());
                    j += 1;
                    if j < code_indices.len() && tokens[code_indices[j]].text == "." {
                        j += 1;
                        continue;
                    }
                    break;
                } else {
                    break;
                }
            }
            if !parts.is_empty() {
                namespace = Some(parts.join("."));
            }
            ci = j;
            continue;
        }

        // Check for top-level or impl-member declarations
        let in_impl = impl_stack.last().is_some_and(|(d, _)| *d == brace_depth);
        if brace_depth == 0 || in_impl {
            let decl_start_ci = ci;
            let mut j = ci;

            // Skip leading attributes `@derive(...)`
            while j < code_indices.len() && tokens[code_indices[j]].kind == TokenKind::Attribute {
                j += 1;
                if j < code_indices.len() && tokens[code_indices[j]].text == "(" {
                    j = skip_balanced(&tokens, &code_indices, j, "(", ")");
                }
            }

            // Optional visibility `pub` / `priv`
            let mut visibility = None;
            if j < code_indices.len()
                && matches!(tokens[code_indices[j]].text.as_str(), "pub" | "priv")
            {
                visibility = Some(tokens[code_indices[j]].text.clone());
                j += 1;
            }

            // Optional modifiers (`linear`, `shareable`, `extern`, `default`)
            while j < code_indices.len()
                && matches!(
                    tokens[code_indices[j]].text.as_str(),
                    "linear" | "shareable" | "extern" | "default"
                )
            {
                j += 1;
            }

            if j < code_indices.len() {
                let kw = tokens[code_indices[j]].text.as_str();
                let doc = collect_preceding_doc(&tokens, code_indices[decl_start_ci]);
                let start_byte = tokens[code_indices[decl_start_ci]].start;
                let current_impl_ty = impl_stack.last().map(|(_, ty)| ty.clone());

                match kw {
                    "fn" => {
                        if let Some((decl, next_ci)) = parse_fn_decl(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            visibility,
                            doc,
                            namespace.clone(),
                            current_impl_ty,
                        ) {
                            decls.push(decl);
                            // Step into body to collect locals and calls rather than jumping past it
                            ci = next_ci;
                            continue;
                        }
                    }
                    "struct" => {
                        if let Some((decl, next_ci)) = parse_struct_decl(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            visibility,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            ci = next_ci;
                            continue;
                        }
                    }
                    "enum" => {
                        if let Some((decl, next_ci)) = parse_enum_decl(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            visibility,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            ci = next_ci;
                            continue;
                        }
                    }
                    "trait" | "service" | "layer" | "bundle" => {
                        let kind = match kw {
                            "trait" => DeclKind::Trait,
                            "service" => DeclKind::Service,
                            "layer" => DeclKind::Layer,
                            _ => DeclKind::Bundle,
                        };
                        if let Some((decl, next_ci)) = parse_simple_named_block_decl(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            kind,
                            visibility,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            ci = next_ci;
                            continue;
                        }
                    }
                    "impl" if brace_depth == 0 => {
                        if let Some((decl, target_ty, open_brace_ci)) = parse_impl_header(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            if let Some(open_ci) = open_brace_ci {
                                impl_stack.push((brace_depth + 1, target_ty));
                                ci = open_ci;
                                continue;
                            }
                        }
                    }
                    "type" | "const" => {
                        let kind = if kw == "type" {
                            DeclKind::TypeAlias
                        } else {
                            DeclKind::Const
                        };
                        if let Some((decl, next_ci)) = parse_line_decl(
                            src,
                            &tokens,
                            &code_indices,
                            j,
                            start_byte,
                            kind,
                            visibility,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            ci = next_ci;
                            continue;
                        }
                    }
                    "test" | "prop" if brace_depth == 0 => {
                        if let Some((decl, open_brace_ci)) = parse_test_decl(
                            src,
                            &tokens,
                            &code_indices,
                            &brace_matches,
                            j,
                            start_byte,
                            doc,
                            namespace.clone(),
                        ) {
                            decls.push(decl);
                            if let Some(open_ci) = open_brace_ci {
                                ci = open_ci;
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Local `let` bindings inside function / test bodies
        if brace_depth > 0 && tok.kind == TokenKind::Keyword && tok.text == "let" {
            locals.extend(parse_let_binding(
                src,
                &tokens,
                &code_indices,
                ci,
                *scope_stack.last().unwrap(),
            ));
        }

        // `for x in xs { ... }` bindings
        if brace_depth > 0 && tok.kind == TokenKind::Keyword && tok.text == "for" {
            locals.extend(parse_for_binding(
                src,
                &tokens,
                &code_indices,
                ci,
                *scope_stack.last().unwrap(),
                &brace_matches,
            ));
        }

        // `Pattern => expr` bindings: match/catch arms destructured, brace
        // closures `{ x => ... }` get parameter bindings instead - the
        // enclosing brace kind decides which (a closure brace is a Block,
        // a match/catch brace is not).
        if brace_depth > 0 && tok.text == "=>" {
            if enclosing_is_match_or_catch(&tokens, &code_indices, ci) {
                locals.extend(parse_match_arm_bindings(
                    src,
                    &tokens,
                    &code_indices,
                    ci,
                    *scope_stack.last().unwrap(),
                ));
            } else {
                locals.extend(parse_closure_binding(
                    src,
                    &tokens,
                    &code_indices,
                    ci,
                    &brace_matches,
                ));
            }
        }

        // Legacy pipe closures `|x: T| -> R { ... }` parameter bindings
        if brace_depth > 0 && tok.text == "|" {
            locals.extend(parse_pipe_closure_binding(
                src,
                &tokens,
                &code_indices,
                ci,
                *scope_stack.last().unwrap(),
                &brace_matches,
            ));
        }

        // Function / method call sites `foo(...)` or `obj.bar(...)`
        if matches!(tok.kind, TokenKind::Ident | TokenKind::RawIdent) && ci + 1 < code_indices.len()
        {
            let mut paren_ci = ci + 1;
            // Optional generic args `foo<T>(...)`
            if tokens[code_indices[paren_ci]].text == "<" {
                let after_gen = skip_balanced(&tokens, &code_indices, paren_ci, "<", ">");
                if after_gen < code_indices.len() && tokens[code_indices[after_gen]].text == "(" {
                    paren_ci = after_gen;
                }
            }
            if paren_ci < code_indices.len() && tokens[code_indices[paren_ci]].text == "(" {
                // Skip declaration headers (`fn foo(...)`)
                let is_fn_def = ci > 0 && tokens[code_indices[ci - 1]].text == "fn";
                if !is_fn_def {
                    if let Some(call) = parse_call_site(src, &tokens, &code_indices, ci, paren_ci) {
                        calls.push(call);
                    }
                }
            }
        }

        ci += 1;
    }

    let occurrences = collect_occurrences(&tokens, &code_indices);

    ParsedDoc {
        namespace,
        tokens,
        decls,
        locals,
        calls,
        occurrences,
        folding_ranges,
        line_index,
    }
}

fn is_decl_starter(word: &str) -> bool {
    matches!(
        word,
        "pub"
            | "priv"
            | "fn"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "type"
            | "const"
            | "test"
            | "prop"
            | "service"
            | "layer"
            | "bundle"
            | "extern"
            | "linear"
            | "shareable"
    )
}

fn compute_brace_matches(
    tokens: &[Token],
    code_indices: &[usize],
) -> std::collections::HashMap<usize, usize> {
    let mut map = std::collections::HashMap::new();
    let mut stack = Vec::new();
    for (ci, &ti) in code_indices.iter().enumerate() {
        match tokens[ti].text.as_str() {
            "{" => stack.push(ci),
            "}" => {
                if let Some(open_ci) = stack.pop() {
                    map.insert(open_ci, ci);
                }
            }
            _ => {}
        }
    }
    map
}

fn collect_folding_ranges(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    line_index: &LineIndex,
) -> Vec<FoldingRange> {
    let mut ranges = Vec::new();
    for (&open_ci, &close_ci) in brace_matches {
        let start_line = line_index
            .offset_to_position(src, tokens[code_indices[open_ci]].start)
            .line;
        let end_line = line_index
            .offset_to_position(src, tokens[code_indices[close_ci]].end)
            .line;
        if end_line > start_line {
            ranges.push(FoldingRange {
                start_line,
                start_character: None,
                end_line,
                end_character: None,
                kind: Some(FoldingRangeKind::Region),
                collapsed_text: None,
            });
        }
    }

    // Group consecutive comment lines into comment fold ranges
    let mut run_start: Option<u32> = None;
    let mut run_end: Option<u32> = None;
    for tok in tokens {
        if matches!(tok.kind, TokenKind::Comment | TokenKind::DocComment) {
            let line = line_index.offset_to_position(src, tok.start).line;
            match (run_start, run_end) {
                (Some(_), Some(prev)) if line == prev + 1 => {
                    run_end = Some(line);
                }
                (Some(s), Some(e)) => {
                    if e > s {
                        ranges.push(FoldingRange {
                            start_line: s,
                            start_character: None,
                            end_line: e,
                            end_character: None,
                            kind: Some(FoldingRangeKind::Comment),
                            collapsed_text: None,
                        });
                    }
                    run_start = Some(line);
                    run_end = Some(line);
                }
                _ => {
                    run_start = Some(line);
                    run_end = Some(line);
                }
            }
        }
    }
    if let (Some(s), Some(e)) = (run_start, run_end) {
        if e > s {
            ranges.push(FoldingRange {
                start_line: s,
                start_character: None,
                end_line: e,
                end_character: None,
                kind: Some(FoldingRangeKind::Comment),
                collapsed_text: None,
            });
        }
    }

    ranges.sort_by_key(|r| (r.start_line, r.end_line));
    ranges
}

fn skip_balanced(
    tokens: &[Token],
    code_indices: &[usize],
    start_ci: usize,
    open: &str,
    close: &str,
) -> usize {
    let mut depth = 0i32;
    let mut ci = start_ci;
    while ci < code_indices.len() {
        let text = tokens[code_indices[ci]].text.as_str();
        if text == open {
            depth += 1;
        } else if text == close {
            depth -= 1;
            if depth <= 0 {
                return ci + 1;
            }
        }
        ci += 1;
    }
    ci
}

fn collect_preceding_doc(tokens: &[Token], first_token_idx: usize) -> Option<String> {
    if first_token_idx == 0 {
        return None;
    }
    let mut lines = Vec::new();
    let mut i = first_token_idx;
    while i > 0 {
        i -= 1;
        match tokens[i].kind {
            TokenKind::DocComment => {
                let cleaned = tokens[i]
                    .text
                    .strip_prefix("///")
                    .unwrap_or(&tokens[i].text)
                    .trim_start_matches(' ');
                lines.push(cleaned.to_string());
            }
            TokenKind::Comment => continue,
            _ => break,
        }
    }
    if lines.is_empty() {
        None
    } else {
        lines.reverse();
        Some(lines.join("\n"))
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_fn_decl(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    fn_ci: usize,
    start_byte: usize,
    visibility: Option<String>,
    doc: Option<String>,
    namespace: Option<String>,
    current_impl_ty: Option<String>,
) -> Option<(Decl, usize)> {
    let mut j = fn_ci + 1;
    if j >= code_indices.len() {
        return None;
    }

    // Handle `fn name(...)` or Blood method syntax `fn Type.method(...)`
    let first_tok = &tokens[code_indices[j]];
    if !matches!(
        first_tok.kind,
        TokenKind::Ident | TokenKind::RawIdent | TokenKind::TypeBuiltin
    ) {
        return None;
    }
    let mut receiver_type = current_impl_ty;
    let mut name_tok = first_tok;
    j += 1;
    if j + 1 < code_indices.len() && tokens[code_indices[j]].text == "." {
        receiver_type = Some(first_tok.text.clone());
        j += 1;
        name_tok = &tokens[code_indices[j]];
        j += 1;
    }

    // Optional generic params `<T, U>`
    if j < code_indices.len() && tokens[code_indices[j]].text == "<" {
        j = skip_balanced(tokens, code_indices, j, "<", ">");
    }

    // Parameter list `(...)`
    if j >= code_indices.len() || tokens[code_indices[j]].text != "(" {
        return None;
    }
    let params_open_ci = j;
    let params_after_ci = skip_balanced(tokens, code_indices, params_open_ci, "(", ")");
    let params = parse_params(
        src,
        tokens,
        code_indices,
        params_open_ci + 1,
        params_after_ci.saturating_sub(1),
    );

    // Scan return type, `needs { ... }`, `fails { ... }`, `requires ...`, `ensures ...` until `{` or newline/`;`
    let mut k = params_after_ci;
    let mut return_type = None;
    let mut needs = Vec::new();
    let mut fails = Vec::new();
    let mut body_open_ci = None;

    while k < code_indices.len() {
        let t = &tokens[code_indices[k]];
        if t.text == "{" {
            body_open_ci = Some(k);
            break;
        }
        if t.text == ";" {
            break;
        }
        if t.text == "->" {
            let ret_start = k + 1;
            let mut r = ret_start;
            let mut angle = 0i32;
            let mut paren = 0i32;
            while r < code_indices.len() {
                let rt = &tokens[code_indices[r]].text;
                if rt == "<" {
                    angle += 1;
                } else if rt == ">" && angle > 0 {
                    angle -= 1;
                } else if rt == "(" {
                    paren += 1;
                } else if rt == ")" && paren > 0 {
                    paren -= 1;
                } else if angle == 0
                    && paren == 0
                    && matches!(
                        rt.as_str(),
                        "{" | ";" | "needs" | "fails" | "requires" | "ensures" | "where"
                    )
                {
                    break;
                }
                r += 1;
            }
            if r > ret_start {
                let s_off = tokens[code_indices[ret_start]].start;
                let e_off = tokens[code_indices[r - 1]].end;
                return_type = Some(src[s_off..e_off].trim().to_string());
            }
            k = r;
            continue;
        }
        if t.text == "needs" || t.text == "fails" {
            let is_needs = t.text == "needs";
            k += 1;
            if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
                let close = skip_balanced(tokens, code_indices, k, "{", "}");
                let inner_start = tokens[code_indices[k]].end;
                let inner_end = tokens[code_indices[close.saturating_sub(1)]].start;
                if inner_end >= inner_start {
                    let items: Vec<String> = src[inner_start..inner_end]
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if is_needs {
                        needs = items;
                    } else {
                        fails = items;
                    }
                }
                k = close;
                continue;
            }
        }
        if t.text == "ensures" {
            k += 1;
            if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
                k = skip_balanced(tokens, code_indices, k, "{", "}");
                continue;
            }
        }
        // Stop on a new top-level declaration starter (for trait signatures without body)
        if k > params_after_ci && is_decl_starter(&t.text) && t.text != "default" {
            break;
        }
        k += 1;
    }

    let sig_end_byte = if let Some(open_ci) = body_open_ci {
        tokens[code_indices[open_ci]].start
    } else if k > fn_ci {
        tokens[code_indices[k - 1]].end
    } else {
        name_tok.end
    };
    let signature = collapse_ws(src[start_byte..sig_end_byte].trim());

    let end_byte = if let Some(open_ci) = body_open_ci {
        brace_matches
            .get(&open_ci)
            .map(|&c| tokens[code_indices[c]].end)
            .unwrap_or(sig_end_byte)
    } else {
        sig_end_byte
    };

    let kind = if receiver_type.is_some() {
        DeclKind::Method
    } else {
        DeclKind::Function
    };

    let decl = Decl {
        name: name_tok.text.clone(),
        receiver_type,
        namespace,
        kind,
        visibility,
        signature,
        params,
        return_type,
        needs,
        fails,
        fields: Vec::new(),
        variants: Vec::new(),
        doc,
        start: start_byte,
        end: end_byte,
        name_start: name_tok.start,
        name_end: name_tok.end,
    };

    let next_ci = body_open_ci.unwrap_or(k);
    Some((decl, next_ci))
}

fn parse_params(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    start_ci: usize,
    end_ci: usize,
) -> Vec<ParamDecl> {
    let mut params = Vec::new();
    let mut i = start_ci;

    while i < end_ci {
        // Skip commas
        if tokens[code_indices[i]].text == "," {
            i += 1;
            continue;
        }
        let param_start = tokens[code_indices[i]].start;
        let mut modifier = None;
        if matches!(
            tokens[code_indices[i]].text.as_str(),
            "mut" | "move" | "view"
        ) {
            modifier = Some(tokens[code_indices[i]].text.clone());
            i += 1;
        }
        if i >= end_ci {
            break;
        }
        let name_tok = &tokens[code_indices[i]];
        let name = name_tok.text.clone();
        i += 1;

        let mut ty = String::new();
        if i < end_ci && tokens[code_indices[i]].text == ":" {
            i += 1;
            let ty_start_ci = i;
            let mut depth = 0i32;
            while i < end_ci {
                let t = tokens[code_indices[i]].text.as_str();
                match t {
                    "(" | "[" | "{" | "<" => depth += 1,
                    ")" | "]" | "}" | ">" => depth = (depth - 1).max(0),
                    "," | "=" if depth == 0 => break,
                    _ => {}
                }
                i += 1;
            }
            if i > ty_start_ci {
                let s = tokens[code_indices[ty_start_ci]].start;
                let e = tokens[code_indices[i - 1]].end;
                ty = src[s..e].trim().to_string();
            }
        }

        // Skip default value `= expr` up to `,`
        let mut depth = 0i32;
        while i < end_ci {
            let t = tokens[code_indices[i]].text.as_str();
            match t {
                "(" | "[" | "{" | "<" => depth += 1,
                ")" | "]" | "}" | ">" => depth = (depth - 1).max(0),
                "," if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }

        let param_end = if i > start_ci {
            tokens[code_indices[i - 1]].end
        } else {
            name_tok.end
        };

        params.push(ParamDecl {
            name,
            modifier,
            ty,
            start: param_start,
            end: param_end,
        });
    }

    params
}

#[allow(clippy::too_many_arguments)]
fn parse_struct_decl(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    kw_ci: usize,
    start_byte: usize,
    visibility: Option<String>,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, usize)> {
    let name_ci = kw_ci + 1;
    if name_ci >= code_indices.len() {
        return None;
    }
    let name_tok = &tokens[code_indices[name_ci]];
    let mut k = name_ci + 1;
    if k < code_indices.len() && tokens[code_indices[k]].text == "<" {
        k = skip_balanced(tokens, code_indices, k, "<", ">");
    }

    let mut fields = Vec::new();
    let mut end_byte = name_tok.end;
    let mut next_ci = k;

    if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        if let Some(&close_ci) = brace_matches.get(&k) {
            end_byte = tokens[code_indices[close_ci]].end;
            fields = parse_struct_fields(src, tokens, code_indices, k + 1, close_ci);
            next_ci = close_ci + 1;
        }
    }

    let sig_end = if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        tokens[code_indices[k]].start
    } else {
        end_byte
    };
    let signature = collapse_ws(src[start_byte..sig_end].trim());

    Some((
        Decl {
            name: name_tok.text.clone(),
            receiver_type: None,
            namespace,
            kind: DeclKind::Struct,
            visibility,
            signature,
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields,
            variants: Vec::new(),
            doc,
            start: start_byte,
            end: end_byte,
            name_start: name_tok.start,
            name_end: name_tok.end,
        },
        next_ci,
    ))
}

fn parse_struct_fields(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    start_ci: usize,
    end_ci: usize,
) -> Vec<FieldDecl> {
    let mut fields = Vec::new();
    let mut i = start_ci;
    while i < end_ci {
        if tokens[code_indices[i]].text == "," {
            i += 1;
            continue;
        }
        let field_start_ci = i;
        let doc = collect_preceding_doc(tokens, code_indices[field_start_ci]);
        let mut visibility = None;
        if matches!(tokens[code_indices[i]].text.as_str(), "pub" | "priv") {
            visibility = Some(tokens[code_indices[i]].text.clone());
            i += 1;
        }
        if i >= end_ci {
            break;
        }
        let name_tok = &tokens[code_indices[i]];
        if !matches!(name_tok.kind, TokenKind::Ident | TokenKind::RawIdent) {
            i += 1;
            continue;
        }
        i += 1;
        if i >= end_ci || tokens[code_indices[i]].text != ":" {
            continue;
        }
        i += 1;
        let ty_start_ci = i;
        let mut depth = 0i32;
        while i < end_ci {
            let t = tokens[code_indices[i]].text.as_str();
            match t {
                "(" | "[" | "{" | "<" => depth += 1,
                ")" | "]" | "}" | ">" => depth = (depth - 1).max(0),
                "," | "=" if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let ty = if i > ty_start_ci {
            let s = tokens[code_indices[ty_start_ci]].start;
            let e = tokens[code_indices[i - 1]].end;
            src[s..e].trim().to_string()
        } else {
            String::new()
        };

        let mut default_value = None;
        if i < end_ci && tokens[code_indices[i]].text == "=" {
            i += 1;
            let def_start = i;
            let mut depth = 0i32;
            while i < end_ci {
                let t = tokens[code_indices[i]].text.as_str();
                match t {
                    "(" | "[" | "{" | "<" => depth += 1,
                    ")" | "]" | "}" | ">" => depth = (depth - 1).max(0),
                    "," if depth == 0 => break,
                    _ => {}
                }
                i += 1;
            }
            if i > def_start {
                let s = tokens[code_indices[def_start]].start;
                let e = tokens[code_indices[i - 1]].end;
                default_value = Some(src[s..e].trim().to_string());
            }
        }

        let end = if i > field_start_ci {
            tokens[code_indices[i - 1]].end
        } else {
            name_tok.end
        };

        fields.push(FieldDecl {
            name: name_tok.text.clone(),
            ty,
            visibility,
            default_value,
            doc,
            start: tokens[code_indices[field_start_ci]].start,
            end,
        });
    }
    fields
}

#[allow(clippy::too_many_arguments)]
fn parse_enum_decl(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    kw_ci: usize,
    start_byte: usize,
    visibility: Option<String>,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, usize)> {
    let name_ci = kw_ci + 1;
    if name_ci >= code_indices.len() {
        return None;
    }
    let name_tok = &tokens[code_indices[name_ci]];
    let mut k = name_ci + 1;
    if k < code_indices.len() && tokens[code_indices[k]].text == "<" {
        k = skip_balanced(tokens, code_indices, k, "<", ">");
    }

    let mut variants = Vec::new();
    let mut end_byte = name_tok.end;
    let mut next_ci = k;

    if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        if let Some(&close_ci) = brace_matches.get(&k) {
            end_byte = tokens[code_indices[close_ci]].end;
            let mut i = k + 1;
            while i < close_ci {
                if tokens[code_indices[i]].text == "," {
                    i += 1;
                    continue;
                }
                let v_tok = &tokens[code_indices[i]];
                if !matches!(v_tok.kind, TokenKind::Ident | TokenKind::RawIdent) {
                    i += 1;
                    continue;
                }
                let v_doc = collect_preceding_doc(tokens, code_indices[i]);
                let v_start = v_tok.start;
                let mut v_end = v_tok.end;
                let mut payload = None;
                i += 1;
                if i < close_ci && matches!(tokens[code_indices[i]].text.as_str(), "(" | "{") {
                    let open = tokens[code_indices[i]].text.clone();
                    let close = if open == "(" { ")" } else { "}" };
                    let p_start = tokens[code_indices[i]].start;
                    let after = skip_balanced(tokens, code_indices, i, &open, close);
                    let p_end = tokens[code_indices[after.saturating_sub(1)]].end;
                    payload = Some(collapse_ws(src[p_start..p_end].trim()));
                    v_end = p_end;
                    i = after;
                }
                variants.push(VariantDecl {
                    name: v_tok.text.clone(),
                    payload,
                    doc: v_doc,
                    start: v_start,
                    end: v_end,
                });
            }
            next_ci = close_ci + 1;
        }
    }

    let sig_end = if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        tokens[code_indices[k]].start
    } else {
        end_byte
    };
    let signature = collapse_ws(src[start_byte..sig_end].trim());

    Some((
        Decl {
            name: name_tok.text.clone(),
            receiver_type: None,
            namespace,
            kind: DeclKind::Enum,
            visibility,
            signature,
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields: Vec::new(),
            variants,
            doc,
            start: start_byte,
            end: end_byte,
            name_start: name_tok.start,
            name_end: name_tok.end,
        },
        next_ci,
    ))
}

#[allow(clippy::too_many_arguments)]
fn parse_simple_named_block_decl(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    kw_ci: usize,
    start_byte: usize,
    kind: DeclKind,
    visibility: Option<String>,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, usize)> {
    let name_ci = kw_ci + 1;
    if name_ci >= code_indices.len() {
        return None;
    }
    let name_tok = &tokens[code_indices[name_ci]];
    let mut k = name_ci + 1;
    while k < code_indices.len() && tokens[code_indices[k]].text != "{" {
        if is_decl_starter(&tokens[code_indices[k]].text) && k > name_ci + 1 {
            break;
        }
        k += 1;
    }
    let mut end_byte = name_tok.end;
    let sig_end;
    let next_ci;
    if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        sig_end = tokens[code_indices[k]].start;
        end_byte = brace_matches
            .get(&k)
            .map(|&c| tokens[code_indices[c]].end)
            .unwrap_or(sig_end);
        next_ci = k;
    } else {
        sig_end = tokens[code_indices[k.saturating_sub(1)]].end;
        next_ci = k;
    }

    Some((
        Decl {
            name: name_tok.text.clone(),
            receiver_type: None,
            namespace,
            kind,
            visibility,
            signature: collapse_ws(src[start_byte..sig_end].trim()),
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields: Vec::new(),
            variants: Vec::new(),
            doc,
            start: start_byte,
            end: end_byte,
            name_start: name_tok.start,
            name_end: name_tok.end,
        },
        next_ci,
    ))
}

#[allow(clippy::too_many_arguments)]
fn parse_impl_header(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    kw_ci: usize,
    start_byte: usize,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, String, Option<usize>)> {
    let mut k = kw_ci + 1;
    if k < code_indices.len() && tokens[code_indices[k]].text == "<" {
        k = skip_balanced(tokens, code_indices, k, "<", ">");
    }
    let header_start = k;
    let mut target_tok = None;
    while k < code_indices.len() && tokens[code_indices[k]].text != "{" {
        let t = &tokens[code_indices[k]];
        if matches!(t.kind, TokenKind::Ident | TokenKind::TypeBuiltin) && t.text != "for" {
            target_tok = Some(t);
        }
        k += 1;
    }
    let target_tok = target_tok?;
    let open_brace_ci = if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        Some(k)
    } else {
        None
    };
    let sig_end = open_brace_ci
        .map(|ci| tokens[code_indices[ci]].start)
        .unwrap_or(target_tok.end);
    let end_byte = open_brace_ci
        .and_then(|ci| brace_matches.get(&ci))
        .map(|&c| tokens[code_indices[c]].end)
        .unwrap_or(sig_end);

    let header_name = if header_start < k {
        collapse_ws(src[tokens[code_indices[header_start]].start..sig_end].trim())
    } else {
        target_tok.text.clone()
    };

    Some((
        Decl {
            name: header_name,
            receiver_type: None,
            namespace,
            kind: DeclKind::Impl,
            visibility: None,
            signature: collapse_ws(src[start_byte..sig_end].trim()),
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields: Vec::new(),
            variants: Vec::new(),
            doc,
            start: start_byte,
            end: end_byte,
            name_start: target_tok.start,
            name_end: target_tok.end,
        },
        target_tok.text.clone(),
        open_brace_ci,
    ))
}

#[allow(clippy::too_many_arguments)]
fn parse_line_decl(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    kw_ci: usize,
    start_byte: usize,
    kind: DeclKind,
    visibility: Option<String>,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, usize)> {
    let name_ci = kw_ci + 1;
    if name_ci >= code_indices.len() {
        return None;
    }
    let name_tok = &tokens[code_indices[name_ci]];
    let line_end = src[name_tok.end..]
        .find('\n')
        .map(|o| name_tok.end + o)
        .unwrap_or(src.len());
    let mut k = name_ci + 1;
    while k < code_indices.len() && tokens[code_indices[k]].start < line_end {
        k += 1;
    }
    let end_byte = if k > name_ci {
        tokens[code_indices[k - 1]].end
    } else {
        name_tok.end
    };
    Some((
        Decl {
            name: name_tok.text.clone(),
            receiver_type: None,
            namespace,
            kind,
            visibility,
            signature: collapse_ws(src[start_byte..end_byte].trim()),
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields: Vec::new(),
            variants: Vec::new(),
            doc,
            start: start_byte,
            end: end_byte,
            name_start: name_tok.start,
            name_end: name_tok.end,
        },
        k,
    ))
}

#[allow(clippy::too_many_arguments)]
fn parse_test_decl(
    _src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    brace_matches: &std::collections::HashMap<usize, usize>,
    kw_ci: usize,
    start_byte: usize,
    doc: Option<String>,
    namespace: Option<String>,
) -> Option<(Decl, Option<usize>)> {
    let name_ci = kw_ci + 1;
    if name_ci >= code_indices.len() {
        return None;
    }
    let name_tok = &tokens[code_indices[name_ci]];
    if name_tok.kind != TokenKind::String {
        return None;
    }
    let test_name = name_tok.text.trim_matches('"').to_string();
    let mut k = name_ci + 1;
    while k < code_indices.len() && tokens[code_indices[k]].text != "{" {
        k += 1;
    }
    let open_brace_ci = if k < code_indices.len() && tokens[code_indices[k]].text == "{" {
        Some(k)
    } else {
        None
    };
    let end_byte = open_brace_ci
        .and_then(|ci| brace_matches.get(&ci))
        .map(|&c| tokens[code_indices[c]].end)
        .unwrap_or(name_tok.end);
    let signature = format!("{} {}", tokens[code_indices[kw_ci]].text, name_tok.text);

    Some((
        Decl {
            name: test_name,
            receiver_type: None,
            namespace,
            kind: DeclKind::Test,
            visibility: None,
            signature,
            params: Vec::new(),
            return_type: None,
            needs: Vec::new(),
            fails: Vec::new(),
            fields: Vec::new(),
            variants: Vec::new(),
            doc,
            start: start_byte,
            end: end_byte,
            name_start: name_tok.start,
            name_end: name_tok.end,
        },
        open_brace_ci,
    ))
}

fn parse_let_binding(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    let_ci: usize,
    scope: (usize, usize),
) -> Vec<LocalBinding> {
    let mut i = let_ci + 1;
    if i >= code_indices.len() {
        return Vec::new();
    }
    // Tolerate invalid `let mut x` so our quick fix & binding analysis still work
    if tokens[code_indices[i]].text == "mut" {
        i += 1;
    }
    if i >= code_indices.len() {
        return Vec::new();
    }
    let pat_start_ci = i;
    let first = &tokens[code_indices[i]];
    let simple = matches!(first.kind, TokenKind::Ident | TokenKind::RawIdent)
        && first.text != "_"
        && matches!(
            tokens.get(code_indices[i + 1]).map(|t| t.text.as_str()),
            None | Some(":") | Some("=")
        );

    if !simple {
        // Destructuring pattern: `let .Some(v) = opt`, `let Shape.Line { a, b } = s`,
        // `let (a, b) = pair`. Collect lowercase idents until the top-level `=`.
        let mut depth = 0i32;
        let mut j = pat_start_ci;
        while j < code_indices.len() {
            let t = &tokens[code_indices[j]];
            if depth == 0 && t.text == "=" {
                break;
            }
            match t.text.as_str() {
                "(" | "{" | "[" | "<" => depth += 1,
                ")" | "}" | "]" | ">" => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if j >= code_indices.len() || j + 1 >= code_indices.len() {
            return Vec::new();
        }
        let pat_start = tokens[code_indices[pat_start_ci]].start;
        let pat_end = tokens[code_indices[j]].start;
        let pattern_text = &src[pat_start..pat_end];
        let rhs_start = tokens[code_indices[j + 1]].start;
        let rhs_end = rhs_end_offset(src, tokens, code_indices, j + 1);
        let rhs_raw = src[rhs_start..rhs_end].trim();
        let rhs_expr = clean_rhs(rhs_raw);
        return collect_pattern_bindings(
            src,
            tokens,
            code_indices,
            pat_start_ci,
            j,
            pattern_text,
            &rhs_expr,
            tokens[code_indices[let_ci]].start,
            rhs_end,
            scope,
        );
    }

    let name_tok = &tokens[code_indices[i]];
    i += 1;

    let mut explicit_type = None;
    if i < code_indices.len() && tokens[code_indices[i]].text == ":" {
        i += 1;
        let ty_start = i;
        while i < code_indices.len() && tokens[code_indices[i]].text != "=" {
            if tokens[code_indices[i]].text == ";" {
                break;
            }
            i += 1;
        }
        if i > ty_start {
            let s = tokens[code_indices[ty_start]].start;
            let e = tokens[code_indices[i - 1]].end;
            explicit_type = Some(src[s..e].trim().to_string());
        }
    }

    if i >= code_indices.len() || tokens[code_indices[i]].text != "=" {
        return Vec::new();
    }
    i += 1;
    if i >= code_indices.len() {
        return Vec::new();
    }

    let rhs_start = tokens[code_indices[i]].start;
    let rhs_end = rhs_end_offset(src, tokens, code_indices, i);
    let rhs_raw = src[rhs_start..rhs_end].trim();
    let rhs_expr = clean_rhs(rhs_raw);

    let inferred_type = explicit_type
        .clone()
        .or_else(|| infer_literal_type(&rhs_expr));

    vec![LocalBinding {
        name: name_tok.text.clone(),
        explicit_type,
        inferred_type,
        pattern: None,
        rhs_expr,
        start: tokens[code_indices[let_ci]].start,
        end: rhs_end,
        name_start: name_tok.start,
        name_end: name_tok.end,
        scope_start: scope.0,
        scope_end: scope.1,
    }]
}

/// End offset of a `let` RHS starting at code index `rhs_ci`.
///
/// Blood puts one statement per line, but a RHS expression does not end
/// at the line end while a delimiter opened inside it is still open:
/// a multi-line `try { … } catch { … }`, `if`, `match`, closure or call
/// argument list continues until its delimiters balance. A following
/// `catch`/`else` on its own line also continues the expression.
/// Anything else at depth 0 on a later line is the next statement.
fn rhs_end_offset(src: &str, tokens: &[Token], code_indices: &[usize], rhs_ci: usize) -> usize {
    let mut depth = 0i32;
    let mut last_ci = rhs_ci;
    let mut ci = rhs_ci;
    while ci < code_indices.len() {
        let tok = &tokens[code_indices[ci]];
        match tok.text.as_str() {
            "(" | "{" | "[" => depth += 1,
            ")" | "}" | "]" => depth -= 1,
            _ => {}
        }
        last_ci = ci;
        if depth <= 0 {
            match code_indices.get(ci + 1) {
                None => break,
                Some(&next_ci) => {
                    let next = &tokens[next_ci];
                    let same_line = !src[tok.end..next.start].contains('\n');
                    if !same_line && next.text != "catch" && next.text != "else" {
                        break;
                    }
                }
            }
        }
        ci += 1;
    }
    tokens[code_indices[last_ci]].end
}

fn clean_rhs(rhs_raw: &str) -> String {
    rhs_raw
        .split("//")
        .next()
        .unwrap_or(rhs_raw)
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_string()
}

/// Build one binding per lowercase identifier in a pattern token range
/// `[from_ci, to_ci)`, classifying the destructuring applied to `rhs_expr`.
#[allow(clippy::too_many_arguments)]
fn collect_pattern_bindings(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    from_ci: usize,
    to_ci: usize,
    pattern_text: &str,
    rhs_expr: &str,
    start: usize,
    end: usize,
    scope: (usize, usize),
) -> Vec<LocalBinding> {
    let is_tuple = pattern_text.trim_start().starts_with('(');
    let base_pattern: Option<String> = if pattern_text.contains(".Some") {
        Some("some".to_string())
    } else if pattern_text.contains(".Ok") {
        Some("ok".to_string())
    } else if pattern_text.contains(".Err") {
        Some("err".to_string())
    } else {
        None
    };
    let is_struct_pat = pattern_text.contains('{');

    let mut out = Vec::new();
    let mut tuple_index = 0usize;
    let mut prev_text = "";
    for ci in from_ci..to_ci.min(code_indices.len()) {
        let t = &tokens[code_indices[ci]];
        let is_binding_ident = matches!(t.kind, TokenKind::Ident | TokenKind::RawIdent)
            && t.text != "_"
            && t.text
                .chars()
                .next()
                .is_some_and(|c| c.is_lowercase() || c == '_')
            && prev_text != ".";
        if is_binding_ident {
            let pattern = if is_struct_pat {
                Some(format!("field:{}", t.text))
            } else if is_tuple {
                let p = format!("tuple:{tuple_index}");
                tuple_index += 1;
                Some(p)
            } else {
                base_pattern.clone()
            };
            let inferred_type = if pattern.is_none() {
                infer_literal_type(rhs_expr)
            } else {
                None
            };
            out.push(LocalBinding {
                name: t.text.clone(),
                explicit_type: None,
                inferred_type,
                pattern,
                rhs_expr: rhs_expr.to_string(),
                start,
                end,
                name_start: t.start,
                name_end: t.end,
                scope_start: scope.0,
                scope_end: scope.1,
            });
            let _ = src;
        }
        prev_text = t.text.as_str();
    }
    out
}

fn parse_for_binding(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    for_ci: usize,
    scope: (usize, usize),
    brace_matches: &std::collections::HashMap<usize, usize>,
) -> Vec<LocalBinding> {
    let mut i = for_ci + 1;
    if i < code_indices.len() && tokens[code_indices[i]].text == "mut" {
        i += 1;
    }
    if i >= code_indices.len() {
        return Vec::new();
    }
    // Pattern (usually a single ident) until the top-level `in`.
    let pat_start_ci = i;
    let mut depth = 0i32;
    let mut j = i;
    while j < code_indices.len() {
        let t = &tokens[code_indices[j]];
        if depth == 0 && t.text == "in" {
            break;
        }
        match t.text.as_str() {
            "(" | "{" | "[" | "<" => depth += 1,
            ")" | "}" | "]" | ">" => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    if j >= code_indices.len() || j + 1 >= code_indices.len() {
        return Vec::new();
    }
    // Iterable runs until the loop-body `{` (or end of line).
    let rhs_start = tokens[code_indices[j + 1]].start;
    let mut rhs_end = src[rhs_start..]
        .find('\n')
        .map(|o| rhs_start + o)
        .unwrap_or(src.len());
    let mut scope_end = scope.1;
    let mut k = j + 1;
    while k < code_indices.len() {
        let t = &tokens[code_indices[k]];
        if t.text == "{" {
            rhs_end = t.start;
            if let Some(&close_ci) = brace_matches.get(&k) {
                if close_ci < code_indices.len() {
                    scope_end = tokens[code_indices[close_ci]].end;
                }
            }
            break;
        }
        if t.start >= rhs_end {
            break;
        }
        k += 1;
    }
    let rhs_expr = clean_rhs(src[rhs_start..rhs_end].trim());
    let pat_start = tokens[code_indices[pat_start_ci]].start;
    let pat_end = tokens[code_indices[j]].start;
    let pattern_text = &src[pat_start..pat_end];
    let mut bindings = collect_pattern_bindings(
        src,
        tokens,
        code_indices,
        pat_start_ci,
        j,
        pattern_text,
        &rhs_expr,
        tokens[code_indices[for_ci]].start,
        rhs_end,
        (scope.0, scope_end),
    );
    for b in &mut bindings {
        // A plain `for x in xs` binds the element itself; collect_pattern_bindings
        // leaves pattern None there, which is exactly the element semantics
        // resolved in workspace inference (`for` bindings store the iterable).
        b.pattern = b.pattern.take().or_else(|| Some("elem".to_string()));
    }
    bindings
}

fn parse_match_arm_bindings(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    arrow_ci: usize,
    scope: (usize, usize),
) -> Vec<LocalBinding> {
    let arrow_start = tokens[code_indices[arrow_ci]].start;
    let line_start = src[..arrow_start].rfind('\n').map(|p| p + 1).unwrap_or(0);
    // Pattern tokens are on the same line before `=>`.
    let mut first_ci = arrow_ci;
    while first_ci > 0 && tokens[code_indices[first_ci - 1]].start >= line_start {
        first_ci -= 1;
    }
    if first_ci >= arrow_ci {
        return Vec::new();
    }
    // Scrutinee: text between the nearest preceding `match` and its `{`.
    let mut match_ci = None;
    let mut m = first_ci;
    while m > 0 {
        m -= 1;
        if tokens[code_indices[m]].text == "match" {
            match_ci = Some(m);
            break;
        }
    }
    let Some(match_ci) = match_ci else {
        return Vec::new();
    };
    let scrut_start = tokens[code_indices[match_ci]].end;
    let mut brace_start = arrow_start;
    let mut k = match_ci + 1;
    while k < first_ci {
        if tokens[code_indices[k]].text == "{" {
            brace_start = tokens[code_indices[k]].start;
            break;
        }
        k += 1;
    }
    let rhs_expr = clean_rhs(src[scrut_start..brace_start].trim());
    let pattern_text = &src[tokens[code_indices[first_ci]].start..arrow_start];
    collect_pattern_bindings(
        src,
        tokens,
        code_indices,
        first_ci,
        arrow_ci,
        pattern_text,
        &rhs_expr,
        tokens[code_indices[first_ci]].start,
        tokens[code_indices[arrow_ci]].end,
        scope,
    )
}

/// Whether the brace enclosing the `=>` at `arrow_ci` is a match/catch
/// brace: the token before it is `catch`, or scanning backwards at depth 0
/// reaches `match` before any statement boundary.
fn enclosing_is_match_or_catch(tokens: &[Token], code_indices: &[usize], arrow_ci: usize) -> bool {
    let mut depth = 0i32;
    let mut j = arrow_ci;
    let mut open_ci = None;
    while j > 0 {
        j -= 1;
        let t = &tokens[code_indices[j]];
        if t.text == "}" {
            depth += 1;
        } else if t.text == "{" {
            if depth == 0 {
                open_ci = Some(j);
                break;
            }
            depth -= 1;
        }
    }
    let Some(open_ci) = open_ci else { return false };
    if open_ci == 0 {
        return false;
    }
    if tokens[code_indices[open_ci - 1]].text == "catch" {
        return true;
    }
    let mut d = 0i32;
    let mut k = open_ci;
    while k > 0 {
        k -= 1;
        let t = &tokens[code_indices[k]];
        match t.text.as_str() {
            ")" | "}" | "]" => d += 1,
            "(" | "{" | "[" => {
                if d == 0 {
                    return false;
                }
                d -= 1;
            }
            ";" if d == 0 => return false,
            "match" if d == 0 && t.kind == TokenKind::Ident => return true,
            _ => {}
        }
    }
    false
}

fn prev_code_text<'a>(tokens: &'a [Token], code_indices: &[usize], ci: usize) -> Option<&'a str> {
    if ci == 0 {
        return None;
    }
    Some(tokens[code_indices[ci - 1]].text.as_str())
}

/// Brace-closure parameters `{ x => ... }`, `{ (x: T) -> R => ... }`:
/// bindings with pattern `closure:<param_index>`, start at the `{` token
/// (workspace inference recovers the enclosing call from there), scope is
/// the closure brace pair.
fn parse_closure_binding(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    arrow_ci: usize,
    brace_matches: &std::collections::HashMap<usize, usize>,
) -> Vec<LocalBinding> {
    // Enclosing `{` (code index) via backward brace scan.
    let mut depth = 0i32;
    let mut open_ci = None;
    let mut j = arrow_ci;
    while j > 0 {
        j -= 1;
        let t = &tokens[code_indices[j]];
        if t.text == "}" {
            depth += 1;
        } else if t.text == "{" {
            if depth == 0 {
                open_ci = Some(j);
                break;
            }
            depth -= 1;
        }
    }
    let Some(open_ci) = open_ci else {
        return Vec::new();
    };
    let open_tok = &tokens[code_indices[open_ci]];
    let scope_end = brace_matches
        .get(&open_ci)
        .and_then(|&cci| tokens.get(code_indices[cci]))
        .map(|t| t.end)
        .unwrap_or(src.len());
    let arrow_tok = &tokens[code_indices[arrow_ci]];
    // Parenthesized header `{ (x: T) -> R => … }`: params live inside the parens.
    let param_from = open_ci + 1;
    let mut param_to = arrow_ci;
    if param_from < arrow_ci && tokens[code_indices[param_from]].text == "(" {
        param_to = skip_balanced(tokens, code_indices, param_from, "(", ")");
    }
    let mut out = Vec::new();
    let mut param_idx = 0usize;
    let mut k = param_from;
    while k < param_to && k < code_indices.len() {
        let t = &tokens[code_indices[k]];
        if t.text == "mut" || t.text == "move" {
            k += 1;
            continue;
        }
        if matches!(t.kind, TokenKind::Ident | TokenKind::RawIdent)
            && t.text != "_"
            && t.text
                .chars()
                .next()
                .is_some_and(|c| c.is_lowercase() || c == '_')
        {
            let mut explicit_type = None;
            if k + 1 < param_to && tokens[code_indices[k + 1]].text == ":" {
                let ty_start = k + 2;
                let mut m = ty_start;
                let mut d = 0i32;
                while m < param_to {
                    let tt = &tokens[code_indices[m]];
                    match tt.text.as_str() {
                        "(" | "{" | "[" | "<" => d += 1,
                        ")" | "}" | "]" | ">" => {
                            if d == 0 {
                                break;
                            }
                            d -= 1;
                        }
                        "," if d == 0 => break,
                        _ => {}
                    }
                    m += 1;
                }
                if m > ty_start {
                    explicit_type = Some(
                        src[tokens[code_indices[ty_start]].start..tokens[code_indices[m - 1]].end]
                            .trim()
                            .to_string(),
                    );
                }
                k = m;
            } else {
                k += 1;
            }
            out.push(LocalBinding {
                name: t.text.clone(),
                explicit_type: explicit_type.clone(),
                inferred_type: explicit_type,
                pattern: Some(format!("closure:{param_idx}")),
                rhs_expr: String::new(),
                start: open_tok.start,
                end: arrow_tok.end,
                name_start: t.start,
                name_end: t.end,
                scope_start: open_tok.start,
                scope_end,
            });
            param_idx += 1;
            continue;
        }
        k += 1;
    }
    out
}

/// Legacy pipe closures `|x| body` / `|x: T| -> R { … }`: bindings only in
/// argument position (previous significant token is `(` or `,`), so `||`
/// and or-patterns are left alone.
fn parse_pipe_closure_binding(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    pipe_ci: usize,
    scope: (usize, usize),
    brace_matches: &std::collections::HashMap<usize, usize>,
) -> Vec<LocalBinding> {
    match prev_code_text(tokens, code_indices, pipe_ci) {
        Some("(") | Some(",") => {}
        _ => return Vec::new(),
    }
    // Closing `|` at nesting depth 0.
    let mut depth = 0i32;
    let mut close_ci = None;
    let mut j = pipe_ci + 1;
    while j < code_indices.len() {
        let t = &tokens[code_indices[j]];
        match t.text.as_str() {
            "(" | "{" | "[" | "<" => depth += 1,
            ")" | "}" | "]" | ">" => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            "|" if depth == 0 => {
                close_ci = Some(j);
                break;
            }
            _ => {}
        }
        j += 1;
    }
    let Some(close_ci) = close_ci else {
        return Vec::new();
    };
    // Scope: following `{ … }` body if present, else the enclosing scope.
    let mut scope_end = scope.1;
    let mut k = close_ci + 1;
    while k < code_indices.len() && k < close_ci + 12 && tokens[code_indices[k]].text != "{" {
        k += 1;
    }
    if k < code_indices.len() && k < close_ci + 12 && tokens[code_indices[k]].text == "{" {
        if let Some(&cci) = brace_matches.get(&k) {
            if cci < code_indices.len() {
                scope_end = tokens[code_indices[cci]].end;
            }
        }
    }
    let pipe_tok = &tokens[code_indices[pipe_ci]];
    let mut out = Vec::new();
    let mut param_idx = 0usize;
    let mut k = pipe_ci + 1;
    while k < close_ci {
        let t = &tokens[code_indices[k]];
        if t.text == "mut" || t.text == "move" {
            k += 1;
            continue;
        }
        if matches!(t.kind, TokenKind::Ident | TokenKind::RawIdent)
            && t.text != "_"
            && t.text
                .chars()
                .next()
                .is_some_and(|c| c.is_lowercase() || c == '_')
        {
            let mut explicit_type = None;
            if k + 1 < close_ci && tokens[code_indices[k + 1]].text == ":" {
                let ty_start = k + 2;
                let mut m = ty_start;
                while m < close_ci && tokens[code_indices[m]].text != "," {
                    m += 1;
                }
                if m > ty_start {
                    explicit_type = Some(
                        src[tokens[code_indices[ty_start]].start..tokens[code_indices[m - 1]].end]
                            .trim()
                            .to_string(),
                    );
                }
                k = m;
            } else {
                k += 1;
            }
            out.push(LocalBinding {
                name: t.text.clone(),
                explicit_type: explicit_type.clone(),
                inferred_type: explicit_type,
                pattern: Some(format!("closure:{param_idx}")),
                rhs_expr: String::new(),
                start: pipe_tok.start,
                end: tokens[code_indices[close_ci]].end,
                name_start: t.start,
                name_end: t.end,
                scope_start: pipe_tok.start,
                scope_end,
            });
            param_idx += 1;
            continue;
        }
        k += 1;
    }
    out
}

/// Whether `e` is exactly one string/byte-string literal (`"…"`,
/// `b"…"`, `r"…"`, `r#"…"#`), with nothing trailing it.
fn is_whole_string_literal(e: &str) -> bool {
    let (raw_hashes, rest) = if let Some(rest) = e.strip_prefix("r#") {
        (Some(1), rest)
    } else if let Some(rest) = e.strip_prefix('r') {
        (Some(0), rest)
    } else if let Some(rest) = e.strip_prefix("br#") {
        (Some(1), rest)
    } else if let Some(rest) = e.strip_prefix('b') {
        (None, rest)
    } else {
        (None, e)
    };
    let Some(after_open) = rest.strip_prefix('"') else {
        return false;
    };
    let start = e.len() - after_open.len(); // byte index just past the `"`
    match raw_hashes {
        Some(hashes) => {
            let terminator = format!("\"{}", "#".repeat(hashes));
            match e[start..].find(&terminator) {
                Some(pos) => start + pos + terminator.len() == e.len(),
                None => false,
            }
        }
        None => {
            let mut escaped = false;
            for (i, c) in e[start..].char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    return start + i + 1 == e.len();
                }
            }
            false
        }
    }
}

pub fn infer_literal_type(expr: &str) -> Option<String> {
    let e = expr.trim();
    if e.is_empty() {
        return None;
    }
    if e == "true" || e == "false" {
        return Some("bool".to_string());
    }
    // A string/byte-string literal only when it is the whole expression:
    // `"hello".len()` starts with a literal but is a method call on it,
    // and reporting `str` for it hides the call's real `u64` result
    // (the parser stores this shortcut as the binding's inferred type).
    if is_whole_string_literal(e) {
        return Some(if e.starts_with("b\"") { "[u8]" } else { "str" }.to_string());
    }
    if e.starts_with("Vec.new") || e.starts_with("Vec.with_capacity") {
        return Some("Vec<_>".to_string());
    }
    if e.starts_with("Map.new") {
        return Some("Map<_, _>".to_string());
    }
    if e.starts_with("Set.new") {
        return Some("Set<_>".to_string());
    }
    if e.starts_with("std.bytes.Bytes.new") || e.starts_with("std.bytes.Bytes.with_capacity") {
        return Some("std.bytes.Bytes".to_string());
    }
    // Check typed integer/float suffixes. A digit-led expression that
    // calls something (`5.to_u64()`) is a method call, not a number.
    if e.as_bytes().first().is_some_and(u8::is_ascii_digit) && !e.contains('(') {
        for suffix in [
            "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128", "f16", "f32",
            "f64",
        ] {
            if e.ends_with(suffix) {
                return Some(suffix.to_string());
            }
        }
        if e.contains('.')
            && !e.contains("..")
            && e.chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | '_'))
        {
            return Some("f64".to_string());
        }
        if e.chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, '_' | 'x' | 'X' | 'b' | 'B' | 'o' | 'O'))
        {
            return Some("i64".to_string());
        }
    }
    // Tuple literal `(1, "x")` / parenthesized `(expr)`
    if e.starts_with('(') && e.ends_with(')') && !e.contains("->") {
        let inner = &e[1..e.len() - 1];
        let parts = crate::stdsig::split_top_level(inner);
        if parts.len() > 1 {
            let tys: Option<Vec<String>> = parts.iter().map(|p| infer_literal_type(p)).collect();
            if let Some(tys) = tys {
                return Some(format!("({})", tys.join(", ")));
            }
            return None;
        }
        if parts.len() == 1 {
            return infer_literal_type(&parts[0]);
        }
    }
    // Struct literal `Point { x: 1, y: 2 }`
    if let Some(brace_pos) = e.find('{') {
        let head = e[..brace_pos].trim();
        if !head.is_empty()
            && head.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && head.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '<' | '>' | ',' | ' ')
            })
        {
            return Some(head.to_string());
        }
    }
    // Enum variant constructor `Shape.Line { ... }` or `Shape.Dot`
    if let Some((head, tail)) = e.split_once('.') {
        if head.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && tail.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && head.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Some(head.to_string());
        }
    }
    None
}

fn parse_call_site(
    src: &str,
    tokens: &[Token],
    code_indices: &[usize],
    callee_ci: usize,
    paren_ci: usize,
) -> Option<CallSite> {
    let close_after = skip_balanced(tokens, code_indices, paren_ci, "(", ")");
    let close_ci = close_after.saturating_sub(1);
    if close_ci <= paren_ci || tokens[code_indices[close_ci]].text != ")" {
        return None;
    }

    let callee_tok = &tokens[code_indices[callee_ci]];
    let mut receiver = None;
    let mut start = callee_tok.start;

    // Walk back through `a.b.callee`
    if callee_ci >= 2 && tokens[code_indices[callee_ci - 1]].text == "." {
        let mut r_ci = callee_ci - 2;
        while r_ci >= 2 && tokens[code_indices[r_ci - 1]].text == "." {
            r_ci -= 2;
        }
        let rec_start = tokens[code_indices[r_ci]].start;
        let rec_end = tokens[code_indices[callee_ci - 2]].end;
        receiver = Some(src[rec_start..rec_end].to_string());
        start = rec_start;
    }

    let mut args = Vec::new();
    let mut i = paren_ci + 1;
    let mut depth = 0i32;
    let mut arg_start_ci = i;

    while i <= close_ci {
        let at_end = i == close_ci;
        let is_sep = !at_end && depth == 0 && tokens[code_indices[i]].text == ",";
        if at_end || is_sep {
            if arg_start_ci < i {
                let s = tokens[code_indices[arg_start_ci]].start;
                let e = tokens[code_indices[i - 1]].end;
                let text = src[s..e].trim().to_string();
                let has_mut = tokens[code_indices[arg_start_ci]].text == "mut";
                let has_move = tokens[code_indices[arg_start_ci]].text == "move";
                args.push(CallArg {
                    text,
                    has_mut,
                    has_move,
                    start: s,
                    end: e,
                });
            }
            arg_start_ci = i + 1;
        } else {
            match tokens[code_indices[i]].text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = (depth - 1).max(0),
                _ => {}
            }
        }
        i += 1;
    }

    Some(CallSite {
        callee: callee_tok.text.clone(),
        receiver,
        args,
        start,
        end: tokens[code_indices[close_ci]].end,
    })
}

fn collect_occurrences(tokens: &[Token], code_indices: &[usize]) -> Vec<IdentOccurrence> {
    let mut out = Vec::new();
    for (ci, &ti) in code_indices.iter().enumerate() {
        let tok = &tokens[ti];
        if !matches!(tok.kind, TokenKind::Ident | TokenKind::RawIdent) {
            continue;
        }
        let prev = ci
            .checked_sub(1)
            .map(|p| tokens[code_indices[p]].text.as_str());
        let next = code_indices.get(ci + 1).map(|&n| tokens[n].text.as_str());

        let is_member = prev == Some(".");
        let is_write = matches!(
            prev,
            Some("let" | "mut" | "fn" | "struct" | "enum" | "trait" | "type" | "const")
        ) || matches!(
            next,
            Some("=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=")
        );

        out.push(IdentOccurrence {
            name: tok.text.clone(),
            start: tok.start,
            end: tok.end,
            is_write,
            is_member,
        });
    }
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ParsedDoc {
    pub fn range_for(&self, src: &str, start: usize, end: usize) -> Range {
        self.line_index.span_to_range(src, start, end)
    }

    /// Find the innermost local variable declaration visible at `offset`.
    pub fn find_local_at(&self, name: &str, offset: usize) -> Option<&LocalBinding> {
        self.locals
            .iter()
            .filter(|l| {
                l.name == name
                    && l.start <= offset
                    && offset >= l.scope_start
                    && offset <= l.scope_end
            })
            .max_by_key(|l| l.start)
    }

    /// Find the enclosing function/method declaration containing `offset`.
    pub fn enclosing_fn(&self, offset: usize) -> Option<&Decl> {
        self.decls
            .iter()
            .filter(|d| {
                matches!(d.kind, DeclKind::Function | DeclKind::Method)
                    && d.start <= offset
                    && offset <= d.end
            })
            .min_by_key(|d| d.end - d.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"namespace hello

/// A 2D point.
@derive(Copy, Eq)
pub struct Point {
    pub x: i64,
    pub y: i64 = 0,
}

pub enum Shape {
    Dot,
    Line { a: Point, b: Point },
}

/// Computes the area of a shape.
pub fn area(s: Shape) -> i64 {
    let base = Point { x: 1, y: 2 }
    match s {
        Shape.Line { a, b } => (b.x - a.x) * (b.y - a.y),
        Shape.Dot => 0,
    }
}

pub fn Point.norm(p: Point) -> i64 {
    p.x * p.x + p.y * p.y
}

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    std.sys.Stdio.write_out("hi\n")?
}

test "shapes" {
    let p = Point { x: 1, y: 2 }
    assert area(Shape.Dot) == 0
}
"#;

    #[test]
    fn parses_blood_declarations_and_effects() {
        let doc = parse_document(SAMPLE);
        assert_eq!(doc.namespace.as_deref(), Some("hello"));

        let point = doc.decls.iter().find(|d| d.name == "Point").unwrap();
        assert_eq!(point.kind, DeclKind::Struct);
        assert_eq!(point.doc.as_deref(), Some("A 2D point."));
        assert_eq!(point.fields.len(), 2);
        assert_eq!(point.fields[0].name, "x");
        assert_eq!(point.fields[1].default_value.as_deref(), Some("0"));

        let shape = doc.decls.iter().find(|d| d.name == "Shape").unwrap();
        assert_eq!(shape.variants.len(), 2);
        assert_eq!(shape.variants[0].name, "Dot");
        assert_eq!(shape.variants[1].name, "Line");

        let norm = doc.decls.iter().find(|d| d.name == "norm").unwrap();
        assert_eq!(norm.kind, DeclKind::Method);
        assert_eq!(norm.receiver_type.as_deref(), Some("Point"));

        let main_fn = doc.decls.iter().find(|d| d.name == "main").unwrap();
        assert_eq!(main_fn.needs, vec!["std.sys.Stdio"]);
        assert_eq!(main_fn.fails, vec!["std.sys.IoError"]);

        let test_decl = doc.decls.iter().find(|d| d.kind == DeclKind::Test).unwrap();
        assert_eq!(test_decl.name, "shapes");

        assert!(doc
            .locals
            .iter()
            .any(|l| l.name == "base" && l.inferred_type.as_deref() == Some("Point")));
    }
}
