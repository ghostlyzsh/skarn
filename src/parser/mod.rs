use crate::lexer::{Token, TokenKind};
use crate::lexer::TokenKind::*;
use crate::parser::ast::{BinOpKind, Block, Call, ConcreteTy, Callable, CallablePart, Expr, ExprKind, LitKind, NativeFunctionArg, UnOpKind, UnOpLValueKind, Variable, CallableKind};
use anyhow::{Error, Result};
use crate::analysis::typed_ast::CType;
use crate::span::error::{ErrorKind, PError};
use crate::span::error::ErrorKind::*;
use crate::span::{SourceFile, Span};

pub mod ast;
pub mod effect;
pub mod lvalue;

pub struct Parser<T: Iterator<Item = Token>> {
    tokenizer: T,
    current_pos: usize,
    line: usize,
    source_file: SourceFile,
    indentation_stack: Vec<usize>,
    effects: Option<Vec<Callable>>,
}
impl<T: Iterator<Item = Token> + Clone> Parser<T> {
    pub fn new(tokenizer: T, source_file: SourceFile) -> Self {
        Self {
            tokenizer,
            current_pos: 0,
            line: 0,
            source_file,
            indentation_stack: Vec::new(),
            effects: None,
        }
    }
    pub fn with_effects(mut self, effects: Vec<Callable>) -> Self {
        self.effects = Some(effects);
        self
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokenizer.next();
        if let Some(ref token) = token {
            self.current_pos += token.span.len();
            if token.kind == Whitespace {
                while let Some(Token { kind, span }) = self.first() {
                    if kind != Whitespace { break }
                    self.tokenizer.next();
                    self.current_pos += span.len();
                }
                let token = self.tokenizer.next();
                if let Some(ref token) = token {
                    self.current_pos += token.span.len();
                }
                return token;
            }
            if token.kind == Newline {
                self.line += 1;
            }
        }
        token
    }
    fn first(&mut self) -> Option<Token> {
        self.tokenizer.clone().find(|tok| tok.kind != Whitespace)
    }
    fn second(&mut self) -> Option<Token> {
        let mut tokenizer = self.tokenizer.clone();
        tokenizer.find(|tok| tok.kind != Whitespace);
        tokenizer.find(|tok| tok.kind != Whitespace)
    }
    pub fn is_eof(&self) -> bool {
        self.tokenizer.clone().next().is_none()
    }
    fn eat_until(&mut self, kind: TokenKind) {
        while let Some(next) = self.next() && next.kind != kind {}
    }

    pub fn expr_statement(&mut self) -> Result<Expr> {
        if let Some(peek) = self.first() {
            match peek.kind {
                Ident(ident) => {
                    match ident.as_str() {
                        "if" => return self.if_expr(),
                        "while" => return self.while_expr(),
                        "effect" => return self.effect(CallableKind::Effect),
                        "expression" => return self.effect(CallableKind::Expression),
                        name if let Some(Some(effect)) = self.effects.as_ref()
                            .map(|effects| effects.iter().find(|effect| effect.name == name)) => {
                                let effect = effect.clone();
                                if effect.kind == CallableKind::Expression {
                                    return self.effect_call(
                                        effect.kind,
                                        effect.parts.iter().filter(|part| matches!(part, CallablePart::Arg(_))).count(),
                                        &mut effect.parts.iter().skip(1),
                                    );
                                } else {
                                    return self.effect_call(
                                        effect.kind,
                                        effect.parts.iter().filter(|part| matches!(part, CallablePart::Arg(_))).count(),
                                        &mut effect.parts.iter(),
                                    );
                                }
                            }
                        "native" => return self.native_function(),
                        "return" => return self.return_stmt(),
                        _ => {}
                    }
                }
                Newline => {
                    self.next();
                    return self.expr_statement();
                }
                Indent(indent_amount) => {
                    if indent_amount != *self.indentation_stack.last().unwrap_or(&0) {
                        self.next();
                        return Err(self.error(IndentationError, peek.span, "Unexpected indentation"));
                    } else {
                        self.next();
                        return self.expr_statement();
                    }
                }
                _ => {}
            }
        }
        let expr = match self.expr() {
            Ok(expr) => expr,
            Err(e) => {
                // error recovery
                self.eat_until(Newline);
                return Err(e);
            }
        };
        let peek = self.first();
        if let Some(token) = &peek && token.kind == Newline {
            self.next();
        } else if peek.is_none() {} else {
            return Err(self.error(ExpectedNewline, expr.span, "Expected newline after expression"));
        }
        Ok(expr)
    }
    pub fn effect(&mut self, kind: CallableKind) -> Result<Expr> {
        // because top level effects are processed before this, we know the top level syntax is correct
        let Token { span: start_span, .. } = self.next().unwrap(); // consume 'effect'
        let ident = if let Some(Token { kind: Ident(ident), .. }) = self.first() {
            self.next();
            ident
        } else if kind == CallableKind::Expression {
            loop {
                if let Some(next) = self.first() {
                    match next.kind {
                        Lt => {
                            self.next(); // consume the '<'
                            let _ = self.effect_arg(next.clone());
                        }
                        Ident(_) => break,
                        Newline => {
                            return Err(self.error(UnexpectedToken, next.span, "Expected identifier in expression declaration"));
                        }
                        _ => {
                            self.next();
                        }
                    }
                } else {
                    return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected identifier in expression declaration"));
                }
            }
            if let Some(next) = self.next() {
                if let Ident(ident) = next.kind {
                    ident
                } else {
                    return Err(self.error(UnexpectedToken, Span::new(start_span.start, next.span.end), "Expected identifier in expression declaration"));
                }
            } else {
                return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected identifier in expression declaration"));
            }
        } else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected effect name"));
        };
        println!("Parsing effect: {}", ident);
        if let Some(effects) = self.effects.clone() {
            let Some(effect) = effects.iter().find(|effect| effect.name == ident) else {
                return Err(self.error(Confused, Span::at(self.current_pos), "Something went wrong: Effect not found"));
            };

            self.eat_until(Newline);
            if let Some(Token { kind, span }) = self.first() {
                if let Indent(indent_amount) = kind {
                    if indent_amount <= *self.indentation_stack.last().unwrap_or(&0) {
                        return Err(self.error(UnexpectedToken, span, "Expected indentation after effect declaration"));
                    }
                    self.indentation_stack.push(indent_amount);
                } else {
                    return Err(self.error(UnexpectedToken, span, "Expected indentation after effect declaration"));
                }
            }
            let block = self.block()?;
            self.indentation_stack.pop();
            Ok(Expr {
                span: Span::new(start_span.start, block.span.end),
                kind: ExprKind::Callable(kind, effect.name.clone(), effect.parts.iter().filter_map(|p| match p {
                    CallablePart::Arg(arg) => Some(arg.clone()),
                    _ => None,
                }).collect::<Vec<_>>(), block),
            })
        } else {
            Err(self.error(Confused, Span::at(self.current_pos), "Something went wrong: Parser not given effects"))
        }
    }
    pub fn effect_call<'a>(&mut self, kind: CallableKind, arg_count: usize, effect_parts_iter: &mut impl Iterator<Item = &'a CallablePart>) -> Result<Expr> {
        let Token { kind: Ident(name), span: start_span } = self.next().unwrap() else {
            panic!("Expected identifier for effect call, but got something else (how did this happen?)");
        }; // consume effect name
        let mut expr_args = Vec::new();
        loop {
            if self.is_eof() {
                break;
            }
            if let Some(Token { kind: Newline, .. }) = self.first() {
                if kind == CallableKind::Effect {
                    self.next();
                }
                break;
            }
            self.parse_effect_part(effect_parts_iter, &mut expr_args)?;
        }
        if expr_args.len() != arg_count {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Received wrong number of arguments for effect call"));
        }

        Ok(Expr {
            span: Span::new(start_span.start, expr_args.last().map(|expr| expr.span.end).unwrap_or(start_span.end)),
            kind: ExprKind::CallableCall(kind, name.clone(), expr_args),
        })
    }
    pub fn parse_effect_part<'a>(&mut self, effect_parts: &mut impl Iterator<Item = &'a CallablePart>, expr_args: &mut Vec<Expr>) -> Result<()> {
        let Some(next_part) = effect_parts.next() else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Received wrong number of arguments for effect call"));
        };
        match next_part {
            CallablePart::Ident(part_ident) => {
                if let Some(Token { kind: Ident(ident), .. }) = self.first() && ident == *part_ident {
                    self.next(); // consume identifier
                } else {
                    return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected identifier for effect call"));
                }
            }
            CallablePart::Optional(effect_parts) => {
                // error is thrown earlier if effect_parts is empty, so unwrap is safe
                let first = effect_parts.first().expect("Optional effect parts was empty");

                self.parse_optional_part(first, &mut effect_parts.iter(), expr_args)?;
            }
            CallablePart::Arg(_) => {
                expr_args.push(self.expr()?);
            }
        }
        Ok(())
    }
    pub fn parse_optional_part<'a>(&mut self, first: &CallablePart, effect_parts: &mut (impl Iterator<Item = &'a CallablePart> + Clone), expr_args: &mut Vec<Expr>) -> Result<bool> {
        effect_parts.next(); // consume first
        match first {
            CallablePart::Ident(part_ident) => {
                if let Some(Token { kind: Ident(ident), .. }) = self.first() && ident == *part_ident {
                    self.next(); // consume ident
                } else {
                    return Ok(false);
                }
            }
            CallablePart::Arg(_) => unreachable!(),
            CallablePart::Optional(optional) => {
                let first = optional.first().expect("Optional effect parts was empty");

                self.parse_optional_part(first, &mut optional.iter(), expr_args)?;
            }
        }
        // now we know we're in this optional
        loop {
            if self.is_eof() {
                break;
            }
            if effect_parts.clone().next().is_none() {
                break;
            }
            self.parse_effect_part(effect_parts, expr_args)?;
        }
        Ok(true)
    }
    pub fn native_function(&mut self) -> Result<Expr> {
        let Token { span: start_span, .. } = self.next().unwrap(); // consume 'native'
        let Token { kind: Ident(name), span: name_span } = self.next().unwrap() else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected native function name"));
        };
        if let Some(Token { kind, span }) = self.first() {
            if kind != OpenParen {
                return Err(self.error(UnexpectedToken, span, "Expected opening parenthesis \'(\'"));
            }
        } else {
            return Err(self.error(EarlyEof, Span::at(self.current_pos), "Expected opening parenthesis \'(\'"));
        }
        self.next(); // consume '('

        let mut args = Vec::new();
        let mut is_variadic = false;
        loop {
            if let Some(Token { kind, span }) = self.first() {
                match kind {
                    Ident(ident) => {
                        args.push(NativeFunctionArg {
                            name: ident,
                            ctype: CType::CString, // default type
                            span,
                        });
                        self.next(); // consume identifier
                        if let Some(Token { kind, .. }) = self.first() && kind == Colon {
                            self.next(); // consume ':'
                            if let Some(Token { kind, span }) = self.first() {
                                match kind {
                                    Ident(ctype) => {
                                        let ctype = CType::from_str(&ctype).ok_or_else(|| self.error(UnexpectedToken, span, "Unknown C type"))?;
                                        args.last_mut().unwrap().ctype = ctype;
                                        self.next(); // consume type identifier
                                    }
                                    _ => {
                                        return Err(self.error(UnexpectedToken, span, "Expected C type after ':'"));
                                    }
                                }
                            } else {
                                return Err(self.error(EarlyEof, Span::at(self.current_pos), "Expected C type after ':'"));
                            }
                        }
                    }
                    Ellipsis => {
                        self.next();
                        if let Some(Token { kind, span }) = self.first() {
                            if kind == CloseParen {
                                self.next(); // consume ')'
                                is_variadic = true;
                                break;
                            } else {
                                return Err(self.error(UnexpectedToken, span, "Expected closing parenthesis \')\' after \'...\'"));
                            }
                        } else {
                            return Err(self.error(EarlyEof, Span::at(self.current_pos), "Expected closing parenthesis \')\' after \'...\'"));
                        }
                    }
                    Comma => {
                        self.next(); // consume ','
                    }
                    CloseParen => {
                        self.next(); // consume ')'
                        break;
                    }
                    Newline => {
                        return Err(self.error(UnexpectedToken, span, "Expected argument name or closing parenthesis \')\', found new line"));
                    }
                    _ => {
                        return Err(self.error(UnexpectedToken, span, "Expected argument name or closing parenthesis \')\'"));
                    }
                }
            } else {
                return Err(self.error(EarlyEof, Span::at(self.current_pos), "Unexpected end of input"));
            }
        }
        let return_type = if let Some(Token { kind, span }) = self.first() && kind == ColonColon {
            self.next(); // consume '::'
            if let Some(Token { kind, span }) = self.first() && let Ident(ident) = kind {
                let ctype = CType::from_str(&ident).ok_or_else(|| self.error(UnexpectedToken, span, "Unknown C type"))?;
                self.next(); // consume type identifier
                ctype
            } else {
                return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected C type after \'::\'"));
            }
        } else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected '::' and return type"));
        };
        if let Some(Token { kind, span }) = self.first() {
            if kind != Newline {
                return Err(self.error(UnexpectedToken, span, "Expected newline after native function declaration"));
            }
            self.next(); // consume newline
        }

        Ok(Expr {
            span: Span::new(start_span.start, name_span.end),
            kind: ExprKind::NativeFunction(name.clone(), None, args, is_variadic, return_type),
        })
    }
    pub fn while_expr(&mut self) -> Result<Expr> {
        let Token { span: while_span, .. } = self.next().unwrap(); // consume 'while'

        let condition = self.expr()?;

        if let Some(Token { kind, span }) = self.first() && kind == Colon {
            if kind != Colon {
                return Err(self.error(UnexpectedToken, span, "Expected colon after while condition"));
            }
        } else {
            return Err(self.error(UnexpectedToken, Span::at(condition.span.end), "Expected colon after while condition"));
        }
        self.next(); // consume ':'

        if let Some(Token { kind, .. }) = self.first() && kind == Newline {
            self.next(); // consume newline
        } else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected newline after while condition"));
        }
        if let Some(Token { kind, span }) = self.first() {
            if let Indent(indent_amount) = kind {
                if indent_amount <= *self.indentation_stack.last().unwrap_or(&0) {
                    return Err(self.error(UnexpectedToken, span, "Expected indentation after while condition"));
                }
                self.indentation_stack.push(indent_amount);
            } else {
                return Err(self.error(UnexpectedToken, span, "Expected indentation after while condition"));
            }
        }

        // process block
        let block = self.block()?;

        self.indentation_stack.pop();

        Ok(Expr {
            span: Span::new(while_span.start, block.span.end),
            kind: ExprKind::While(Box::new(condition), block),
        })

    }
    pub fn if_expr(&mut self) -> Result<Expr> {
        let Token { span: if_span, .. } = self.next().unwrap(); // consume 'if'

        let condition = self.expr()?;

        if let Some(Token { kind, span }) = self.first() && kind == Colon {
            if kind != Colon {
                return Err(self.error(UnexpectedToken, span, "Expected colon after if condition"));
            }
        } else {
            return Err(self.error(UnexpectedToken, Span::at(condition.span.end), "Expected colon after if condition"));
        }
        self.next(); // consume ':'

        if let Some(Token { kind, .. }) = self.first() && kind == Newline {
            self.next(); // consume newline
        } else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected newline after if condition"));
        }
        if let Some(Token { kind, span }) = self.first() {
            if let Indent(indent_amount) = kind {
                if indent_amount <= *self.indentation_stack.last().unwrap_or(&0) {
                    return Err(self.error(UnexpectedToken, span, "Expected indentation after if condition"));
                }
                self.indentation_stack.push(indent_amount);
            } else {
                return Err(self.error(UnexpectedToken, span, "Expected indentation after if condition"));
            }
        }

        // process block
        let block = self.block()?;

        self.indentation_stack.pop();

        if let Some(token) = self.first() && let Indent(indent_amount) = token.kind {
            if let Some(Token { kind, span }) = self.second() && kind == Ident("else".to_string()) {
                if indent_amount != *self.indentation_stack.last().unwrap_or(&0) {
                    return Err(self.error(UnexpectedToken, token.span, "Unexpected indentation after if block"));
                }
                self.next();
            }
        }

        let mut else_expr = None;
        if let Some(Token { kind, span }) = self.first() {
            if let Ident(ident) = kind && ident == "else" {
                self.next(); // consume 'else'
                if let Some(Token { kind, .. }) = self.first() && kind == Colon {
                    self.next(); // consume ':'
                    if let Some(Token { kind, .. }) = self.first() && kind == Newline {
                        self.next(); // consume newline
                    } else {
                        return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected newline after else"));
                    }
                    if let Some(Token { kind, span }) = self.first() {
                        if let Indent(indent_amount) = kind {
                            if indent_amount <= *self.indentation_stack.last().unwrap_or(&0) {
                                return Err(self.error(UnexpectedToken, span, "Expected indentation after else"));
                            }
                            self.indentation_stack.push(indent_amount);
                        } else {
                            return Err(self.error(UnexpectedToken, span, "Expected indentation after else"));
                        }
                    }
                    let block = self.block()?;
                    self.indentation_stack.pop();

                    else_expr = Some(Expr {
                        span: Span::new(span.start, block.span.end),
                        kind: ExprKind::Block(block),
                    });
                } else if let Some(Token { kind, .. }) = self.first() && let Ident(ident) = kind && ident == "if" {
                    else_expr = Some(self.if_expr()?);
                } else {
                    return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected 'if' or ':' after 'else'"));
                }
            }
        }

        Ok(Expr {
            span: Span::new(if_span.start, block.span.end),
            kind: ExprKind::If(Box::new(condition), block, else_expr.map(Box::new)),
        })
    }
    pub fn return_stmt(&mut self) -> Result<Expr> {
        let Token { span: return_span, .. } = self.next().unwrap(); // consume 'return'

        let expr = self.expr()?;

        Ok(Expr {
            span: Span::new(return_span.start, expr.span.end),
            kind: ExprKind::Return(Box::new(expr)),
        })
    }
    pub fn set_expr(&mut self) -> Result<Expr> {
        // unwrap safe because we just confirmed this token exists
        let Token { span: start_span, .. } = self.next().unwrap();

        let lvalue = self.lvalue()?;

        if let Some(Token { kind, span }) = self.first() {
            if let Ident(ident) = kind && ident == "to" {} else {
                return Err(self.error(UnexpectedToken, span, "Expected \'to\' after variable in set expression"));
            }
        } else if self.is_eof() {
            return Err(self.error(EarlyEof, Span::at(self.current_pos), "Unexpected end of input"));
        } else {
            return Err(self.error(Confused, Span::at(self.current_pos), "Something went wrong"));
        };
        self.next();

        let expr = self.expr()?;

        Ok(Expr {
            span: Span::new(start_span.start, expr.span.end),
            kind: ExprKind::Set(lvalue, Box::new(expr)),
        })
    }
    pub fn block(&mut self) -> Result<Block> {
        let mut statements = Vec::new();
        loop {
            if let Some(Token { kind, .. }) = self.first() {
                if let Newline = kind {
                    self.next();
                    continue;
                }
                if let Indent(indent_amount) = kind
                    && indent_amount == *self.indentation_stack.last().unwrap_or(&0) {} else {
                    break;
                }
            } else {
                break;
            }
            self.next();
            let statement = self.expr_statement()?;
            statements.push(statement);
        }
        Ok(Block {
            span: Span::new(statements.first().map(|s| s.span.start).unwrap_or(self.current_pos),
                            statements.last().map(|s| s.span.end).unwrap_or(self.current_pos)),
            exprs: statements,
        })
    }

    pub fn expr(&mut self) -> Result<Expr> {
        if let Some(peek) = self.first() && let Ident(ident) = peek.kind {
            match ident.as_str() {
                "set" => return self.set_expr(),
                "call" => return self.call_expr(),
                name if let Some(Some(effect)) = self.effects.as_ref()
                    .map(|effects| effects.iter().find(|effect| effect.name == name && effect.kind == CallableKind::Expression)) => {
                    let effect = effect.clone();
                    return self.effect_call(
                        effect.kind,
                        effect.parts.iter().filter(|part| matches!(part, CallablePart::Arg(_))).count(),
                        &mut effect.parts.iter().skip(1),
                    );
                }
                _ => {}
            }
        }
        let expr = self.equality()?;
        if let Some(peek) = self.first() && let Ident(ident) = peek.kind {
            match ident.as_str() {
                "typeof" => {
                    return self.typeof_expr(expr);
                }
                name if let Some(Some(effect)) = self.effects.as_ref()
                    .map(|effects| effects.iter().find(|effect| effect.name == name && effect.kind == CallableKind::Expression)) => {
                    let effect = effect.clone();
                    // arg count - 1 because the first arg is the expression already parsed
                    let mut effect = self.effect_call(
                        effect.kind,
                        effect.parts.iter().filter(|part| matches!(part, CallablePart::Arg(_))).count() - 1,
                        &mut effect.parts.iter().skip(2),
                    )?;
                    let ExprKind::CallableCall(_, _, args) = &mut effect.kind else {
                        return Err(self.error(Confused, Span::at(self.current_pos), "Something went wrong: Effect call did not return CallableCall"));
                    };
                    args.insert(0, expr);

                    return Ok(effect);
                }
                _ => {}
            }
        }

        Ok(expr)
    }
    pub fn typeof_expr(&mut self, expr: Expr) -> Result<Expr> {
        self.next(); // consume 'typeof'

        if let Some(peek) = self.first() && let Ident(ident) = peek.kind {
            let ty = self.concrete_ty("Expected type after 'typeof'")?;
            println!("ty: {:?}", ty);
            Ok(Expr {
                span: Span::new(expr.span.start, peek.span.end),
                kind: ExprKind::TypeOf(Box::new(expr), ty),
            })
        } else {
            Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected type after 'typeof'"))
        }
    }
    pub fn concrete_ty(&mut self, err: impl AsRef<str>) -> Result<ConcreteTy> {
        if let Some(peek) = self.first() && let Ident(ident) = peek.kind {
            let ty = match ident.as_str() {
                "void" => ConcreteTy::Void,
                "int" => ConcreteTy::Int,
                "double" => ConcreteTy::Double,
                "text" => ConcreteTy::Text,
                "bool" => ConcreteTy::Bool,
                "array" => ConcreteTy::Array,
                "pointer" => {
                    self.next();
                    if let Some(peek) = self.first() && let Ident(ident) = peek.kind && ident == "to" {
                        self.next();
                        return Ok(ConcreteTy::Pointer(Box::new(self.concrete_ty(err)?)));
                    } else {
                        return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected 'to' after 'pointer'"));
                    }
                }
                _ => {
                    return Err(self.error(UnexpectedToken, peek.span, err.as_ref()));
                }
            };
            self.next();
            Ok(ty)
        } else {
            Err(self.error(UnexpectedToken, Span::at(self.current_pos), err.as_ref()))
        }
    }
    pub fn call_expr(&mut self) -> Result<Expr> {
        let Token { span: start_span, .. } = self.next().unwrap(); // consume 'call'
        let Token { kind: Ident(name), span: name_span } = self.next().unwrap() else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected function name after 'call'"));
        };

        let mut args = Vec::new();
        loop {
            if let Some(Token { kind, span }) = self.first() {
                match kind {
                    Newline => {
                        break;
                    }
                    _ => {
                        let expr = self.expr()?;

                        let ctype = if let Some(Token { kind, .. }) = self.first() && kind == Colon {
                            self.next(); // consume ':'
                            if let Some(Token { kind, span }) = self.first() && let Ident(ctype) = kind {
                                let ctype = CType::from_str(&ctype).ok_or_else(|| self.error(UnexpectedToken, span, "Unknown C type"))?;
                                self.next(); // consume type identifier
                                ctype
                            } else {
                                return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected argument name after colon"));
                            }
                        } else {
                            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected colon after argument"));
                        };
                        args.push((expr, ctype));
                    }
                }
            } else {
                break;
            }
        }

        Ok(Expr {
            span: Span::new(start_span.start, args.last().map(|(arg, _)| arg.span.end).unwrap_or(name_span.end)),
            kind: ExprKind::Call(Call {
                name,
                binding_id: None,
                span: Span::new(start_span.start, args.last().map(|(arg, _)| arg.span.end).unwrap_or(name_span.end)),
                args,
                return_type: None,
            }),
        })
    }
    pub fn variable(&mut self, span_start: usize) -> Result<Variable> {
        let name = if let Some(Token { kind, span }) = self.first() {
            if let Ident(ident) = kind {
                ident
            } else {
                return Err(self.error(UnexpectedToken, span, "Expected identifier"));
            }
        } else if self.is_eof() {
            return Err(self.error(EarlyEof, Span::at(self.current_pos), "Unexpected end of input"));
        } else {
            return Err(self.error(Confused, Span::at(self.current_pos), "Something went wrong"));
        };
        self.next();
        let last_span = if let Some(Token { kind, span }) = self.first() && kind == CloseBrace {
            span
        } else {
            return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected closing brace \'}\' for variable"));
        };
        self.next();
        Ok(Variable {
            name,
            binding_id: None,
            span: Span::new(span_start, last_span.end),
        })
    }
    pub fn equality(&mut self) -> Result<Expr> {
        let mut lhs = self.comparison()?;
        while let Some(Token { kind, .. }) = self.first() && (kind == Eq || kind == BangEqual) {
            let op = self.next().unwrap();
            let rhs = self.comparison()?;
            lhs = match op.kind {
                Eq => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Eq, Box::new(lhs), Box::new(rhs)),
                },
                BangEqual => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Ne, Box::new(lhs), Box::new(rhs)),
                },
                _ => unreachable!(),
            };
        }

        Ok(lhs)
    }
    pub fn comparison(&mut self) -> Result<Expr> {
        let mut lhs = self.term()?;
        while let Some(Token { kind, .. }) = self.first() && (kind == Gt || kind == Lt || kind == GtEq || kind == LtEq) {
            let op = self.next().unwrap();
            let rhs = self.term()?;
            lhs = match op.kind {
                Gt => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Gt, Box::new(lhs), Box::new(rhs)),
                },
                Lt => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Lt, Box::new(lhs), Box::new(rhs)),
                },
                GtEq => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::GtEq, Box::new(lhs), Box::new(rhs)),
                },
                LtEq => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::LtEq, Box::new(lhs), Box::new(rhs)),
                },
                _ => unreachable!(),
            };
        }

        Ok(lhs)
    }
    pub fn term(&mut self) -> Result<Expr> {
        let mut lhs = self.factor()?;
        while let Some(Token { kind, .. }) = self.first() && (kind == Plus || kind == Minus) {
            let op = self.next().unwrap();
            let rhs = self.factor()?;
            lhs = match op.kind {
                Plus => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Add, Box::new(lhs), Box::new(rhs)),
                },
                Minus => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Sub, Box::new(lhs), Box::new(rhs)),
                },
                _ => unreachable!(),
            };
        }

        Ok(lhs)
    }
    pub fn factor(&mut self) -> Result<Expr> {
        let mut lhs = self.unary()?;
        while let Some(Token { kind, .. }) = self.first() && (kind == Star || kind == Slash || kind == Percent) {
            let op = self.next().unwrap();
            let rhs = self.factor()?;
            lhs = match op.kind {
                Star => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Mul, Box::new(lhs), Box::new(rhs)),
                },
                Slash => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Div, Box::new(lhs), Box::new(rhs)),
                },
                Percent => Expr {
                    span: Span::new(lhs.span.start, rhs.span.end),
                    kind: ExprKind::BinOp(BinOpKind::Mod, Box::new(lhs), Box::new(rhs)),
                },
                _ => unreachable!(),
            };
        }

        Ok(lhs)
    }
    pub fn unary(&mut self) -> Result<Expr> {
        if let Some(Token { kind, .. }) = self.first() && (kind == Bang || kind == Minus || kind == Star) {
            let op = self.next().unwrap();
            let rhs = self.unary()?;
            match op.kind {
                Bang => return Ok(Expr {
                    span: Span::new(op.span.start, rhs.span.end),
                    kind: ExprKind::UnOp(UnOpKind::Not, Box::new(rhs)),
                }),
                Minus => return Ok(Expr {
                    span: Span::new(op.span.start, rhs.span.end),
                    kind: ExprKind::UnOp(UnOpKind::Neg, Box::new(rhs)),
                }),
                Star => return Ok(Expr {
                    span: Span::new(op.span.start, rhs.span.end),
                    kind: ExprKind::UnOp(UnOpKind::Deref, Box::new(rhs)),
                }),
                _ => {}
            }
        }
        if let Some(Token { kind, .. }) = self.first() && (kind == And) {
            let op = self.next().unwrap();
            let rhs = self.lvalue()?;
            match op.kind {
                And => return Ok(Expr {
                    span: Span::new(op.span.start, rhs.span.end),
                    kind: ExprKind::UnOpLValue(UnOpLValueKind::Ref, rhs),
                }),
                _ => {}
            }
        }

        self.subscript()
    }
    pub fn subscript(&mut self) -> Result<Expr> {
        let mut lhs = self.primary()?;

        while let Some(Token { kind, .. }) = self.first() && kind == OpenSquare {
            self.next();
            let index = self.expr()?;
            if let Some(Token { kind, span }) = self.first() {
                if kind == CloseSquare {
                    self.next();
                    lhs = Expr {
                        span: Span::new(lhs.span.start, span.end),
                        kind: ExprKind::Subscript(Box::new(lhs), Box::new(index)),
                    };
                } else {
                    return Err(self.error(UnexpectedToken, span, "Expected ']'"))
                }
            } else {
                return Err(self.error(UnexpectedToken, Span::at(self.current_pos), "Expected ']'"))
            }
        }
        Ok(lhs)
    }
    pub fn primary(&mut self) -> Result<Expr> {
        let Some(next) = self.next() else {
            return Err(self.error(EarlyEof, Span::at(self.current_pos), "Unexpected end of input"));
        };
        match next.kind {
            Int(n) => {
                Ok(Expr {
                    kind: ExprKind::Literal(LitKind::Int(n)),
                    span: next.span,
                })
            }
            Double(n) => {
                Ok(Expr {
                    kind: ExprKind::Literal(LitKind::Double(n)),
                    span: next.span,
                })
            }
            Text(str, did_close) => {
                if !did_close {
                    return Err(self.error(UnclosedString, next.span, "Unclosed string literal"));
                }
                if str.contains('\u{FFFD}') {
                    return Err(self.error(InvalidEscape, next.span, "Invalid escape sequence in string"));
                }
                Ok(Expr {
                    kind: ExprKind::Literal(LitKind::Text(str)),
                    span: next.span,
                })
            }
            Ident(ident) if ident == "true" => {
                Ok(Expr {
                    kind: ExprKind::Literal(LitKind::Bool(true)),
                    span: next.span,
                })
            }
            Ident(ident) if ident == "false" => {
                Ok(Expr {
                    kind: ExprKind::Literal(LitKind::Bool(false)),
                    span: next.span,
                })
            }
            OpenParen => {
                let expr = self.expr()?;
                match self.next() {
                    Some(Token { kind: CloseParen, span: close_paren_span }) => Ok(Expr {
                        kind: ExprKind::Group(Box::new(expr)),
                        span: Span::new(next.span.start, close_paren_span.end),
                    }),
                    _ => Err(self.error(UnexpectedToken, next.span, "Expected closing parenthesis \')\'")),
                }
            }
            OpenBrace => {
                let variable = self.variable(next.span.start)?;
                Ok(Expr {
                    span: Span::new(next.span.start, variable.span.end),
                    kind: ExprKind::Variable(variable),
                })
            }
            OpenSquare => {
                self.array(next.span.start)
            }
            Newline => Err(self.error(UnexpectedEndOfLine, next.span, "Unexpected end of line")),
            Unknown => Err(self.error(UnknownToken, next.span,
                          format!("Unknown character \'{}\'", next.span.get_slice(&self.source_file).unwrap()))),
            token_kind => {
                if token_kind == Eof {
                    Err(self.error_no_msg(EarlyEof, Span::zero()))
                } else {
                    Err(self.error(UnexpectedToken, next.span,
                        format!("Unexpected token \'{}\'", next.span.get_slice(&self.source_file).unwrap())))
                }
            },
        }
    }
    pub fn array(&mut self, start: usize) -> Result<Expr> {
        // '[' already consumed
        let mut exprs = Vec::new();
        loop {
            exprs.push(self.expr()?);
            if !matches!(self.first(), Some(Token { kind: Comma, .. })) {
                break;
            } else {
                self.next();
            }
        }
        let end = match self.first() {
            Some(Token { kind: CloseSquare, span }) => {
                self.next();
                span.end
            }
            Some(token) => {
                return Err(self.error(UnexpectedToken, token.span, "Expected ']' at end of array"));
            }
            None => return Err(self.error(EarlyEof, Span::at(self.current_pos), "Expected ']' at end of array")),
        };
        Ok(Expr {
            span: Span::new(start, end),
            kind: ExprKind::Array(exprs),
        })
    }

    fn error(&mut self, kind: ErrorKind, span: Span, message: impl ToString) -> Error {
        PError::new(kind, span, message).into()
    }
    fn error_no_msg(&mut self, kind: ErrorKind, span: Span) -> Error {
        PError::new_no_msg(kind, span).into()
    }
}