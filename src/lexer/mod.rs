use std::str::Chars;
use TokenKind::*;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}
impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Newline,
    Whitespace,
    Indent(usize), // some amount of indent

    Ident(String), // any valid identifier or keyword
    Int(i64),
    Double(f64),
    Text(String, bool), // any text surrounded by double quotes, (text, did_close)
    NumberDot,

    Comma, // ,
    Ellipsis, // ...
    OpenParen, // (
    CloseParen, // )
    OpenBrace, // {
    CloseBrace, // }
    OpenSquare, // [
    CloseSquare, // ]
    Colon, // :
    ColonColon, // ::
    Plus, // +
    Star, // *
    Slash, // /
    Minus, // -
    Gt, // >
    Lt, // <
    GtEq, // >=
    LtEq, // <=
    Eq, // =
    Bang, // !
    BangEqual, // !=
    Percent, // %
    And, // &

    // unexpected token for the interpreter
    Unknown,

    // end of file
    Eof,
}

pub fn tokenize(input: &str, start_offset: usize) -> impl Iterator<Item = Token> + Clone {
    let mut cursor = Cursor::new(input, start_offset);
    std::iter::from_fn(move || {
        let token = cursor.advance_token();
        if token.kind != Eof { Some(token) } else { None }
    })
}

fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        // End-of-line characters
        | '\u{000B}' // vertical tab
        | '\u{000C}' // form feed
        | '\u{000D}' // carriage return (\r)
        | '\u{0085}' // next line (from latin1)
        | '\u{2028}' // LINE SEPARATOR
        | '\u{2029}' // PARAGRAPH SEPARATOR

        // `Default_Ignorable_Code_Point` characters
        | '\u{200E}' // LEFT-TO-RIGHT MARK
        | '\u{200F}' // RIGHT-TO-LEFT MARK

        // Horizontal space characters
        | '\u{0009}'   // tab (\t)
        | '\u{0020}' // space
    )
}
fn starts_ident(c: char) -> bool {
    matches!(c,
        | 'a'..='z'
        | 'A'..='Z'
        | '_'
    )
}
fn continues_ident(c: char) -> bool {
    matches!(c,
        | '0'..='9'
        | 'a'..='z'
        | 'A'..='Z'
        | '_'
    )
}
fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}


const EOF_CHAR: char = '\0';
const ZERO: u8 = b'0';

#[derive(Clone)]
pub struct Cursor<'a> {
    chars: Chars<'a>,
    start_offset: usize, // where does this cursor input start in the source file
    len_remaining: usize,
    position_counter: usize,
    hit_newline: bool,
}

impl<'a> Cursor<'a> {
    pub fn new(input: &'a str, start_offset: usize) -> Self {
        Cursor {
            start_offset,
            chars: input.chars(),
            len_remaining: input.len(),
            position_counter: 0,
            hit_newline: false,
        }
    }

    pub fn first(&mut self) -> char {
        self.chars.clone().next().unwrap_or(EOF_CHAR)
    }
    pub fn second(&mut self) -> char {
        let mut chars = self.chars.clone();
        chars.next();
        chars.next().unwrap_or(EOF_CHAR)
    }
    pub fn third(&mut self) -> char {
        let mut chars = self.chars.clone();
        chars.next();
        chars.next();
        chars.next().unwrap_or(EOF_CHAR)
    }

    pub fn bump(&mut self) -> Option<char> {
        self.position_counter += 1;
        self.chars.next()
    }

    pub fn bump_if(&mut self, c: char) -> bool {
        if self.first() == c {
            self.bump();
            true
        } else { false}
    }

    // returns amount of already consumed characters
    pub fn pos_within_token(&mut self) -> usize {
        self.len_remaining - self.chars.as_str().len()
    }
    pub fn reset_pos_within_token(&mut self) {
        self.len_remaining = self.chars.as_str().len();
    }

    pub fn is_eof(&self) -> bool {
        self.chars.as_str().is_empty()
    }

    pub fn eat_while(&mut self, mut predicate: impl FnMut(char) -> bool) {
        while predicate(self.first()) && !self.is_eof() {
            self.bump();
        }
    }

    pub fn advance_token(&mut self) -> Token {
        let Some(first_char) = self.bump() else {
            return Token::new(Eof, Span::zero());
        };

        let token_kind = match first_char {
            ' ' | '\t' if self.hit_newline => self.indentation(first_char),
            c if is_whitespace(c) => self.whitespace(),
            c if starts_ident(c) => self.ident(c),
            c if is_digit(c) => self.number(c),
            '"' => self.string(),
            '\n' => {
                Newline
            },
            ',' => Comma,
            '.' => {
                if self.first() == '.' && self.second() == '.' {
                    self.bump();
                    self.bump();
                    Ellipsis
                } else {
                    Unknown
                }
            },
            '+' => Plus,
            '*' => Star,
            '/' => Slash,
            '!' => {
                if self.bump_if('=') {
                    BangEqual
                } else {
                    Bang
                }
            }
            '-' => Minus,
            '=' => Eq,
            '>' => {
                if self.bump_if('=') {
                    GtEq
                } else {
                    Gt
                }
            },
            '<' => {
                if self.bump_if('=') {
                    LtEq
                } else {
                    Lt
                }
            },
            ':' => {
                if self.bump_if(':') {
                    ColonColon
                } else {
                    Colon
                }
            },
            '(' => OpenParen,
            ')' => CloseParen,
            '{' => OpenBrace,
            '}' => CloseBrace,
            '[' => OpenSquare,
            ']' => CloseSquare,
            '%' => Percent,
            '&' => And,
            _ => Unknown
        };

        self.hit_newline = token_kind == Newline;
        let span_end = self.position_counter + self.start_offset;
        let token = Token::new(token_kind, Span::new(span_end - self.pos_within_token(), span_end));
        self.reset_pos_within_token();

        token
    }

    fn indentation(&mut self, first_char: char) -> TokenKind {
        let mut indent_count: usize = 0;
        if first_char == ' ' {
            indent_count += 1;
        } else if first_char == '\t' {
            indent_count += 4;
        }

        loop {
            match self.first() {
                ' ' => {
                    self.bump();
                    indent_count += 1;
                },
                '\t' => {
                    self.bump();
                    indent_count += 4;
                }
                _ => break,
            }
        }

        Indent(indent_count)
    }

    fn whitespace(&mut self) -> TokenKind {
        self.eat_while(is_whitespace);
        Whitespace
    }

    fn number(&mut self, first_char: char) -> TokenKind {
        let mut number: f64 = ((first_char as u8) - ZERO) as f64;
        while is_digit(self.first()) {
            // safe because is_digit confirms not EOF
            let digit = self.bump().unwrap();
            number *= 10.0;
            number += ((digit as u8) - ZERO) as f64;
        }
        if self.bump_if('.') {
            // start processing decimal part
            if !is_digit(self.first()) {
                return NumberDot;
            }
            let mut after_decimal_counter = 0;
            while is_digit(self.first()) {
                // safe because is_digit confirms not EOF
                let digit = self.bump().unwrap();
                after_decimal_counter += 1;
                number += ((digit as u8) - ZERO) as f64 * 10.0_f64.powi(-after_decimal_counter);
            }
            Double(number)
        } else {
            Int(number as i64)
        }
    }
    fn string(&mut self) -> TokenKind {
        let mut s = String::new();
        while !self.is_eof() && self.first() != '"' {
            let c = self.bump().unwrap();
            if c == '\\' {
                let next_char = self.bump().unwrap_or('\0');
                match next_char {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    '\\' => s.push('\\'),
                    '0' => s.push('\0'),
                    '"' => s.push('"'),
                    _ => {
                        // replacement character to represent error
                        s.push('\u{FFFD}');
                    }
                }
                continue;
            }
            s.push(c);
        }
        if self.is_eof() || self.first() == '\n' {
            return Text(s, false);
        }
        self.bump(); // consume the closing quote
        Text(s, true)
    }
    fn ident(&mut self, c: char) -> TokenKind {
        let mut ident = c.to_string();
        ident += &self.eat_ident();

        Ident(ident)
    }
    fn eat_ident(&mut self) -> String {
        let mut ident = String::new();
        while continues_ident(self.first()) {
            // unwrap is safe because continues_ident guarantees no EOF
            ident.push(self.bump().unwrap());
        }

        ident
    }
}