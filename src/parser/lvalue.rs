use crate::lexer::Token;
use crate::lexer::TokenKind::*;
use crate::span::error::ErrorKind::*;
use crate::parser::ast::{LValue, LValueKind};
use crate::parser::Parser;
use anyhow::*;
use crate::span::Span;

impl<T: Iterator<Item = Token> + Clone> Parser<T> {
    pub fn lvalue(&mut self) -> Result<LValue> {
        if let Some(token) = self.first() {
            match token.kind {
                OpenBrace => {
                    self.next();
                    let variable = self.variable(token.span.start)?;
                    Ok(LValue {
                        span: variable.span,
                        kind: LValueKind::Variable(variable),
                    })
                }
                Star => {
                    self.next();
                    let lvalue = self.lvalue()?;
                    Ok(LValue {
                        span: Span::new(token.span.start, lvalue.span.end),
                        kind: LValueKind::Deref(Box::new(lvalue)),
                    })
                }
                _ => {
                    Err(self.error(InvalidLValue, token.span, "Expected an lvalue"))
                }
            }
        } else {
            Err(self.error(InvalidLValue, Span::at(self.current_pos), "Expected an lvalue"))
        }
    }
}