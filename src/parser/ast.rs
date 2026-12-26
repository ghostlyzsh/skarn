use std::ops::{Deref, DerefMut};
use crate::analysis::BindingId;
use crate::analysis::typed_ast::CType;
use crate::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallableKind {
    Effect,
    Expression,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Callable {
    pub kind: CallableKind,
    pub name: String,
    pub parts: Vec<CallablePart>,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub enum CallablePart {
    Ident(String),
    Arg(CallableArg),
    Optional(Vec<CallablePart>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct CallableArg {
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
    Callable(CallableKind, String, Vec<CallableArg>, Block),
    CallableCall(CallableKind, String, Vec<Expr>),
    NativeFunction(String, Option<BindingId>, Vec<NativeFunctionArg>, bool, CType), // bool: is variadic
    Set(LValue, Box<Expr>),
    While(Box<Expr>, Block),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    Block(Block),
    Return(Box<Expr>),

    // expressions
    UnOp(UnOpKind, Box<Expr>),
    UnOpLValue(UnOpLValueKind, LValue),
    BinOp(BinOpKind, Box<Expr>, Box<Expr>),
    TypeOf(Box<Expr>, ConcreteTy),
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
pub struct LValue {
    pub kind: LValueKind,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub enum LValueKind {
    Variable(Variable),
    Deref(Box<LValue>),
}
#[derive(Debug, Clone, PartialEq)]
pub enum LitKind {
    Int(i64),
    Double(f64),
    Text(String),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOpKind {
    Neg,
    Not,
    Deref,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOpLValueKind {
    Ref,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConcreteTy {
    Void,
    Int,
    Double,
    Text,
    Bool,
    Array,
    Pointer(Box<ConcreteTy>),
}
impl From<ConcreteTy> for u64 {
    fn from(value: ConcreteTy) -> Self {
        match value {
            ConcreteTy::Void => 0,
            ConcreteTy::Int => 1,
            ConcreteTy::Double => 2,
            ConcreteTy::Text => 3,
            ConcreteTy::Bool => 4,
            ConcreteTy::Array => 5,
            ConcreteTy::Pointer(ty) => {
                0x0000000100000000 + Self::from(*ty)
            },
        }
    }
}