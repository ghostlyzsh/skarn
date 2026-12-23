use std::ops::{Deref, DerefMut};
use crate::analysis::BindingId;
use crate::analysis::typed_ast::CType;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub name: String,
    pub args: Vec<EffectArg>,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub struct EffectArg {
    pub name: String,
    pub binding_id: Option<BindingId>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    // literal-like
    Variable(Variable),
    Literal(LitKind),
    Array(Vec<Expr>),

    // statements
    Effect(String, Vec<EffectArg>, Block),
    EffectCall(String, Vec<Expr>),
    NativeFunction(String, Option<BindingId>, Vec<NativeFunctionArg>, bool, CType), // bool: is variadic
    Set(Variable, Box<Expr>),
    While(Box<Expr>, Block),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    Block(Block),

    // expressions
    BinOp(BinOpKind, Box<Expr>, Box<Expr>),
    Subscript(Box<Expr>, Box<Expr>),
    Call(Call),
    Group(Box<Expr>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub exprs: Vec<Expr>,
    pub span: Span,
}
impl Deref for Block {
    type Target = Vec<Expr>;
    fn deref(&self) -> &Self::Target {
        &self.exprs
    }
}
impl DerefMut for Block {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.exprs
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LitKind {
    Number(f64),
    Text(String),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOpKind {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Gt,
    Lt,
    GtEq,
    LtEq,
    Eq,
    Ne,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: String,
    pub binding_id: Option<BindingId>,
    pub args: Vec<(Expr, CType)>,
    pub return_type: Option<CType>,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub struct NativeFunctionArg {
    pub name: String,
    pub ctype: CType,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    pub binding_id: Option<BindingId>,
    pub span: Span,
}