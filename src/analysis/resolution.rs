use std::collections::HashMap;
use crate::parser::ast::{Expr, ExprKind, Variable};
use anyhow::Result;
use crate::analysis::BindingId;
use crate::span::error::{ErrorKind, PError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeType {
    Variable,
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    /// map of variable name to binding ID
    pub bindings: HashMap<String, BindingId>,
    pub scope_type: ScopeType,
}
impl Scope {
    pub fn new(scope_type: ScopeType) -> Self {
        Self {
            bindings: HashMap::new(),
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
            ExprKind::Set(var, value) => {
                self.resolve_expr(value)?;
                var.binding_id = Some(self.resolve_or_create_variable(var));

                Ok(())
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
                if let Some(else_expr) = else_block {
                    self.resolve_expr(else_expr)?;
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
            ExprKind::Group(inner) => self.resolve_expr(inner),
            ExprKind::Literal(_) => { Ok(()) }
            ExprKind::Effect(_, args, block) => {
                let previous_scope_stack = self.scopes.clone();
                self.scopes.clear();
                let mut scope = Scope::new(ScopeType::Block);
                scope.bindings.extend(args.iter_mut().map(|arg| {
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
            ExprKind::EffectCall(_, args) => {
                for expr in args.iter_mut() {
                    self.resolve_expr(expr)?;
                }
                Ok(())
            }
            ExprKind::NativeFunction(name, _) => {
                self.scopes.push(Scope::new(ScopeType::Variable));
                self.scopes.last_mut().unwrap().bindings.insert(name.clone(), BindingId::new());
                Ok(())
            }
        }
    }
    pub fn resolve_variable(&mut self, var: &Variable) -> Option<BindingId> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding_id) = scope.bindings.get(&var.name) {
                return Some(*binding_id);
            }
        }
        None
    }
    pub fn resolve_or_create_variable(&mut self, var: &Variable) -> BindingId {
        if let Some(binding_id) = self.resolve_variable(var) {
            println!("found binding id: {:?}", binding_id);
            binding_id
        } else {
            // Create a new binding
            let binding_id = BindingId::new();
            let mut new_scope = Scope::new(ScopeType::Variable);
            new_scope.bindings.insert(var.name.clone(), binding_id);
            self.scopes.push(new_scope);
            binding_id
        }
    }
}