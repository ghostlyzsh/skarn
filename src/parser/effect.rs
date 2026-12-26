use crate::lexer::{Token, TokenKind};
use crate::parser::ast::{Effect, EffectArg, EffectPart};
use crate::parser::Parser;
use anyhow::*;
use crate::span::error::ErrorKind;
use crate::span::Span;

impl<T: Iterator<Item = Token> + Clone> Parser<T> {
    pub fn find_effect(&mut self) -> Result<Option<Effect>> {
        loop {
            if let Some(peek) = self.first() && let TokenKind::Ident(ident) = &peek.kind && ident == "effect" {
                // this is an effect
                let effect = self.next().unwrap();

                let effect = self.top_level_effect(effect.clone())?;
                self.eat_until(TokenKind::Newline);
                return Ok(Some(effect));
            }
            self.eat_until(TokenKind::Newline);
            if self.is_eof() {
                return Ok(None);
            }
        }
    }
    pub fn top_level_effect(&mut self, effect_ident: Token) -> Result<Effect> {
        let effect_name_token = self.next()
            .ok_or(self.error(ErrorKind::EarlyEof, Span::at(self.current_pos), "Expected effect name"))?;
        let effect_name = if let TokenKind::Ident(ident) = effect_name_token.kind {
            ident
        } else {
            return Err(self.error(ErrorKind::UnexpectedToken, effect_name_token.span, "Expected effect name"));
        };
        let mut effect_parts = Vec::new();
        loop {
            if let Some(token) = self.first() {
                match token.kind {
                    TokenKind::Lt => {
                        self.next(); // consume the '<'
                        let arg = self.effect_arg(token.clone())?;
                        effect_parts.push(EffectPart::Arg(arg));
                    }
                    TokenKind::Ident(ident) => {
                        self.next(); // consume the identifier
                        effect_parts.push(EffectPart::Ident(ident));
                    }
                    TokenKind::OpenSquare => {
                        self.next(); // consume the '['
                        let mut effect_part_list = Vec::new();
                        let mut loop_count = 0;
                        loop {
                            let Some(token) = self.next() else {
                                return Err(self.error(ErrorKind::UnexpectedToken, Span::at(self.current_pos), "Expected closing ']'"));
                            };
                            match token.kind {
                                TokenKind::Ident(ident) => {
                                    effect_part_list.push(EffectPart::Ident(ident));
                                }
                                TokenKind::Lt => {
                                    if loop_count == 0 {
                                        return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Argument cannot be first element of an optional part"));
                                    }
                                    let arg = self.effect_arg(token.clone())?;
                                    effect_parts.push(EffectPart::Arg(arg));
                                }
                                TokenKind::CloseSquare => break,
                                TokenKind::Newline => {
                                    return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Expected closing ']'"));
                                },
                                _ => {
                                    return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Unexpected token"));
                                }
                            }
                            loop_count += 1;
                        }
                        if effect_part_list.is_empty() {
                            return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Optional statement should not be empty"));
                        }
                        effect_parts.push(EffectPart::Optional(effect_part_list));
                    }
                    TokenKind::Colon => {
                        self.next(); // consume the ':'
                        break;
                    }
                    TokenKind::Newline => {
                        return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Expected ':' at end of effect declaration"));
                    }
                    _ => {
                        return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Unexpected token"));
                    }
                }
            } else {
                return Err(self.error(ErrorKind::EarlyEof, Span::at(self.current_pos), "Expected ':' at end of effect declaration"));
            }
        }
        if let Some(token) = self.first() {
            if let TokenKind::Newline = token.kind {
                self.next(); // consume the newline
            } else {
                return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Expected newline after effect declaration"));
            }
        } else {
            return Err(self.error(ErrorKind::EarlyEof, Span::at(self.current_pos), "Expected newline after effect declaration"));
        }

        Ok(Effect {
            name: effect_name,
            parts: effect_parts,
            span: Span::new(effect_ident.span.start, effect_name_token.span.end),
        })
    }
    pub fn effect_arg(&mut self, first: Token) -> Result<EffectArg> {
        let arg_name = if let Some(token) = self.first() {
            if let TokenKind::Ident(ident) = token.kind {
                ident
            } else {
                return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Invalid argument name"));
            }
        } else {
            return Err(self.error(ErrorKind::UnexpectedToken, Span::at(self.current_pos), "Expected argument name"));
        };
        self.next();
        if let Some(token) = self.first() {
            if let TokenKind::Gt = token.kind {} else {
                self.next();
                return Err(self.error(ErrorKind::UnexpectedToken, token.span, "Expected '>' after argument name"));
            }
        } else {
            return Err(self.error(ErrorKind::UnexpectedToken, Span::at(self.current_pos), "Expected '>' after argument name"));
        }
        // unwrap is safe because first just worked
        let gt_token = self.next().unwrap();
        Ok(EffectArg {
            name: arg_name,
            binding_id: None,
            span: Span::new(first.span.start, gt_token.span.end),
        })
    }
}