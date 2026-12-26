use crate::analysis::ty::Ty;
use crate::analysis::typed_ast;
use crate::analysis::typed_ast::Variable;
use crate::parser::ast;
use anyhow::Result;
use crate::span::error::{ErrorKind, PError};

pub struct TypeChecker {

}
impl TypeChecker {
    pub fn check_expr(&mut self, expr: &ast::Expr) -> Result<typed_ast::Expr> {
        match &expr.kind {
            ast::ExprKind::Variable(var) => {
                self.check_variable(expr, var)
            }
            ast::ExprKind::Literal(lit) => {
                self.check_literal(expr, lit)
            }
            ast::ExprKind::Subscript(lhs, index) => {
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::Subscript(Box::new(self.check_expr(lhs)?), Box::new(self.check_expr(index)?)),
                    span: expr.span,
                    ty: Ty::Any,
                })
            }
            ast::ExprKind::Array(exprs) => {
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::Array(exprs.iter().map(|expr| self.check_expr(expr)).flatten().collect::<Vec<_>>()),
                    span: expr.span,
                    ty: Ty::Any,
                })
            }
            ast::ExprKind::Callable(kind, name, args, block) => {
                let typed_block = self.check_block(block)?;
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::Callable(*kind, name.clone(), args.clone(), typed_block),
                    ty: Ty::Void,
                    span: expr.span,
                })
            }
            ast::ExprKind::CallableCall(kind, name, args) => {
                let mut typed_args = Vec::new();
                for arg in args.iter() {
                    typed_args.push(self.check_expr(arg)?);
                }
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::CallableCall(*kind, name.clone(), typed_args),
                    ty: Ty::Void,
                    span: expr.span,
                })
            }
            ast::ExprKind::NativeFunction(name, binding_id, args, is_variadic, return_type) => {
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::NativeFunction(name.clone(), 
                                                              binding_id.expect("Name resolution failed to provide binding id."), 
                                                              args.iter().map(|arg| arg.clone().into()).collect(),
                                                              *is_variadic, *return_type),
                    ty: Ty::Void,
                    span: expr.span,
                })
            }
            ast::ExprKind::Block(block) => {
                self.check_block(block).map(|typed_block| typed_ast::Expr {
                    kind: typed_ast::ExprKind::Block(typed_block),
                    ty: Ty::Void,
                    span: expr.span,
                })
            }
            ast::ExprKind::Group(inner) => {
                self.check_expr(inner)
            }
            ast::ExprKind::If(cond, then, else_expr) => {
                self.check_if_stmt(expr, cond, then, else_expr.as_deref())
            }
            ast::ExprKind::While(cond, block) => {
                self.check_while_stmt(expr, cond, block)
            }
            ast::ExprKind::Return(inner_expr) => {
                Ok(typed_ast::Expr {
                    span: expr.span,
                    ty: Ty::Void,
                    kind: typed_ast::ExprKind::Return(Box::new(self.check_expr(inner_expr)?))
                })
            }
            ast::ExprKind::Set(lvalue, value) => {
                let typed_value = Box::new(self.check_expr(value)?);
                let lvalue = self.check_lvalue(lvalue)?;
                Ok(typed_ast::Expr {
                    span: expr.span,
                    kind: typed_ast::ExprKind::Set(lvalue, typed_value),
                    ty: Ty::Void,
                })
            }
            ast::ExprKind::UnOp(op, rhs) => {
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::UnOp((*op).into(), Box::new(self.check_expr(rhs)?)),
                    ty: Ty::Any,
                    span: expr.span,
                })
            }
            ast::ExprKind::UnOpLValue(op, lvalue) => {
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::UnOpLValue((*op).into(), self.check_lvalue(lvalue)?),
                    ty: Ty::Any,
                    span: expr.span,
                })
            }
            ast::ExprKind::BinOp(op, lhs, rhs) => {
                self.check_bin_op(expr, op, lhs, rhs)
            }
            ast::ExprKind::Call(ast::Call { name, args, span, binding_id, return_type }) => {
                let mut typed_args = Vec::new();
                for (arg, ctype) in args.iter() {
                    typed_args.push((self.check_expr(arg)?, *ctype));
                }
                Ok(typed_ast::Expr {
                    kind: typed_ast::ExprKind::Call(typed_ast::Call {
                        name: name.clone(),
                        binding_id: binding_id.expect("Name resolution failed to provide binding id."),
                        args: typed_args,
                        return_type: return_type.expect("Name resolution failed to provide return type."),
                        span: *span,
                    }),
                    ty: Ty::Void,
                    span: expr.span,
                })
            }
            ast::ExprKind::TypeOf(lhs, concrete_ty) => {
                Ok(typed_ast::Expr {
                    span: expr.span,
                    ty: Ty::Bool,
                    kind: typed_ast::ExprKind::TypeOf(Box::new(self.check_expr(lhs)?), concrete_ty.clone()),
                })
            }
        }
    }
    pub fn check_lvalue(&mut self, lvalue: &ast::LValue) -> Result<typed_ast::LValue> {
        match &lvalue.kind {
            ast::LValueKind::Variable(var) => {
                Ok(typed_ast::LValue {
                    kind: typed_ast::LValueKind::Variable(Variable {
                        name: var.name.clone(),
                        binding_id: var.binding_id.expect("Name resolution failed to provide binding id."),
                        span: var.span,
                    }),
                    span: lvalue.span,
                })
            }
            ast::LValueKind::Deref(inner_lvalue) => {
                Ok(typed_ast::LValue {
                    kind: typed_ast::LValueKind::Deref(Box::new(self.check_lvalue(inner_lvalue)?)),
                    span: lvalue.span,
                })
            }
        }
    }
    pub fn check_if_stmt(&mut self, expr: &ast::Expr, cond: &ast::Expr, then: &ast::Block, else_expr: Option<&ast::Expr>) -> Result<typed_ast::Expr> {
        let typed_cond = Box::new(self.check_expr(cond)?);
        let typed_then = self.check_block(then)?;
        let typed_else = match else_expr {
            Some(else_expr) => Some(Box::new(self.check_expr(else_expr)?)),
            None => None,
        };
        Ok(typed_ast::Expr {
            kind: typed_ast::ExprKind::If(typed_cond, typed_then, typed_else),
            ty: Ty::Void,
            span: expr.span,
        })
    }
    pub fn check_while_stmt(&mut self, expr: &ast::Expr, cond: &ast::Expr, block: &ast::Block) -> Result<typed_ast::Expr> {
        let typed_cond = Box::new(self.check_expr(cond)?);
        let typed_block = self.check_block(block)?;
        Ok(typed_ast::Expr {
            kind: typed_ast::ExprKind::While(typed_cond, typed_block),
            ty: Ty::Void,
            span: expr.span,
        })
    }
    pub fn check_block(&mut self, block: &ast::Block) -> Result<typed_ast::Block> {
        let mut typed_exprs = Vec::new();
        for expr in &block.exprs {
            typed_exprs.push(self.check_expr(expr)?);
        }
        Ok(typed_ast::Block {
            exprs: typed_exprs,
            span: block.span,
        })
    }
    pub fn check_bin_op(&mut self, expr: &ast::Expr, op: &ast::BinOpKind, lhs: &ast::Expr, rhs: &ast::Expr) -> Result<typed_ast::Expr> {
        let typed_lhs = self.check_expr(lhs)?;
        let typed_rhs = self.check_expr(rhs)?;
        let ty = if typed_lhs.ty != Ty::Any && typed_rhs.ty != Ty::Any && typed_lhs.ty == typed_rhs.ty {
            match *op {
                ast::BinOpKind::Add | ast::BinOpKind::Sub | ast::BinOpKind::Mul | ast::BinOpKind::Div | ast::BinOpKind::Mod => {
                    if typed_lhs.ty == Ty::Double {
                        Ty::Double
                    } else if typed_lhs.ty == Ty::Int {
                        Ty::Int
                    } else {
                        return Err(PError::new(ErrorKind::TypeMismatch, expr.span, format!("Cannot {} {:?}", typed_ast::BinOpKind::from(*op).to_string(), typed_lhs.ty)).into());
                    }
                }
                ast::BinOpKind::Gt | ast::BinOpKind::Lt | ast::BinOpKind::GtEq | ast::BinOpKind::LtEq | ast::BinOpKind::Eq | ast::BinOpKind::Ne => {
                    Ty::Bool
                }
            }
        } else if typed_lhs.ty == Ty::Any || typed_rhs.ty == Ty::Any {
            Ty::Any
        } else if typed_lhs.ty == Ty::Int && typed_rhs.ty == Ty::Double || typed_lhs.ty == Ty::Double && typed_rhs.ty == Ty::Int {
            match *op {
                ast::BinOpKind::Add | ast::BinOpKind::Sub | ast::BinOpKind::Mul | ast::BinOpKind::Div | ast::BinOpKind::Mod => {
                    Ty::Double
                }
                ast::BinOpKind::Gt | ast::BinOpKind::Lt | ast::BinOpKind::GtEq | ast::BinOpKind::LtEq | ast::BinOpKind::Eq | ast::BinOpKind::Ne => {
                    Ty::Bool
                }
            }
        } else {
            // now we've eliminated the case where neither are Any, or either are Any, so they must be different types
            return Err(PError::new(ErrorKind::TypeMismatch, expr.span, format!("Types do not match: {:?} and {:?}", typed_lhs.ty, typed_rhs.ty)).into());
        };
        Ok(typed_ast::Expr {
            kind: typed_ast::ExprKind::BinOp((*op).into(), Box::new(typed_lhs), Box::new(typed_rhs)),
            ty,
            span: expr.span,
        })
    }
    pub fn check_variable(&mut self, expr: &ast::Expr, variable: &ast::Variable) -> Result<typed_ast::Expr> {
        Ok(typed_ast::Expr {
            kind: typed_ast::ExprKind::Variable(Variable {
                name: variable.name.clone(),
                binding_id: variable.binding_id.expect("Name resolution failed to provide binding id."),
                span: variable.span,
            }),
            ty: Ty::Any,
            span: expr.span,
        })
    }
    pub fn check_literal(&mut self, expr: &ast::Expr, literal: &ast::LitKind) -> Result<typed_ast::Expr> {
        let ty = match literal {
            ast::LitKind::Int(_) => Ty::Int,
            ast::LitKind::Double(_) => Ty::Double,
            ast::LitKind::Text(_) => Ty::Text,
            ast::LitKind::Bool(_) => Ty::Bool,
        };
        Ok(typed_ast::Expr {
            kind: typed_ast::ExprKind::Literal(literal.clone().into()),
            ty,
            span: expr.span,
        })
    }
}