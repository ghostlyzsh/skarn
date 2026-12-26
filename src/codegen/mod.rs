use std::collections::HashMap;
use std::path::Path;
use crate::span::SourceFile;
use anyhow::{anyhow, Result};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Module;
use inkwell::{AddressSpace, IntPredicate, OptimizationLevel};
use inkwell::llvm_sys::core::{LLVMGetCastOpcode};
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::types::{AsTypeRef, BasicMetadataTypeEnum, BasicType, BasicTypeEnum, IntType, StructType};
use inkwell::values::{AnyValue as iAnyValue, AnyValueEnum, AsValueRef, BasicValue, BasicValueEnum, FunctionValue, InstructionOpcode, IntValue, PointerValue};
use crate::analysis::BindingId;
use crate::analysis::typed_ast::{BinOpKind, Block, CType, Call, Expr, ExprKind, LValue, LValueKind, LitKind, NativeFunctionArg, UnOpKind, UnOpLValueKind, Variable};
use crate::parser::ast::{ConcreteTy, CallableArg, CallableKind};

const VOID_ID: u64 = 0;
const INT_ID: u64 = 1;
const DOUBLE_ID: u64 = 2;
const TEXT_ID: u64 = 3;
const BOOL_ID: u64 = 4;
const ARRAY_ID: u64 = 5;

#[derive(Debug, Clone, Copy)]
pub struct AnyVariable<'ctx> {
    pub type_id: PointerValue<'ctx>,
    pub type_id_ptr: Option<PointerValue<'ctx>>,
    pub value: PointerValue<'ctx>,
}
impl<'a> AnyVariable<'a> {
    pub fn new(type_id: PointerValue<'a>, type_id_ptr: Option<PointerValue<'a>>, value: PointerValue<'a>) -> AnyVariable<'a> {
        Self { type_id, type_id_ptr, value }
    }
}
/// AnyValue is essentially a tagged union.
/// Type ids: 0: Void, 1: Int, 2: Double, 3: Text, 4: Bool, 5: Array
#[derive(Debug, Clone, Copy)]
pub struct AnyValue<'ctx> {
    pub type_id: IntValue<'ctx>,
    pub type_id_ptr: Option<PointerValue<'ctx>>,
    pub value: IntValue<'ctx>,
}
impl<'a> AnyValue<'a> {
    pub fn new(type_id: IntValue<'a>, value: IntValue<'a>) -> AnyValue<'a> {
        Self { type_id, type_id_ptr: None, value }
    }
    pub fn new_void<'ctx: 'a>(context: &CodegenContext<'ctx, 'a>) -> Self {
        let void_id = context.type_id_type.const_int(VOID_ID, false);
        let value = context.context.i64_type().const_int(0, false);
        Self { type_id: void_id, type_id_ptr: None, value }
    }
    pub fn new_int<'ctx: 'a>(context: &CodegenContext<'ctx, 'a>, value: i64) -> AnyValue<'a> {
        let int_id = context.type_id_type.const_int(INT_ID, false);
        let value = context.value_type.const_int(value.cast_unsigned(), false);
        Self { type_id: int_id, type_id_ptr: None, value }
    }
    pub fn new_double<'ctx: 'a>(context: &CodegenContext<'ctx, 'a>, value: f64) -> AnyValue<'a> {
        let double_id = context.type_id_type.const_int(DOUBLE_ID, false);
        let value = context.value_type.const_int(value.to_bits(), false);
        Self { type_id: double_id, type_id_ptr: None, value }
    }
    pub fn new_text<'ctx: 'a>(context: &CodegenContext<'ctx, 'a>, value: &String) -> AnyValue<'a> {
        let text_id = context.type_id_type.const_int(TEXT_ID, false);
        let value = {
            let global_var = context.module.add_global(context.context.i8_type().array_type(value.len() as u32), None, ".str");
            global_var.set_initializer(&context.context.i8_type().const_array(&value.as_bytes().iter().map(|c| context.context.i8_type().const_int(*c as u64, false)).collect::<Vec<_>>()));
            global_var.set_constant(true);
            global_var.as_pointer_value().const_to_int(context.value_type)
        };
        Self { type_id: text_id, type_id_ptr: None, value }
    }
    pub fn new_bool<'ctx: 'a>(context: &CodegenContext<'ctx, 'a>, value: bool) -> AnyValue<'a> {
        let bool_id = context.type_id_type.const_int(BOOL_ID, false);
        let value = context.value_type.const_int(if value { 1 } else { 0 }, false);
        Self { type_id: bool_id, type_id_ptr: None, value }
    }
    pub fn new_array<'ctx: 'a>(context: &mut CodegenContext<'ctx, 'a>, size: usize) -> AnyValue<'a> {
        let type_id = context.type_id_type.const_int(ARRAY_ID, false);
        let value = unsafe {
            let int_type = context.context.i64_type();
            let malloc = context.get_malloc();
            let list_ptr = context.builder.build_call(
                malloc,
                &[int_type.const_int((size*2 * size_of::<usize>()) as u64, false).into()],
                "",
            ).unwrap();
            let list_ty = context.get_list_ty();
            let list = context.builder.build_insert_value(
                list_ty.get_undef(),
                int_type.const_int(size as u64, false),
                0,
                "",
            ).unwrap();
            let list = context.builder.build_insert_value(
                list,
                list_ptr.as_any_value_enum().into_pointer_value(),
                1,
                "",
            ).unwrap();
            let ptr_to_list = context.builder.build_call(
                malloc,
                &[list_ty.size_of().unwrap().into()],
                "list_alloc",
            ).unwrap().try_as_basic_value().unwrap_basic().into_pointer_value();
            context.builder.build_store(ptr_to_list, list).unwrap();
            context.builder.build_ptr_to_int(ptr_to_list.as_any_value_enum().into_pointer_value(), context.context.i64_type(), "").unwrap()
        };
        Self {
            type_id,
            type_id_ptr: None,
            value,
        }
    }
    pub fn new_from_value<'ctx: 'a>(context: &mut CodegenContext<'ctx, 'a>, ctype: CType, value: AnyValueEnum<'a>) -> Result<AnyValue<'a>> { unsafe {
        match ctype {
            CType::Void => {
                Ok(Self::new_void(context))
            }
            CType::Int => {
                Ok(Self::new(context.context.i64_type().const_int(1, false),
                          context.builder.build_bit_cast(BasicValueEnum::try_from(value).unwrap(), context.value_type, "cast_int")?.into_int_value()))
            }
            CType::Float => {
                Ok(Self::new(context.context.i64_type().const_int(1, false),
                             context.builder.build_bit_cast(BasicValueEnum::try_from(value).unwrap(), context.value_type, "cast_float")?.into_int_value()))
            }
            CType::Double => {
                Ok(Self::new(context.context.i64_type().const_int(1, false),
                             context.builder.build_bit_cast(BasicValueEnum::try_from(value).unwrap(), context.value_type, "cast_double")?.into_int_value()))
            }
            CType::CString => {
                Ok(Self::new(context.context.i64_type().const_int(2, false),
                          context.builder.build_ptr_to_int(value.into_pointer_value(), context.value_type, "cast_cstring")?))
            }
            CType::Bool => {
                Ok(Self::new(context.context.i64_type().const_int(3, false),
                             context.builder.build_cast(LLVMGetCastOpcode(value.as_value_ref(), 0, context.value_type.as_type_ref(), 0).into(),
                                                        BasicValueEnum::try_from(value).unwrap(), context.value_type, "cast_bool")?.into_int_value()))
            }
        }
    } }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum RuntimeFunction {
    DynamicAdd,
    DynamicSub,
    DynamicMul,
    DynamicDiv,
    DynamicMod,
    DynamicNeg,
    DynamicNot,
    DynamicGt,
    DynamicLt,
    DynamicGtEq,
    DynamicLtEq,
    DynamicEq,
    DynamicNe,
}

#[derive(Debug)]
pub struct CodegenContext<'ctx, 'a> {
    pub source_file: SourceFile,
    pub context: &'ctx Context,
    pub builder: &'a Builder<'ctx>,
    pub module: &'a Module<'ctx>,
    pub runtime_module: Module<'ctx>,
    pub target_machine: TargetMachine,

    pub type_id_type: IntType<'ctx>,
    pub value_type: IntType<'ctx>,
    pub any_value_type: StructType<'ctx>,
    pub named_values: HashMap<BindingId, (String, AnyVariable<'a>)>,
    pub list_ty: Option<StructType<'ctx>>,
    pub runtime_functions: HashMap<RuntimeFunction, FunctionValue<'ctx>>,
}
impl<'ctx, 'a> CodegenContext<'ctx, 'a> {
    pub fn new(source_file: SourceFile, context: &'ctx Context, builder: &'a Builder<'ctx>, module: &'a Module<'ctx>) -> Self {
        let type_id_type = context.i64_type();
        let value_type = context.i64_type();
        let any_value_type = context.struct_type(&[type_id_type.into(), value_type.into()], false);

        let target_triple = TargetMachine::get_default_triple();
        Target::initialize_all(&InitializationConfig::default());
        let target = Target::from_triple(&target_triple).unwrap();
        let target_machine = target.create_target_machine(
            &target_triple,
            "generic",
            "",
            OptimizationLevel::None,
            RelocMode::PIC,
            CodeModel::Default,
        ).unwrap();
        module.set_triple(&target_triple);
        module.set_data_layout(&target_machine.get_target_data().get_data_layout());

        let bitcode_buffer = MemoryBuffer::create_from_file(Path::new(&(env!("OUT_DIR").to_string() + "/runtime.bc"))).unwrap();
        let runtime_module = context.create_module_from_ir(bitcode_buffer).unwrap();
        module.link_in_module(runtime_module.clone()).unwrap();
        Self {
            source_file,
            context,
            builder: &builder,
            module: &module,
            runtime_module,
            target_machine,
            type_id_type,
            value_type,
            any_value_type,
            named_values: HashMap::new(),
            list_ty: None,
            runtime_functions: HashMap::new(),
        }
    }
    pub fn get_runtime_function(&mut self, func: RuntimeFunction) -> FunctionValue<'ctx> {
        if let Some(llvm_func) = self.runtime_functions.get(&func) {
            *llvm_func
        } else {
            let llvm_func = {
                let func_name = match func {
                    RuntimeFunction::DynamicAdd => "dynamic_add",
                    RuntimeFunction::DynamicSub => "dynamic_sub",
                    RuntimeFunction::DynamicMul => "dynamic_mul",
                    RuntimeFunction::DynamicDiv => "dynamic_div",
                    RuntimeFunction::DynamicMod => "dynamic_mod",
                    RuntimeFunction::DynamicNeg => "dynamic_neg",
                    RuntimeFunction::DynamicNot => "dynamic_not",
                    RuntimeFunction::DynamicGt => "dynamic_gt",
                    RuntimeFunction::DynamicLt => "dynamic_lt",
                    RuntimeFunction::DynamicGtEq => "dynamic_gteq",
                    RuntimeFunction::DynamicLtEq => "dynamic_lteq",
                    RuntimeFunction::DynamicEq => "dynamic_eq",
                    RuntimeFunction::DynamicNe => "dynamic_ne",
                };
                self.module.get_function(func_name).unwrap()
            };
            self.runtime_functions.insert(func, llvm_func);
            llvm_func
        }
    }
    pub fn get_list_ty(&mut self) -> StructType<'ctx> {
        if let Some(list_ty) = self.list_ty {
            list_ty
        } else {
            let list = self.context.opaque_struct_type(".list");
            list.set_body(&[self.context.i64_type().as_basic_type_enum(), self.context.ptr_type(AddressSpace::default()).as_basic_type_enum()], false);
            self.list_ty = Some(list);
            list
        }
    }

    pub fn get_malloc(&self) -> FunctionValue<'ctx> {
        let function = self.module.get_function("malloc").unwrap_or({
            let function_ty = self.context.ptr_type(AddressSpace::default())
                .fn_type(&[self.context.i64_type().into()], false);
            self.module.add_function("malloc", function_ty, None)
        });
        function
    }

    pub fn cast_value(&mut self, value: AnyValue<'a>, target_llvm_type: BasicTypeEnum<'a>) -> Result<BasicValueEnum<'a>> {
        unsafe {
            if target_llvm_type.is_pointer_type() {
                let value_value = self.builder.build_int_to_ptr(value.value, target_llvm_type.into_pointer_type(), "cast_to_ptr")?;
                return Ok(value_value.as_basic_value_enum());
            }

            let function = self.builder.get_insert_block().unwrap().get_parent().unwrap();
            let str_bb = self.context.append_basic_block(function, "cast_str");
            let other_bb = self.context.append_basic_block(function, "cast_other");
            let after_bb = self.context.append_basic_block(function, "after");

            let is_str = self.builder.build_int_compare(IntPredicate::EQ, value.type_id, self.type_id_type.const_int(TEXT_ID, false), "is_str")?;
            self.builder.build_conditional_branch(is_str, str_bb, other_bb)?;

            self.builder.position_at_end(str_bb);
            let str_cast = self.builder.build_cast(LLVMGetCastOpcode(value.value.as_value_ref(), 0, target_llvm_type.as_type_ref(), 0).into(),
                                         value.value, target_llvm_type, "cast_str")?;
            self.builder.build_unconditional_branch(after_bb)?;
            let str_bb = self.builder.get_insert_block().unwrap();

            self.builder.position_at_end(other_bb);
            let other_cast = self.builder.build_bit_cast(value.value, target_llvm_type, "cast_other")?;
            self.builder.build_unconditional_branch(after_bb)?;
            let other_bb = self.builder.get_insert_block().unwrap();

            self.builder.position_at_end(after_bb);
            let phi = self.builder.build_phi(target_llvm_type, "cast_phi")?;
            phi.add_incoming(&[(&str_cast, str_bb), (&other_cast, other_bb)]);

            Ok(phi.as_basic_value())
        }
    }

    // &CodegenContext reference is necessary to prevent double frees
    pub fn start_codegen(&mut self, exprs: Vec<Expr>) -> Result<FunctionValue<'a>> {
        let function_type = self.context.void_type().fn_type(&[], false);
        let main = self.module.add_function("main", function_type, None);

        let bb = self.context.append_basic_block(main, "entry");
        self.builder.position_at_end(bb);

        for expr in exprs {
            self.match_expr(&expr)?;
        }

        self.builder.build_return(None)?;

        Ok(main)
    }
    pub fn match_expr(&mut self, expr: &Expr) -> Result<AnyValue<'a>> {
        match &expr.kind {
            ExprKind::UnOp(kind, rhs) => {
                self.un_op(expr, kind, rhs)
            }
            ExprKind::UnOpLValue(kind, lvalue) => {
                self.un_op_lvalue(kind, lvalue)
            }
            ExprKind::BinOp(kind, lhs, rhs) => {
                self.bin_op(expr, kind, lhs, rhs)
            }
            ExprKind::Literal(lit) => {
                self.literal(expr, lit)
            }

            ExprKind::Subscript(lhs, index) => {
                self.subscript(lhs, index)
            }
            ExprKind::Array(exprs) => {
                self.array(exprs)
            }
            ExprKind::If(cond, then, else_expr) => {
                self.if_stmt(cond, then, else_expr.as_deref())
            }
            ExprKind::While(cond, block) => {
                self.while_stmt(cond, block)
            }
            ExprKind::Return(inner_expr) => {
                self.return_stmt(inner_expr)
            }
            ExprKind::Set(variable, value) => {
                self.set_expr(expr, variable, value)
            }
            ExprKind::Variable(variable) => {
                self.emit_variable(expr, variable)
            }
            ExprKind::Group(inner) => {
                self.match_expr(inner)
            }
            ExprKind::Callable(kind, name, args, block) => {
                self.effect_decl(*kind, name, args, block)
            }
            ExprKind::CallableCall(kind, name, args) => {
                self.callable_call(kind, name, args)
            }
            ExprKind::NativeFunction(name, binding_id, args, is_variadic, return_type) => {
                self.native_function(name, binding_id, args, *is_variadic, *return_type)
            }
            ExprKind::Call(call) => {
                self.emit_call(expr, call)
            }
            ExprKind::TypeOf(lhs, ty) => {
                self.type_of(lhs, ty)
            }
            _ => {
                Err(anyhow::anyhow!("Unimplemented expression"))
            }
        }
    }

    pub fn effect_decl(&mut self, kind: CallableKind, name: &String, args: &Vec<CallableArg>, block: &Block) -> Result<AnyValue<'a>> {
        // For now, just emit the block of the effect
        let orig_bb = self.builder.get_insert_block().unwrap();

        let param_types = args.iter().map(|_| [self.type_id_type.as_basic_type_enum().into(), self.value_type.as_basic_type_enum().into()]).flatten().collect::<Vec<_>>();
        let function_type = if kind == CallableKind::Effect {
            self.context.void_type().fn_type(&param_types, false)
        } else {
            self.any_value_type.fn_type(&param_types, false)
        };
        let function = self.module.add_function(name, function_type, None);
        let bb = self.context.append_basic_block(function, "entry");

        self.builder.position_at_end(bb);
        for (i, arg) in args.iter().enumerate() {
            let type_alloca = self.builder.build_alloca(self.type_id_type, &(arg.name.clone() + ".type"))?;
            self.builder.build_store(type_alloca, function.get_nth_param(i as u32*2).unwrap())?;
            let value_alloca = self.builder.build_alloca(self.value_type, &(arg.name.clone() + ".value"))?;
            self.builder.build_store(value_alloca, function.get_nth_param(i as u32*2 + 1).unwrap())?;
            self.named_values.insert(arg.binding_id.unwrap(), (arg.name.clone(), AnyVariable::new(type_alloca, None, value_alloca)));
        }
        self.emit_block(block)?;
        if kind == CallableKind::Effect {
            self.builder.build_return(None)?;
        }
        self.builder.position_at_end(orig_bb);
        Ok(AnyValue::new_void(self))
    }

    pub fn callable_call(&mut self, kind: &CallableKind, name: &String, args: &Vec<Expr>) -> Result<AnyValue<'a>> {
        let function = self.module.get_function(name).unwrap();

        let mut value_args = Vec::new();
        for arg in args {
            let arg = self.match_expr(arg)?;
            value_args.push(arg.type_id.into());
            value_args.push(arg.value.into());
        }

        match kind {
            CallableKind::Effect => {
                self.builder.build_call(function, value_args.as_slice(), "")?;
                Ok(AnyValue::new_void(self))
            }
            CallableKind::Expression => {
                let result = self.builder.build_call(function, value_args.as_slice(), "")?.as_any_value_enum().into_struct_value();
                let type_id = self.builder.build_extract_value(result, 0, "result_type")?.into_int_value();
                let value = self.builder.build_extract_value(result, 1, "result_value")?.into_int_value();
                Ok(AnyValue { type_id, type_id_ptr: None, value })
            }
        }

    }
    pub fn native_function(&mut self, name: &String, _binding_id: &BindingId, args: &Vec<NativeFunctionArg>, is_variadic: bool, return_type: CType) -> Result<AnyValue<'a>> {
        let mut arg_types = Vec::new();
        for arg in args {
            let ctype = arg.ctype.as_llvm_type(self).unwrap();
            arg_types.push(BasicMetadataTypeEnum::try_from(ctype).unwrap());
        }

        let function_type = if return_type.as_llvm_type(self).is_none() {
            self.context.void_type().fn_type(&arg_types, is_variadic)
        } else {
            return_type.as_llvm_type(self).unwrap().fn_type(&arg_types, is_variadic)
        };
        self.module.add_function(name, function_type, None);

        Ok(AnyValue::new_void(self))
    }

    pub fn if_stmt(&mut self, cond: &Expr, then: &Block, else_expr: Option<&Expr>) -> Result<AnyValue<'a>> {
        let type_id_type = self.type_id_type;

        let cond_val = self.match_expr(cond)?;

        let function = self.builder.get_insert_block().unwrap().get_parent().unwrap();
        let type_error_bb = self.context.append_basic_block(function, "type_error");
        let condition_bb = self.context.append_basic_block(function, "condition");
        let then_bb = self.context.append_basic_block(function, "then");
        let else_bb = self.context.append_basic_block(function, "else");
        let merge_bb = self.context.append_basic_block(function, "ifcont");

        let type_check = self.builder.build_int_compare(IntPredicate::NE, cond_val.type_id, type_id_type.const_int(BOOL_ID, false), "ifcond")?;
        self.builder.build_conditional_branch(type_check, type_error_bb, condition_bb)?;
        self.builder.position_at_end(type_error_bb);
        let type_check_func = self.module.get_function("expected_bool").unwrap();
        self.builder.build_call(type_check_func, &[cond_val.type_id.into()], "")?;
        self.builder.build_unreachable()?;

        self.builder.position_at_end(condition_bb);

        let casted_cond = self.builder.build_int_cast(cond_val.value, self.context.bool_type(), "ifcond")?;
        self.builder.build_conditional_branch(casted_cond, then_bb, else_bb)?;

        self.builder.position_at_end(then_bb);
        self.emit_block(then)?;
        self.builder.build_unconditional_branch(merge_bb)?;

        self.builder.position_at_end(else_bb);
        if let Some(else_expr) = else_expr {
            match &else_expr.kind {
                ExprKind::Block(else_block) => {
                    self.emit_block(else_block)?;
                }
                ExprKind::If(cond, then, else_expr) => {
                    self.if_stmt(&cond, &then, else_expr.as_deref())?;
                }
                _ => {
                    return Err(anyhow!("Found unexpected expression in else branch: {:?}", else_expr.kind));
                }
            }
        }
        self.builder.build_unconditional_branch(merge_bb)?;
        self.builder.get_insert_block().unwrap();

        self.builder.position_at_end(merge_bb);
        Ok(AnyValue::new_void(self))
    }
    pub fn while_stmt(&mut self, cond: &Expr, then: &Block) -> Result<AnyValue<'a>> {
        let function = self.builder.get_insert_block().unwrap().get_parent().unwrap();
        let while_start_bb = self.context.append_basic_block(function, "while_start");

        self.builder.build_unconditional_branch(while_start_bb)?;
        self.builder.position_at_end(while_start_bb);
        let cond_val = self.match_expr(cond)?;

        let type_error_bb = self.context.append_basic_block(function, "type_error");
        let cond_bb = self.context.append_basic_block(function, "while_cond");
        let body_bb = self.context.append_basic_block(function, "while_body");
        let after_bb = self.context.append_basic_block(function, "while_after");

        let type_check = self.builder.build_int_compare(IntPredicate::NE, cond_val.type_id, self.type_id_type.const_int(BOOL_ID, false), "while_cond")?;
        self.builder.build_conditional_branch(type_check, type_error_bb, cond_bb)?;
        self.builder.position_at_end(type_error_bb);
        let type_check_func = self.module.get_function("expected_bool").unwrap();
        self.builder.build_call(type_check_func, &[cond_val.type_id.into()], "")?;
        self.builder.build_unreachable()?;

        self.builder.position_at_end(cond_bb);

        let casted_cond = self.builder.build_int_cast(cond_val.value, self.context.bool_type(), "while_cond")?;
        self.builder.build_conditional_branch(casted_cond, body_bb, after_bb)?;

        self.builder.position_at_end(body_bb);
        self.emit_block(then)?;
        self.builder.build_unconditional_branch(while_start_bb)?;

        self.builder.position_at_end(after_bb);

        Ok(AnyValue::new_void(self))
    }

    pub fn emit_block(&mut self, block: &Block) -> Result<AnyValue<'a>> {
        for expr in &block.exprs {
            self.match_expr(&expr)?;
        }
        Ok(AnyValue::new_void(self))
    }
    pub fn return_stmt(&mut self, inner_expr: &Expr) -> Result<AnyValue<'a>> {
        let expr = self.match_expr(inner_expr)?;

        let any_value = self.builder.build_insert_value(self.any_value_type.get_undef(), expr.type_id, 0, "")?;
        let any_value = self.builder.build_insert_value(any_value, expr.value, 1, "")?;
        self.builder.build_return(Some(&any_value))?;

        Ok(AnyValue::new_void(self))
    }

    pub fn set_expr(&mut self, _expr: &Expr, lvalue: &LValue, value: &Expr) -> Result<AnyValue<'a>> {
        let llvm_value = self.match_expr(value)?;

        let alloca = match lvalue.kind {
            LValueKind::Variable(ref variable) => {
                self.find_top_level_variable(variable, &llvm_value)?
            }
            LValueKind::Deref(ref inner_variable) => {
                self.find_deref(inner_variable)?
            }
        };

        self.builder.build_store(alloca.type_id, llvm_value.type_id)?;
        self.builder.build_store(alloca.value, llvm_value.value)?;
        Ok(llvm_value)
    }
    pub fn find_lvalue(&mut self, lvalue: &LValue) -> Result<AnyVariable<'a>> {
        match &lvalue.kind {
            LValueKind::Variable(variable) => {
                self.find_variable(variable)
            }
            LValueKind::Deref(inner_lvalue) => {
                self.find_deref(inner_lvalue)
            }
        }
    }
    pub fn find_deref(&mut self, inner_lvalue: &LValue) -> Result<AnyVariable<'a>> {
        let inner_alloca = self.find_lvalue(inner_lvalue)?;
        if let Some(type_id_ptr) = inner_alloca.type_id_ptr {
            let type_id = self.builder.build_load(self.type_id_type, type_id_ptr, "deref_type")?.into_int_value();
            let value = self.builder.build_load(self.value_type, inner_alloca.value, "deref_value")?.into_int_value();
            let type_id = self.builder.build_int_to_ptr(type_id, self.context.ptr_type(AddressSpace::default()), "")?;
            let value = self.builder.build_int_to_ptr(value, self.context.ptr_type(AddressSpace::default()), "")?;
            Ok(AnyVariable::new(type_id_ptr, Some(type_id_ptr), value))
        } else {
            Err(anyhow!("Cannot dereference a non-pointer variable"))
        }
    }
    pub fn find_variable(&mut self, variable: &Variable) -> Result<AnyVariable<'a>> {
        let binding_id = variable.binding_id;
        if let Some((_, alloca)) = self.named_values.get(&binding_id) {
            Ok(*alloca)
        } else {
            Err(anyhow::anyhow!("Undefined variable: {}", variable.name))
        }
    }
    pub fn find_top_level_variable(&mut self, variable: &Variable, value: &AnyValue<'a>) -> Result<AnyVariable<'a>> {
        let binding_id = variable.binding_id;
        let alloca = if let Some(alloca) = self.named_values.get(&binding_id).map(|(_, alloca)| alloca) {
            *alloca
        } else {
            AnyVariable::new(
                self.builder.build_alloca(self.type_id_type, &(variable.name.clone() + ".type"))?,
                value.type_id_ptr,
                self.builder.build_alloca(self.value_type, &(variable.name.clone() + ".value"))?,
            )
        };
        // binding_id.unwrap() is safe here because the resolver is guaranteed to have worked
        self.named_values.insert(binding_id, (variable.name.clone(), alloca));
        Ok(alloca)
    }

    pub fn emit_variable(&mut self, _expr: &Expr, variable: &Variable) -> Result<AnyValue<'a>> {
        let binding_id = variable.binding_id;
        if let Some((name, alloca)) = self.named_values.get(&binding_id) {
            let type_id = self.builder.build_load(self.type_id_type, alloca.type_id,
                                                  &(name.clone() + ".type"))?;
            let value = self.builder.build_load(self.value_type, alloca.value,
                                               &(name.clone() + ".value"))?;
            Ok(AnyValue { type_id: type_id.into_int_value(), type_id_ptr: alloca.type_id_ptr, value: value.into_int_value() })
        } else {
            Err(anyhow::anyhow!("Undefined variable: {}", variable.name))
        }
    }

    pub fn emit_call(&mut self, _expr: &Expr, call: &Call) -> Result<AnyValue<'a>> {
        let function = self.module.get_function(&call.name).unwrap();
        let mut value_args = Vec::with_capacity(call.args.len());

        for (arg, ctype) in &call.args {
            let arg_val = self.match_expr(arg)?;
            let param_type = ctype.as_llvm_type(self).expect("Found void type on native call");
            let arg_val = self.cast_value(arg_val, param_type)?;
            value_args.push(arg_val.into());
        }
        let value = self.builder.build_call(function, &value_args, "")?;

        Ok(AnyValue::new_from_value(self, call.return_type, value.as_any_value_enum())?)
    }
    pub fn type_of(&mut self, lhs: &Expr, ty: &ConcreteTy) -> Result<AnyValue<'a>> {
        let lhs_val = self.match_expr(lhs)?;
        let expected_type_id: u64 = ty.clone().into();
        let expected_type_id = self.type_id_type.const_int(expected_type_id, false);
        let is_type = self.builder.build_int_compare(IntPredicate::EQ, lhs_val.type_id, expected_type_id, "")?;
        let is_type = self.builder.build_cast(InstructionOpcode::ZExt, is_type, self.context.i64_type(), "")?.into_int_value();

        Ok(AnyValue::new(self.context.i64_type().const_int(BOOL_ID, false), is_type))
    }
    pub fn un_op(&mut self, _expr: &Expr, kind: &UnOpKind, rhs: &Expr) -> Result<AnyValue<'a>> {
        let rhs_val = self.match_expr(rhs)?;
        if *kind == UnOpKind::Deref {
            let type_id = self.builder.build_int_sub(rhs_val.type_id, self.context.i64_type().const_int(0x0000000100000000, false), "")?;
            let value = self.builder.build_int_to_ptr(rhs_val.value, self.context.ptr_type(AddressSpace::default()), "")?;
            let value = self.builder.build_load(self.value_type, value, "")?.into_int_value();

            return Ok(AnyValue { type_id, type_id_ptr: rhs_val.type_id_ptr, value });
        }
        let runtime_function = match kind {
            UnOpKind::Not => RuntimeFunction::DynamicNot,
            UnOpKind::Neg => RuntimeFunction::DynamicNeg,
            UnOpKind::Deref => unreachable!()
        };
        let dynamic_op = self.get_runtime_function(runtime_function);
        let value = self.builder.build_call(dynamic_op, &[rhs_val.type_id.into(), rhs_val.value.into()], "")?;

        let type_id = self.builder.build_extract_value(value.as_any_value_enum().into_struct_value(), 0, "")?;
        let result = self.builder.build_extract_value(value.as_any_value_enum().into_struct_value(), 1, "")?;
        Ok(AnyValue::new(type_id.into_int_value(), result.into_int_value()))
    }
    pub fn un_op_lvalue(&mut self, kind: &UnOpLValueKind, lvalue: &LValue) -> Result<AnyValue<'a>> {
        match kind {
            UnOpLValueKind::Ref => {
                match lvalue.kind {
                    LValueKind::Variable(ref var) => {
                        let binding_id = var.binding_id;
                        if let Some((_, alloca)) = self.named_values.get(&binding_id) {
                            let type_id = self.builder.build_load(self.type_id_type, alloca.type_id, "")?.into_int_value();
                            let type_id = self.builder.build_int_add(type_id, self.context.i64_type().const_int(0x0000000100000000, false), "")?;
                            let value = self.builder.build_ptr_to_int(alloca.value, self.value_type, "")?;
                            Ok(AnyValue { type_id, type_id_ptr: Some(alloca.type_id), value })
                        } else {
                            Err(anyhow::anyhow!("Undefined variable: {}", var.name))
                        }
                    }
                    LValueKind::Deref(ref inner_lvalue) => {
                        unimplemented!()
                    }
                }
            }
        }
    }
    pub fn bin_op(&mut self, _expr: &Expr, kind: &BinOpKind, lhs: &Expr, rhs: &Expr) -> Result<AnyValue<'a>> {
        let lhs_val = self.match_expr(lhs)?;
        let rhs_val = self.match_expr(rhs)?;
        let runtime_function = match kind {
            BinOpKind::Add => RuntimeFunction::DynamicAdd,
            BinOpKind::Sub => RuntimeFunction::DynamicSub,
            BinOpKind::Mul => RuntimeFunction::DynamicMul,
            BinOpKind::Div => RuntimeFunction::DynamicDiv,
            BinOpKind::Mod => RuntimeFunction::DynamicMod,
            BinOpKind::Gt => RuntimeFunction::DynamicGt,
            BinOpKind::Lt => RuntimeFunction::DynamicLt,
            BinOpKind::GtEq => RuntimeFunction::DynamicGtEq,
            BinOpKind::LtEq => RuntimeFunction::DynamicLtEq,
            BinOpKind::Eq => RuntimeFunction::DynamicEq,
            BinOpKind::Ne => RuntimeFunction::DynamicNe,
        };
        let dynamic_op = self.get_runtime_function(runtime_function);
        let value = self.builder.build_call(dynamic_op, &[lhs_val.type_id.into(), lhs_val.value.into(), rhs_val.type_id.into(), rhs_val.value.into()], "")?;

        let type_id = self.builder.build_extract_value(value.as_any_value_enum().into_struct_value(), 0, "")?;
        let result = self.builder.build_extract_value(value.as_any_value_enum().into_struct_value(), 1, "")?;
        Ok(AnyValue::new(type_id.into_int_value(), result.into_int_value()))
    }
    pub fn literal(&mut self, _expr: &Expr, lit_kind: &LitKind) -> Result<AnyValue<'a>> {
        match lit_kind {
            LitKind::Int(n) => {
                Ok(AnyValue::new_int(self, *n))
            }
            LitKind::Double(n) => {
                Ok(AnyValue::new_double(self, *n))
            }
            LitKind::Bool(value) => {
                Ok(AnyValue::new_bool(self, *value))
            }
            LitKind::Text(text) => {
                Ok(AnyValue::new_text(self, text))
            }
        }
    }

    pub fn subscript(&mut self, lhs: &Expr, index: &Expr) -> Result<AnyValue<'a>> {
        unsafe {
            let array = self.match_expr(lhs)?;
            let ptr_type = self.context.ptr_type(AddressSpace::default());
            let array_ptr = self.builder.build_int_to_ptr(array.value, ptr_type, "array_ptr")?;

            let index_type = self.context.i64_type();
            let index = self.match_expr(index)?;
            let index_value = self.builder.build_bit_cast(
                index.value,
                self.context.f64_type(),
                ""
            )?;
            let index_value = self.builder.build_cast(
                InstructionOpcode::FPToUI,
                index_value,
                index_type,
                "casted_index",
            )?.into_int_value();
            let list = self.builder.build_in_bounds_gep(
                self.get_list_ty(),
                array_ptr,
                &[self.context.i64_type().const_int(0, false), self.context.i32_type().const_int(1, false)],
                "list_ptr"
            )?;
            let list = self.builder.build_load(ptr_type, list, "list")?.into_pointer_value();

            let size = self.builder.build_in_bounds_gep(
                self.get_list_ty(),
                array_ptr,
                &[self.context.i64_type().const_int(0, false), self.context.i32_type().const_int(0, false)],
                "size_ptr"
            )?;
            let size = self.builder.build_load(self.context.i64_type(), size, "size")?.into_int_value();
            let is_out_of_bounds = self.builder.build_int_compare(IntPredicate::UGE, index_value, size, "is_out_of_bounds")?;
            let function = self.builder.get_insert_block().unwrap().get_parent().unwrap();

            let out_of_bounds_bb = self.context.append_basic_block(function, "out_of_bounds");
            let in_bounds_bb = self.context.append_basic_block(function, "in_bounds");
            self.builder.build_conditional_branch(is_out_of_bounds, out_of_bounds_bb, in_bounds_bb)?;
            self.builder.position_at_end(out_of_bounds_bb);
            let out_of_bounds_func = self.module.get_function("array_out_of_bounds").unwrap();
            self.builder.build_call(out_of_bounds_func, &[index_value.into(), size.into()], "")?;
            self.builder.build_unreachable()?;

            self.builder.position_at_end(in_bounds_bb);
            let index_type_id = self.builder.build_int_mul(index_value, index_type.const_int(2, false), "")?;
            let index_value = self.builder.build_int_add(index_type_id, index_type.const_int(1, false), "")?;
            let type_id = self.builder.build_in_bounds_gep(
                self.context.i64_type(),
                list,
                &[index_type_id],
                ""
            )?;
            let value = self.builder.build_in_bounds_gep(
                self.context.i64_type(),
                list,
                &[index_value],
                ""
            )?;
            let type_id = self.builder.build_load(self.value_type, type_id, "")?.into_int_value();
            let value = self.builder.build_load(self.value_type, value, "")?.into_int_value();

            Ok(AnyValue {
                type_id,
                type_id_ptr: None,
                value,
            })
        }
    }
    pub fn array(&mut self, exprs: &Vec<Expr>) -> Result<AnyValue<'a>> {
        unsafe {
            let values = exprs.iter().map(|e| self.match_expr(e)).collect::<Result<Vec<AnyValue>>>()?;
            let array = AnyValue::new_array(self, values.len());
            let array_ptr = self.builder.build_int_to_ptr(array.value, self.context.ptr_type(AddressSpace::default()), "")?;
            for (i, value) in values.iter().enumerate() {
                let list_ptr = self.builder.build_gep(
                    self.get_list_ty(),
                    array_ptr,
                    &[self.context.i64_type().const_int(0, false), self.context.i32_type().const_int(1, false)],
                    "list_ptr"
                )?;
                let list = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), list_ptr, "")?.into_pointer_value();
                let element_type = self.builder.build_gep(
                    self.context.i64_type(),
                    list,
                    &[self.context.i64_type().const_int((i * 2) as u64, false)],
                    "element.type"
                )?;
                let element_value = self.builder.build_gep(
                    self.context.i64_type(),
                    list,
                    &[self.context.i64_type().const_int((i * 2 + 1) as u64, false)],
                    "element.value"
                )?;
                self.builder.build_store(element_type, value.type_id)?;
                self.builder.build_store(element_value, value.value)?;
            }
            Ok(array)
        }
    }
}

