use std::collections::HashMap;
use crate::parser::ast::{Call, Expr, ExprKind, LValue, LValueKind, Variable};
use anyhow::Result;
use crate::analysis::BindingId;
use crate::analysis::typed_ast::CType;
use crate::span::error::{ErrorKind, PError};
use crate::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeType {
    Variable,
    NativeFunction,
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    /// map of variable name to binding ID
    pub variable_bindings: HashMap<String, BindingId>,
    pub native_bindings: HashMap<String, (BindingId, CType)>,
    pub scope_type: ScopeType,
}
impl Scope {
    pub fn new(scope_type: ScopeType) -> Self {
        Self {
            variable_bindings: HashMap::new(),
            native_bindings: HashMap::new(),
            scope_type,
        }
    }
}

pub struct Resolver {
    /// stack of lexical scopes, innermost scope at the end
    scopes: Vec<Scope>,
}
impl Default for Resolver {
    fn default() -> Self {
        Self::new()
    }
}
impl Resolver {
    pub fn new() -> Self {
        Self {
            scopes: vec![],
        }
    }

    pub fn resolve_expr(&mut self, expr: &mut Expr) -> Result<()> {
        match &mut expr.kind {
            ExprKind::Variable(var) => {
                // Resolve the variable's binding ID here
                if let Some(binding_id) = self.resolve_variable(var) {
                    var.binding_id = Some(binding_id);

                    Ok(())
                } else {
                    Err(PError::new(
                        ErrorKind::UnresolvedVariable,
                        expr.span,
                        format!("Unresolved variable: \"{}\"", var.name),
                    ).into())
                }
            }
            ExprKind::Set(lvalue, value) => {
                self.resolve_expr(value)?;
                self.resolve_or_create_lvalue(lvalue)?;

                Ok(())
            }
            ExprKind::UnOp(_, rhs) => {
                self.resolve_expr(rhs)
            }
            ExprKind::UnOpLValue(_, lvalue) => {
                self.resolve_lvalue(lvalue)
            }
            ExprKind::BinOp(_, lhs, rhs) => {
                self.resolve_expr(lhs)?;
                self.resolve_expr(rhs)
            }
            ExprKind::If(cond, block, else_block) => {
                self.scopes.push(Scope::new(ScopeType::Block));
                self.resolve_expr(cond)?;
                for expr in block.exprs.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                self.scopes.pop();
                if let Some(else_expr) = else_block {
                    self.scopes.push(Scope::new(ScopeType::Block));
                    self.resolve_expr(else_expr)?;
                    self.scopes.pop();
                }
                Ok(())
            }
            ExprKind::While(cond, block) => {
                self.scopes.push(Scope::new(ScopeType::Block));
                self.resolve_expr(cond)?;
                for expr in block.exprs.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                self.scopes.pop();
                Ok(())
            }
            ExprKind::Block(block) => {
                self.scopes.push(Scope::new(ScopeType::Block));
                for expr in block.exprs.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                self.scopes.pop();
                Ok(())
            }
            ExprKind::Return(expr) => {
                self.resolve_expr(expr)
            }
            ExprKind::Group(inner) => self.resolve_expr(inner),
            ExprKind::Literal(_) => { Ok(()) }
            ExprKind::Callable(_, _, args, block) => {
                let previous_scope_stack = self.scopes.clone();
                self.scopes = self.scopes.iter().filter(|scope| scope.scope_type == ScopeType::NativeFunction).cloned().collect::<Vec<Scope>>();
                let mut scope = Scope::new(ScopeType::Block);
                scope.variable_bindings.extend(args.iter_mut().map(|arg| {
                    let binding_id = BindingId::new();
                    arg.binding_id = Some(binding_id);
                    (arg.name.clone(), binding_id)
                }));
                self.scopes.push(scope);
                for expr in block.exprs.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                self.scopes.clear();
                self.scopes = previous_scope_stack;
                Ok(())
            }
            ExprKind::CallableCall(_, _, args) => {
                for expr in args.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                Ok(())
            }
            ExprKind::NativeFunction(name, binding_id, _, _, return_type) => {
                self.scopes.push(Scope::new(ScopeType::NativeFunction));
                let new_binding_id = BindingId::new();
                self.scopes.last_mut().unwrap().native_bindings.insert(name.clone(), (new_binding_id, *return_type));
                *binding_id = Some(new_binding_id);
                Ok(())
            }
            ExprKind::Call(Call { name, binding_id, args, span, return_type }) => {
                (*binding_id, *return_type) = if let Some((id, ctype)) = self.resolve_native(name) {
                    (Some(id), Some(ctype))
                } else {
                    return Err(PError::new(
                        ErrorKind::UnresolvedNativeFunction,
                        Span::new(span.start + 5, span.start + 5 + name.len()),
                        format!("Unresolved native function: \"{}\"", name),
                    ).into());
                };
                for (expr, _) in args.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                Ok(())
            }
            ExprKind::Array(exprs) => {
                for expr in exprs {
                    self.resolve_expr(expr)?;
                }
                Ok(())
            }
            ExprKind::Subscript(lhs, index) => {
                self.resolve_expr(lhs)?;
                self.resolve_expr(index)?;
                Ok(())
            }
            ExprKind::TypeOf(lhs, _) => {
                self.resolve_expr(lhs)?;
                Ok(())
            }
        }
    }
    pub fn resolve_or_create_lvalue(&mut self, lvalue: &mut LValue) -> Result<()> {
        match lvalue.kind {
            LValueKind::Variable(ref mut var) => {
                var.binding_id = Some(self.resolve_or_create_variable(var));
            }
            LValueKind::Deref(ref mut lvalue) => {
                self.resolve_or_create_lvalue(lvalue)?;
            }
        }
        Ok(())
    }
    pub fn resolve_lvalue(&mut self, lvalue: &mut LValue) -> Result<()> {
        match &mut lvalue.kind {
            LValueKind::Variable(var) => {
                if let Some(binding_id) = self.resolve_variable(var) {
                    var.binding_id = Some(binding_id);
                    Ok(())
                } else {
                    Err(PError::new(
                        ErrorKind::UnresolvedVariable,
                        lvalue.span,
                        format!("Unresolved variable: \"{}\"", var.name),
                    ).into())
                }
            }
            LValueKind::Deref(inner_lvalue) => {
                self.resolve_lvalue(inner_lvalue)
            }
        }
    }
    pub fn resolve_native(&mut self, name: &String) -> Option<(BindingId, CType)> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding_id) = scope.native_bindings.get(name) {
                return Some(*binding_id);
            }
        }
        None
    }
    pub fn resolve_variable(&mut self, var: &Variable) -> Option<BindingId> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding_id) = scope.variable_bindings.get(&var.name) {
                return Some(*binding_id);
            }
        }
        None
    }
    pub fn resolve_or_create_variable(&mut self, var: &Variable) -> BindingId {
        if let Some(binding_id) = self.resolve_variable(var) {
            binding_id
        } else {
            // Create a new binding
            let binding_id = BindingId::new();
            let mut new_scope = Scope::new(ScopeType::Variable);
            new_scope.variable_bindings.insert(var.name.clone(), binding_id);
            self.scopes.push(new_scope);
            binding_id
        }
    }
}