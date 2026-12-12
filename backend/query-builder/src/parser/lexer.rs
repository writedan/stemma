//! Tokenizer.
//!
//! Design points (each fixes a bug in the old tokenizer):
//!
//! * **Spans on every token**, so errors carry a location.
//! * **`-`, `<`, `>` are separate tokens.** The old lexer glued `-` onto a
//!   following digit (`n.age-1` became `n.age` `-1`) and `<` `-` into a left
//!   arrow even in `n.x <-1`. Here the pattern parser combines *adjacent*
//!   tokens into arrows (see [`Span::is_adjacent_to`]) and the expression
//!   parser sees plain minus. Numbers are always unsigned.
//! * **Keywords are not lexed.** Every unquoted name is a [`TokenKind::Word`]
//!   with its original spelling; the parser decides from context whether it
//!   is a keyword. That is what lets `n.order`, `{optional: false}` and
//!   `:Match` work. A backtick-quoted name is a [`TokenKind::Quoted`] and is
//!   never a keyword.
//! * **Strict strings**: unterminated strings and unknown escapes are
//!   errors rather than being silently accepted.
//! * **Case is preserved** everywhere.

use crate::ast::Span;
use thiserror::Error;

/// What went wrong while tokenizing. Messages are plain, user-presentable
/// language.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LexErrorKind {
    #[error("unexpected character `{0}`")]
    UnexpectedChar(char),
    #[error("unterminated string literal")]
    UnterminatedString,
    #[error("unterminated block comment")]
    UnterminatedBlockComment,
    #[error("unterminated quoted identifier")]
    UnterminatedQuotedIdent,
    #[error("quoted identifier cannot be empty")]
    EmptyQuotedIdent,
    #[error("`$` must be followed by a parameter name")]
    MissingParamName,
    #[error("unexpected `{0}` in number")]
    BadNumberChar(char),
    #[error("integer literal out of range")]
    IntOutOfRange,
    #[error("invalid or out-of-range float literal")]
    BadFloat,
    #[error("unknown escape `\\{0}`")]
    UnknownEscape(char),
    #[error("expected {0} hex digits in unicode escape")]
    BadHexEscape(usize),
    #[error("invalid unicode code point in escape")]
    InvalidCodePoint,
}

/// A lexing failure with its location. The parser wraps this (see
/// `ParseError`'s `From<LexError>`), so callers of `parse` only ever see one
/// error type.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{kind} (at bytes {}..{})", .span.start, .span.end)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub span: Span,
    pub hint: Option<String>,
}

impl LexError {
    pub fn new(kind: LexErrorKind, span: Span) -> Self {
        Self {
            kind,
            span,
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn render(&self, src: &str) -> String {
        self.span
            .render(src, &self.kind.to_string(), self.hint.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    /// True if this is an unquoted word equal to `kw`, ignoring ASCII case.
    pub fn is_word(&self, kw: &str) -> bool {
        matches!(&self.kind, TokenKind::Word(w) if w.eq_ignore_ascii_case(kw))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// An unquoted name, original spelling. May be a keyword by context.
    Word(String),
    /// `` `quoted name` `` with the backticks removed and `` `` `` unescaped.
    Quoted(String),
    /// `$name` (name without the `$`).
    Param(String),
    Int(i64),
    Float(f64),
    /// A string literal with escapes already resolved.
    Str(String),

    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Colon,
    Comma,
    Dot,
    DotDot,
    Semicolon,
    Star,
    Slash,
    Percent,
    Caret,
    Pipe,
    Plus,
    Minus,
    Eq,
    /// `<>`
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
}

/// Words that cannot be used as bare variable names. This is *not* used by
/// the lexer; the parser consults it when reading a variable, so property
/// keys, labels and relationship types (`n.order`, `:Match`) stay legal.
/// Backtick-quote a reserved word to use it as a variable.
pub const RESERVED_WORDS: &[&str] = &[
    "AND", "AS", "ASC", "ASCENDING", "BY", "CONTAINS", "CREATE", "DELETE", "DESC", "DESCENDING",
    "DETACH", "DISTINCT", "ENDS", "EXISTS", "FALSE", "IN", "IS", "LIMIT", "LOCK", "MATCH", "MERGE",
    "NOT", "NULL",
    "OPTIONAL", "OR", "ORDER", "RETURN", "SET", "SKIP", "STARTS", "TRUE", "UNWIND", "WHERE",
    "WITH", "XOR",
];

pub fn is_reserved(word: &str) -> bool {
    RESERVED_WORDS
        .iter()
        .any(|r| r.eq_ignore_ascii_case(word))
}

/// True if `name` lexes as exactly one unquoted [`TokenKind::Word`].
fn is_bare_word(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if is_ident_start(c)) && chars.all(is_ident_continue)
}

fn backtick(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// Renders `name` as a **variable** name that lexes back to exactly `name`:
/// bare when that is safe, backtick-quoted otherwise (spaces, punctuation,
/// a leading digit, a reserved word, `case`). Use this for every value that
/// is spliced into query text from outside the source, e.g. a label read
/// from the schema, and for variables when printing an AST.
pub fn quote_ident(name: &str) -> String {
    if is_bare_word(name) && !is_reserved(name) && !name.eq_ignore_ascii_case("case") {
        name.to_string()
    } else {
        backtick(name)
    }
}

/// Like [`quote_ident`] but for labels, relationship types, property keys
/// and aliases, where keywords are legal (`n.order`, `:Match`, `AS optional`)
/// and quoting them would only add noise.
pub fn quote_name(name: &str) -> String {
    if is_bare_word(name) {
        name.to_string()
    } else {
        backtick(name)
    }
}

/// Tokenizes `src`. Whitespace and comments (`// ...` and `/* ... */`) are
/// discarded.
pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    Lexer { src, pos: 0 }.run()
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek2(&self) -> Option<char> {
        let mut it = self.src[self.pos..].chars();
        it.next();
        it.next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    /// An error spanning `start..self.pos`.
    fn err(&self, kind: LexErrorKind, start: usize) -> LexError {
        LexError::new(kind, Span::new(start, self.pos))
    }

    fn run(mut self) -> Result<Vec<Token>, LexError> {
        let mut out = Vec::new();
        loop {
            self.skip_trivia()?;
            let start = self.pos;
            let Some(c) = self.peek() else { break };
            let kind = match c {
                '"' | '\'' => self.string(c)?,
                '`' => self.quoted()?,
                '$' => self.param()?,
                c if c.is_ascii_digit() => self.number()?,
                c if is_ident_start(c) => self.word(),
                _ => self.punct()?,
            };
            out.push(Token {
                kind,
                span: Span::new(start, self.pos),
            });
        }
        Ok(out)
    }

    fn skip_trivia(&mut self) -> Result<(), LexError> {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek2() == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek2() == Some('*') => {
                    let start = self.pos;
                    self.bump();
                    self.bump();
                    loop {
                        match self.bump() {
                            Some('*') if self.peek() == Some('/') => {
                                self.bump();
                                break;
                            }
                            Some(_) => {}
                            None => return Err(self.err(LexErrorKind::UnterminatedBlockComment, start)),
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn word(&mut self) -> TokenKind {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.bump();
            } else {
                break;
            }
        }
        TokenKind::Word(self.src[start..self.pos].to_string())
    }

    fn quoted(&mut self) -> Result<TokenKind, LexError> {
        let start = self.pos;
        self.bump(); // opening backtick
        let mut s = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err(LexErrorKind::UnterminatedQuotedIdent, start)),
                Some('`') => {
                    if self.peek() == Some('`') {
                        self.bump();
                        s.push('`');
                    } else {
                        break;
                    }
                }
                Some(c) => s.push(c),
            }
        }
        if s.is_empty() {
            return Err(self.err(LexErrorKind::EmptyQuotedIdent, start));
        }
        Ok(TokenKind::Quoted(s))
    }

    fn param(&mut self) -> Result<TokenKind, LexError> {
        let start = self.pos;
        self.bump(); // '$'
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                name.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if name.is_empty() {
            return Err(self.err(LexErrorKind::MissingParamName, start));
        }
        Ok(TokenKind::Param(name))
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.bump();
        }
    }

    fn number(&mut self) -> Result<TokenKind, LexError> {
        let start = self.pos;
        self.digits();
        let mut is_float = false;

        // Fraction: only when a digit follows the dot, so `1..3` lexes as
        // Int(1) DotDot Int(3).
        if self.peek() == Some('.') && matches!(self.peek2(), Some(c) if c.is_ascii_digit()) {
            is_float = true;
            self.bump();
            self.digits();
        }

        // Exponent: only when it is well-formed, so `5e` falls through to
        // the "unexpected character in number" error below.
        if matches!(self.peek(), Some('e') | Some('E')) {
            let mut it = self.src[self.pos + 1..].chars();
            let well_formed = match it.next() {
                Some(d) if d.is_ascii_digit() => true,
                Some('+') | Some('-') => matches!(it.next(), Some(d) if d.is_ascii_digit()),
                _ => false,
            };
            if well_formed {
                is_float = true;
                self.bump(); // e / E
                if matches!(self.peek(), Some('+') | Some('-')) {
                    self.bump();
                }
                self.digits();
            }
        }

        if let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.bump();
                return Err(self.err(LexErrorKind::BadNumberChar(c), start));
            }
        }

        let text = &self.src[start..self.pos];
        if is_float {
            match text.parse::<f64>() {
                Ok(f) if f.is_finite() => Ok(TokenKind::Float(f)),
                _ => Err(self.err(LexErrorKind::BadFloat, start)),
            }
        } else {
            text.parse::<i64>()
                .map(TokenKind::Int)
                .map_err(|_| self.err(LexErrorKind::IntOutOfRange, start))
        }
    }

    fn string(&mut self, quote: char) -> Result<TokenKind, LexError> {
        let start = self.pos;
        self.bump(); // opening quote
        let mut s = String::new();
        loop {
            let here = self.pos;
            match self.bump() {
                None => return Err(self.err(LexErrorKind::UnterminatedString, start)),
                Some(c) if c == quote => return Ok(TokenKind::Str(s)),
                Some('\\') => {
                    let Some(e) = self.bump() else {
                        return Err(self.err(LexErrorKind::UnterminatedString, start));
                    };
                    match e {
                        '\\' => s.push('\\'),
                        '\'' => s.push('\''),
                        '"' => s.push('"'),
                        '`' => s.push('`'),
                        'n' => s.push('\n'),
                        'r' => s.push('\r'),
                        't' => s.push('\t'),
                        'b' => s.push('\u{0008}'),
                        'f' => s.push('\u{000C}'),
                        'u' => s.push(self.hex_escape(4, here)?),
                        'U' => s.push(self.hex_escape(8, here)?),
                        other => {
                            return Err(self.err(LexErrorKind::UnknownEscape(other), here));
                        }
                    }
                }
                Some(c) => s.push(c),
            }
        }
    }

    fn hex_escape(&mut self, digits: usize, esc_start: usize) -> Result<char, LexError> {
        let mut v: u32 = 0;
        for _ in 0..digits {
            match self.peek().and_then(|c| c.to_digit(16)) {
                Some(d) => {
                    self.bump();
                    v = v * 16 + d;
                }
                None => {
                    return Err(self.err(LexErrorKind::BadHexEscape(digits), esc_start));
                }
            }
        }
        char::from_u32(v).ok_or_else(|| self.err(LexErrorKind::InvalidCodePoint, esc_start))
    }

    fn punct(&mut self) -> Result<TokenKind, LexError> {
        use TokenKind::*;
        let start = self.pos;
        let c = self.bump().expect("punct called at end of input");
        Ok(match c {
            '(' => LParen,
            ')' => RParen,
            '{' => LBrace,
            '}' => RBrace,
            '[' => LBracket,
            ']' => RBracket,
            ':' => Colon,
            ',' => Comma,
            ';' => Semicolon,
            '*' => Star,
            '/' => Slash,
            '%' => Percent,
            '^' => Caret,
            '|' => Pipe,
            '+' => Plus,
            '-' => Minus,
            '=' => Eq,
            '.' => {
                if self.peek() == Some('.') {
                    self.bump();
                    DotDot
                } else {
                    Dot
                }
            }
            '<' => match self.peek() {
                Some('=') => {
                    self.bump();
                    Lte
                }
                Some('>') => {
                    self.bump();
                    Neq
                }
                _ => Lt,
            },
            '>' => {
                if self.peek() == Some('=') {
                    self.bump();
                    Gte
                } else {
                    Gt
                }
            }
            '!' => {
                return Err(self
                    .err(LexErrorKind::UnexpectedChar('!'), start)
                    .with_hint("use `<>` for inequality and `NOT` for negation"));
            }
            other => {
                return Err(self.err(LexErrorKind::UnexpectedChar(other), start));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        tokenize(src)
            .unwrap_or_else(|e| panic!("lex failed for {src:?}: {e}"))
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    fn w(s: &str) -> TokenKind {
        Word(s.to_string())
    }

    fn err(src: &str) -> LexError {
        tokenize(src).expect_err(&format!("expected {src:?} to fail"))
    }

    #[test]
    fn basic_query() {
        assert_eq!(
            kinds("MATCH (n:Person {name: $n}) RETURN n"),
            vec![
                w("MATCH"),
                LParen,
                w("n"),
                Colon,
                w("Person"),
                LBrace,
                w("name"),
                Colon,
                Param("n".into()),
                RBrace,
                RParen,
                w("RETURN"),
                w("n"),
            ]
        );
    }

    #[test]
    fn case_is_preserved() {
        assert_eq!(
            kinds("withinScope postalCode"),
            vec![w("withinScope"), w("postalCode")]
        );
    }

    #[test]
    fn keywords_are_plain_words() {
        // Contextual keywords: `optional` and `order` lex like any name.
        assert_eq!(
            kinds("r.optional AS optional"),
            vec![w("r"), Dot, w("optional"), w("AS"), w("optional")]
        );
    }

    #[test]
    fn left_arrow_is_two_adjacent_tokens() {
        let toks = tokenize("(a)<-[:R]-(b)").unwrap();
        let ks: Vec<_> = toks.iter().map(|t| t.kind.clone()).collect();
        assert_eq!(
            ks,
            vec![
                LParen,
                w("a"),
                RParen,
                Lt,
                Minus,
                LBracket,
                Colon,
                w("R"),
                RBracket,
                Minus,
                LParen,
                w("b"),
                RParen,
            ]
        );
        assert!(toks[3].span.is_adjacent_to(toks[4].span));
    }

    #[test]
    fn spaced_arrow_is_not_adjacent() {
        let toks = tokenize("< -").unwrap();
        assert!(!toks[0].span.is_adjacent_to(toks[1].span));
    }

    #[test]
    fn bare_dash_arrows() {
        assert_eq!(
            kinds("(a)-->(b)"),
            vec![LParen, w("a"), RParen, Minus, Minus, Gt, LParen, w("b"), RParen]
        );
        assert_eq!(
            kinds("(a)<-->(b)"),
            vec![LParen, w("a"), RParen, Lt, Minus, Minus, Gt, LParen, w("b"), RParen]
        );
    }

    #[test]
    fn minus_before_digit_is_not_a_negative_literal() {
        // Regression: the old lexer produced `n.age` `-1` here.
        assert_eq!(
            kinds("n.age-1"),
            vec![w("n"), Dot, w("age"), Minus, Int(1)]
        );
        assert_eq!(kinds("-1"), vec![Minus, Int(1)]);
    }

    #[test]
    fn comparison_operators() {
        assert_eq!(kinds("a<>b"), vec![w("a"), Neq, w("b")]);
        assert_eq!(kinds("a<=b"), vec![w("a"), Lte, w("b")]);
        assert_eq!(kinds("a>=b"), vec![w("a"), Gte, w("b")]);
        assert_eq!(kinds("a<b"), vec![w("a"), Lt, w("b")]);
        assert_eq!(kinds("a=b"), vec![w("a"), Eq, w("b")]);
    }

    #[test]
    fn variable_length_ranges() {
        assert_eq!(
            kinds("[*1..3]"),
            vec![LBracket, Star, Int(1), DotDot, Int(3), RBracket]
        );
        assert_eq!(
            kinds("[*..2]"),
            vec![LBracket, Star, DotDot, Int(2), RBracket]
        );
        assert_eq!(
            kinds("[*0..]"),
            vec![LBracket, Star, Int(0), DotDot, RBracket]
        );
        assert_eq!(kinds("[*3]"), vec![LBracket, Star, Int(3), RBracket]);
        assert_eq!(kinds("[:IS_A*0..1]").len(), 8);
    }

    #[test]
    fn numbers() {
        assert_eq!(kinds("42"), vec![Int(42)]);
        assert_eq!(kinds("1.5"), vec![Float(1.5)]);
        assert_eq!(kinds("1e3"), vec![Float(1000.0)]);
        assert_eq!(kinds("2E-2"), vec![Float(0.02)]);
        assert_eq!(kinds("1.5e+2"), vec![Float(150.0)]);
        // `1.` then a non-digit is Int, Dot.
        assert_eq!(kinds("1.x"), vec![Int(1), Dot, w("x")]);
    }

    #[test]
    fn number_errors() {
        assert_eq!(err("5abc").kind, LexErrorKind::BadNumberChar('a'));
        assert_eq!(err("5e").kind, LexErrorKind::BadNumberChar('e'));
        assert_eq!(err("99999999999999999999").kind, LexErrorKind::IntOutOfRange);
        assert_eq!(err("1e999").kind, LexErrorKind::BadFloat);
    }

    #[test]
    fn strings() {
        assert_eq!(kinds(r#""hello""#), vec![Str("hello".into())]);
        assert_eq!(kinds("'hello'"), vec![Str("hello".into())]);
        assert_eq!(kinds(r#""a\"b""#), vec![Str("a\"b".into())]);
        assert_eq!(kinds(r"'it\'s'"), vec![Str("it's".into())]);
        assert_eq!(kinds(r#""line\nbreak""#), vec![Str("line\nbreak".into())]);
        assert_eq!(kinds(r#""\u0041""#), vec![Str("A".into())]);
        assert_eq!(kinds(r#""\\""#), vec![Str("\\".into())]);
        // Semicolons and comment markers inside strings are just text.
        assert_eq!(kinds(r#""a;b // c""#), vec![Str("a;b // c".into())]);
        // Other quote type needs no escaping.
        assert_eq!(kinds(r#""it's""#), vec![Str("it's".into())]);
    }

    #[test]
    fn string_errors() {
        assert_eq!(err(r#""abc"#).kind, LexErrorKind::UnterminatedString);
        assert_eq!(err("'abc").kind, LexErrorKind::UnterminatedString);
        assert_eq!(err(r#""abc\"#).kind, LexErrorKind::UnterminatedString);
        assert_eq!(err(r#""\q""#).kind, LexErrorKind::UnknownEscape('q'));
        assert_eq!(err(r#""\u00""#).kind, LexErrorKind::BadHexEscape(4));
        assert_eq!(err(r#""\uD800""#).kind, LexErrorKind::InvalidCodePoint);
    }

    #[test]
    fn comments_are_skipped() {
        assert_eq!(
            kinds("MATCH // trailing\n (n) /* block\n comment */ RETURN n"),
            vec![w("MATCH"), LParen, w("n"), RParen, w("RETURN"), w("n")]
        );
        assert_eq!(kinds("a / b"), vec![w("a"), Slash, w("b")]);
        assert_eq!(err("/* open").kind, LexErrorKind::UnterminatedBlockComment);
    }

    #[test]
    fn quoted_identifiers() {
        assert_eq!(kinds("`weird name`"), vec![Quoted("weird name".into())]);
        assert_eq!(kinds("`a``b`"), vec![Quoted("a`b".into())]);
        assert_eq!(kinds("`MATCH`"), vec![Quoted("MATCH".into())]);
        assert_eq!(err("``").kind, LexErrorKind::EmptyQuotedIdent);
        assert_eq!(err("`abc").kind, LexErrorKind::UnterminatedQuotedIdent);
    }

    #[test]
    fn parameters() {
        assert_eq!(
            kinds("$name $_x $0"),
            vec![Param("name".into()), Param("_x".into()), Param("0".into())]
        );
        assert_eq!(err("$ x").kind, LexErrorKind::MissingParamName);
    }

    #[test]
    fn punctuation() {
        assert_eq!(
            kinds("( ) { } [ ] : , . .. ; * / % ^ | + - ="),
            vec![
                LParen, RParen, LBrace, RBrace, LBracket, RBracket, Colon, Comma, Dot, DotDot,
                Semicolon, Star, Slash, Percent, Caret, Pipe, Plus, Minus, Eq,
            ]
        );
    }

    #[test]
    fn unexpected_characters() {
        let e = err("RETURN @");
        assert_eq!(e.kind, LexErrorKind::UnexpectedChar('@'));
        assert_eq!(e.span, Span::new(7, 8));

        let e = err("a != b");
        assert!(e.hint.as_deref().unwrap().contains("<>"));
    }

    #[test]
    fn spans_point_at_source_text() {
        let src = "  MATCH (n)";
        let toks = tokenize(src).unwrap();
        assert_eq!(toks[0].span, Span::new(2, 7));
        assert_eq!(toks[0].span.text(src), "MATCH");
        assert_eq!(toks[2].span.text(src), "n");
    }

    #[test]
    fn unicode_is_fine() {
        assert_eq!(kinds("Ünï"), vec![w("Ünï")]);
        assert_eq!(kinds(r#""héllo 🎉""#), vec![Str("héllo 🎉".into())]);
    }

    #[test]
    fn is_word_ignores_case() {
        let toks = tokenize("match Match MATCH `match`").unwrap();
        assert!(toks[0].is_word("MATCH"));
        assert!(toks[1].is_word("MATCH"));
        assert!(toks[2].is_word("match"));
        assert!(!toks[3].is_word("MATCH"), "quoted names are never keywords");
    }

    #[test]
    fn reserved_words() {
        assert!(is_reserved("match"));
        assert!(is_reserved("WHERE"));
        assert!(!is_reserved("withinScope"));
        assert!(!is_reserved("name"));
    }
}

#[cfg(test)]
mod quote_tests {
    use super::*;

    const NAMES: &[&str] = &[
        "n", "Person", "withinScope", "_x", "Ünï", "a1", "match", "MATCH", "true", "null", "case",
        "optional", "order", "Weird Label", "1abc", "a`b", "a-b", "x.y", "a\nb", "🎉",
    ];

    #[test]
    fn quote_ident_round_trips() {
        for name in NAMES {
            let toks = tokenize(&quote_ident(name)).unwrap();
            assert_eq!(toks.len(), 1, "for {name:?}");
            match &toks[0].kind {
                TokenKind::Word(w) => {
                    assert_eq!(w, name);
                    assert!(!is_reserved(w) && !w.eq_ignore_ascii_case("case"), "{name:?}");
                }
                TokenKind::Quoted(q) => assert_eq!(q, name),
                other => panic!("for {name:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn quote_name_round_trips_and_leaves_keywords_alone() {
        for name in NAMES {
            let toks = tokenize(&quote_name(name)).unwrap();
            assert_eq!(toks.len(), 1, "for {name:?}");
            match &toks[0].kind {
                TokenKind::Word(w) | TokenKind::Quoted(w) => assert_eq!(w, name),
                other => panic!("for {name:?}: {other:?}"),
            }
        }
        assert_eq!(quote_name("optional"), "optional");
        assert_eq!(quote_name("order"), "order");
        assert_eq!(quote_ident("optional"), "`optional`");
    }

    #[test]
    fn quoting_details() {
        assert_eq!(quote_ident("Person"), "Person");
        assert_eq!(quote_ident("postalCode"), "postalCode");
        assert_eq!(quote_ident("a`b"), "`a``b`");
        assert_eq!(quote_ident("Weird Label"), "`Weird Label`");
        assert_eq!(quote_ident(""), "``");
    }
}