use std::fmt::Display;
use std::ops::{Deref, DerefMut};
use inkwell::types::{BasicType, BasicTypeEnum};
use crate::analysis::BindingId;
use crate::analysis::ty::Ty;
use crate::codegen::CodegenContext;
use crate::parser::ast;
use crate::parser::ast::ConcreteTy;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Variable(Variable),
    Literal(LitKind),
    Array(Vec<Expr>),

    Callable(ast::CallableKind, String, Vec<ast::CallableArg>, Block),
    CallableCall(ast::CallableKind, String, Vec<Expr>),
    NativeFunction(String, BindingId, Vec<NativeFunctionArg>, bool, CType), // function name, argument names, is variadic
    Set(LValue, Box<Expr>),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    While(Box<Expr>, Block),
    Block(Block),
    Return(Box<Expr>),

    UnOp(UnOpKind, Box<Expr>),
    UnOpLValue(UnOpLValueKind, LValue),
    BinOp(BinOpKind, Box<Expr>, Box<Expr>),
    TypeOf(Box<Expr>, ConcreteTy),
    Subscript(Box<Expr>, Box<Expr>),
    Group(Box<Expr>),
    Call(Call),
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
impl From<ast::LitKind> for LitKind {
    fn from(lit: ast::LitKind) -> Self {
        match lit {
            ast::LitKind::Int(n) => LitKind::Int(n),
            ast::LitKind::Double(n) => LitKind::Double(n),
            ast::LitKind::Text(s) => LitKind::Text(s),
            ast::LitKind::Bool(b) => LitKind::Bool(b),
        }
    }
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
impl From<ast::UnOpKind> for UnOpKind {
    fn from(value: ast::UnOpKind) -> Self {
        match value {
            ast::UnOpKind::Neg => UnOpKind::Neg,
            ast::UnOpKind::Not => UnOpKind::Not,
            ast::UnOpKind::Deref => UnOpKind::Deref,
        }
    }
}
impl From<ast::UnOpLValueKind> for UnOpLValueKind {
    fn from(value: ast::UnOpLValueKind) -> Self {
        match value {
            ast::UnOpLValueKind::Ref => UnOpLValueKind::Ref,
        }
    }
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
impl From<ast::BinOpKind> for BinOpKind {
    fn from(op: ast::BinOpKind) -> Self {
        match op {
            ast::BinOpKind::Add => BinOpKind::Add,
            ast::BinOpKind::Sub => BinOpKind::Sub,
            ast::BinOpKind::Mul => BinOpKind::Mul,
            ast::BinOpKind::Div => BinOpKind::Div,
            ast::BinOpKind::Mod => BinOpKind::Mod,
            ast::BinOpKind::Gt => BinOpKind::Gt,
            ast::BinOpKind::Lt => BinOpKind::Lt,
            ast::BinOpKind::GtEq => BinOpKind::GtEq,
            ast::BinOpKind::LtEq => BinOpKind::LtEq,
            ast::BinOpKind::Eq => BinOpKind::Eq,
            ast::BinOpKind::Ne => BinOpKind::Ne,
        }
    }
}
impl Display for BinOpKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let op_str = match self {
            BinOpKind::Add => "add",
            BinOpKind::Sub => "subtract",
            BinOpKind::Mul => "multiply",
            BinOpKind::Div => "divide",
            BinOpKind::Mod => "modulo",
            BinOpKind::Gt => "greater than",
            BinOpKind::Lt => "less than",
            BinOpKind::GtEq => "greater than or equal to",
            BinOpKind::LtEq => "less than or equal to",
            BinOpKind::Eq => "equal to",
            BinOpKind::Ne => "not equal to",
        };
        write!(f, "{}", op_str)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: String,
    pub binding_id: BindingId,
    pub args: Vec<(Expr, CType)>,
    pub return_type: CType,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq)]
pub struct NativeFunctionArg {
    pub name: String,
    pub ctype: CType,
    pub span: Span,
}
impl From<ast::NativeFunctionArg> for NativeFunctionArg {
    fn from(arg: ast::NativeFunctionArg) -> Self {
        NativeFunctionArg {
            name: arg.name,
            ctype: arg.ctype,
            span: arg.span,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CType {
    Void,
    Int,
    Float,
    Double,
    CString,
    Bool,
}
impl CType {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "void" => Some(CType::Void),
            "int" => Some(CType::Int),
            "float" => Some(CType::Float),
            "double" => Some(CType::Double),
            "cstring" => Some(CType::CString),
            "bool" => Some(CType::Bool),
            _ => None,
        }
    }
    pub fn as_llvm_type<'ctx, 'a>(&self, context: &mut CodegenContext<'ctx, 'a>) -> Option<BasicTypeEnum<'ctx>> {
        match self {
            CType::Void => None,
            CType::Int => Some(context.context.i64_type().as_basic_type_enum()),
            CType::Float => Some(context.context.f32_type().as_basic_type_enum()),
            CType::Double => Some(context.context.f64_type().as_basic_type_enum()),
            CType::CString => Some(context.context.ptr_type(inkwell::AddressSpace::default()).as_basic_type_enum()),
            CType::Bool => Some(context.context.bool_type().as_basic_type_enum()),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    pub binding_id: BindingId,
    pub span: Span,
}