use std::collections::HashMap;
use std::ffi::c_char;
use std::mem::forget;
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use crate::span::SourceFile;
use anyhow::{anyhow, Result};
use llvm_sys::bit_reader::LLVMParseBitcodeInContext2;
use llvm_sys::{LLVMIntPredicate, LLVMMemoryBuffer, LLVMRealPredicate, LLVMTypeKind};
use llvm_sys::linker::LLVMLinkModules2;
use llvm_sys::target::{LLVMCopyStringRepOfTargetData, LLVM_InitializeAllAsmParsers, LLVM_InitializeAllAsmPrinters, LLVM_InitializeAllTargetInfos, LLVM_InitializeAllTargetMCs, LLVM_InitializeAllTargets};
use llvm_sys::target_machine::{LLVMCodeGenOptLevel, LLVMCodeModel, LLVMCreateTargetDataLayout, LLVMCreateTargetMachine, LLVMDisposeTargetMachine, LLVMGetDefaultTargetTriple, LLVMGetTargetFromTriple, LLVMRelocMode, LLVMTargetMachineRef};
use crate::analysis::BindingId;
use crate::analysis::ty::Ty;
use crate::analysis::typed_ast::{BinOpKind, Block, CType, Call, Expr, ExprKind, LitKind, NativeFunctionArg, Variable};
use crate::parser::ast::EffectArg;

const VOID_ID: u64 = 0;
const NUMBER_ID: u64 = 1;
const TEXT_ID: u64 = 2;
const BOOL_ID: u64 = 3;
const ARRAY_ID: u64 = 4;

/// AnyValue is essentially a tagged union.
/// Type ids: 0: Void, 1: Number, 2: Text, 3: Bool
#[derive(Debug, Clone, Copy)]
pub struct AnyValue {
    pub type_id: LLVMValueRef,
    pub value: LLVMValueRef,
}
impl AnyValue {
    pub fn new(type_id: LLVMValueRef, value: LLVMValueRef) -> Self {
        Self { type_id, value }
    }
    pub fn new_void(context: &mut CodegenContext) -> Self {
        let void_id = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), 0, LLVMBool::from(false))
        };
        let value = unsafe {
            LLVMConstNull(context.get_type(Ty::Void))
        };
        Self { type_id: void_id, value }
    }
    pub fn new_number(context: &mut CodegenContext, value: f64) -> Self {
        let number_id = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), 1, LLVMBool::from(false))
        };
        let value = unsafe {
            LLVMConstBitCast(LLVMConstReal(context.get_type(Ty::Number), value), context.value_type)
        };
        Self { type_id: number_id, value }
    }
    pub fn new_text(context: &mut CodegenContext, value: &String) -> Self {
        let text_id = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), 2, LLVMBool::from(true))
        };
        let value = unsafe {
            let c_string = value.as_bytes();
            let global_var = LLVMAddGlobal(context.module, LLVMArrayType2(LLVMInt8TypeInContext(context.context), c_string.len() as u64), c".str".as_ptr());
            LLVMSetInitializer(global_var, LLVMConstArray2(LLVMInt8TypeInContext(context.context),
                                                           c_string.iter().map(|c| LLVMConstInt(LLVMInt8TypeInContext(context.context), *c as u64, 0)).collect::<Vec<_>>().as_mut_ptr(),
                                                           value.len() as u64));
            LLVMSetGlobalConstant(global_var, LLVMBool::from(true));
            LLVMConstPointerCast(global_var, context.value_type)
        };
        Self { type_id: text_id, value }
    }
    pub fn new_bool(context: &mut CodegenContext, value: bool) -> Self {
        let bool_id = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), 3, LLVMBool::from(false))
        };
        let value = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), if value { 1 } else { 0 }, LLVMBool::from(false))
        };
        Self { type_id: bool_id, value }
    }
    pub fn new_array(context: &mut CodegenContext, size: usize) -> Self {
        let type_id = unsafe {
            LLVMConstInt(LLVMInt64TypeInContext(context.context), ARRAY_ID, LLVMBool::from(false))
        };
        let value = unsafe {
            let (malloc_ty, malloc) = get_malloc(context);
            LLVMBuildCall2(context.builder, malloc_ty, malloc,
                           [LLVMConstInt(LLVMInt64TypeInContext(context.context), (size * size_of::<usize>()) as u64, 0)].as_mut_ptr(),
                           1, c"".as_ptr())
        };
        Self {
            type_id,
            value,
        }
    }
    pub fn new_from_value(context: &mut CodegenContext, ctype: CType, value: LLVMValueRef) -> Self { unsafe {
        match ctype {
            CType::Void => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 0, LLVMBool::from(false)),
                    LLVMConstNull(context.get_type(Ty::Void)))
            }
            CType::Int => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 1, LLVMBool::from(false)),
                    LLVMBuildBitCast(context.builder, value, context.value_type, c"cast_int".as_ptr()))
            }
            CType::Float => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 1, LLVMBool::from(false)),
                    LLVMBuildBitCast(context.builder, value, context.value_type, c"cast_float".as_ptr()))
            }
            CType::Double => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 1, LLVMBool::from(false)),
                    LLVMBuildBitCast(context.builder, value, context.value_type, c"cast_double".as_ptr()))
            }
            CType::CString => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 2, LLVMBool::from(false)),
                    LLVMBuildPtrToInt(context.builder, value, context.value_type, c"cast_cstring".as_ptr()))
            }
            CType::Bool => {
                Self::new(LLVMConstInt(LLVMInt64TypeInContext(context.context), 3, LLVMBool::from(false)),
                    LLVMBuildCast(context.builder, LLVMGetCastOpcode(value, 0, context.value_type, 0),
                                  value, context.value_type, c"cast_bool".as_ptr()))
            }
        }
    } }
    pub fn as_llvm(&self, context: &CodegenContext) -> LLVMValueRef {
        unsafe {
            let any_struct = LLVMConstStructInContext(context.context, [self.type_id, self.value].as_mut_ptr(), 2, LLVMBool::from(false));
            any_struct
        }
    }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum RuntimeFunction {
    DynamicAdd,
    DynamicSub,
    DynamicMul,
    DynamicDiv,
    DynamicMod,
    DynamicGt,
    DynamicLt,
    DynamicGtEq,
    DynamicLtEq,
    DynamicEq,
    DynamicNe,
}

#[derive(Debug, Clone)]
pub struct CodegenContext {
    pub source_file: SourceFile,
    pub context: LLVMContextRef,
    pub builder: LLVMBuilderRef,
    pub module: LLVMModuleRef,
    pub runtime_module: LLVMModuleRef,
    pub target_machine: LLVMTargetMachineRef,

    pub type_id_type: LLVMTypeRef,
    pub value_type: LLVMTypeRef,
    pub named_values: HashMap<BindingId, (String, AnyValue)>,
    pub types: HashMap<Ty, LLVMTypeRef>,
    pub runtime_functions: HashMap<RuntimeFunction, LLVMValueRef>,
}
impl CodegenContext {
    pub fn new(source_file: SourceFile) -> Self {
        let context = unsafe { LLVMContextCreate() };
        let builder = unsafe { LLVMCreateBuilderInContext(context) };
        let module = unsafe { LLVMModuleCreateWithNameInContext(c"skarn".as_ptr(), context) };
        let type_id_type = unsafe { LLVMInt64TypeInContext(context) };
        let value_type = unsafe { LLVMInt64TypeInContext(context) };

        let target_triple = unsafe { LLVMGetDefaultTargetTriple() };
        unsafe {
            LLVM_InitializeAllTargetInfos();
            LLVM_InitializeAllTargets();
            LLVM_InitializeAllTargetMCs();
            LLVM_InitializeAllAsmParsers();
            LLVM_InitializeAllAsmPrinters();
        }
        let mut target = std::ptr::null_mut();
        let target_machine = unsafe {
            let mut error = std::ptr::null_mut();
            if LLVMGetTargetFromTriple(target_triple, &mut target, &mut error) == 1 {
                eprintln!("Couldn't get target from triple: {:?}", error);
                std::process::exit(1);
            }
            let target_machine = LLVMCreateTargetMachine(target, target_triple, c"generic".as_ptr(), c"".as_ptr(),
                LLVMCodeGenOptLevel::LLVMCodeGenLevelNone, LLVMRelocMode::LLVMRelocPIC, LLVMCodeModel::LLVMCodeModelDefault);
            LLVMDisposeMessage(error);
            target_machine
        };
        unsafe {
            LLVMSetTarget(module, target_triple);
            LLVMSetDataLayout(module, LLVMCopyStringRepOfTargetData(LLVMCreateTargetDataLayout(target_machine)));
        }

        let (bitcode_buffer, message) = unsafe {
            let mut buffer = LLVMMemoryBufferRef::default();
            let mut message = std::ptr::null_mut();
            let result = LLVMCreateMemoryBufferWithContentsOfFile((env!("OUT_DIR").to_string() + "/runtime.bc\0").as_ptr() as *const i8, &mut buffer, &mut message);
            if result != 0 {
                panic!("Failed to load runtime bitcode: {:?}", std::ffi::CStr::from_ptr(message));
            }
            LLVMDisposeMessage(message);
            (buffer, message)
        };
        let runtime_module = unsafe {
            let mut module = std::ptr::null_mut();
            LLVMParseBitcodeInContext2(context, bitcode_buffer, &mut module);
            module
        };
        unsafe {
            LLVMLinkModules2(module, runtime_module);
        }
        Self {
            source_file,
            context,
            builder,
            module,
            runtime_module,
            target_machine,
            type_id_type,
            value_type,
            named_values: HashMap::new(),
            types: HashMap::new(),
            runtime_functions: HashMap::new(),
        }
    }
    pub fn get_type(&mut self, ty: Ty) -> LLVMTypeRef {
        if let Some(llvm_ty) = self.types.get(&ty) {
            *llvm_ty
        } else {
            let llvm_ty = match ty {
                Ty::Void => unsafe { LLVMVoidTypeInContext(self.context) },
                Ty::Number => unsafe { LLVMDoubleTypeInContext(self.context) },
                Ty::Text => unsafe { LLVMPointerTypeInContext(self.context, 0) },
                Ty::Bool => unsafe { LLVMInt8TypeInContext(self.context) },
                Ty::Any => unsafe {
                    LLVMStructTypeInContext(self.context, [self.type_id_type, self.value_type].as_mut_ptr(), 2, LLVMBool::from(false))
                },
            };
            self.types.insert(ty, llvm_ty);
            llvm_ty
        }
    }
    pub fn get_runtime_function(&mut self, func: RuntimeFunction) -> LLVMValueRef {
        if let Some(llvm_func) = self.runtime_functions.get(&func) {
            *llvm_func
        } else {
            let llvm_func = unsafe {
                let func_name = match func {
                    RuntimeFunction::DynamicAdd => c"dynamic_add",
                    RuntimeFunction::DynamicSub => c"dynamic_sub",
                    RuntimeFunction::DynamicMul => c"dynamic_mul",
                    RuntimeFunction::DynamicDiv => c"dynamic_div",
                    RuntimeFunction::DynamicMod => c"dynamic_mod",
                    RuntimeFunction::DynamicGt => c"dynamic_gt",
                    RuntimeFunction::DynamicLt => c"dynamic_lt",
                    RuntimeFunction::DynamicGtEq => c"dynamic_gteq",
                    RuntimeFunction::DynamicLtEq => c"dynamic_lteq",
                    RuntimeFunction::DynamicEq => c"dynamic_eq",
                    RuntimeFunction::DynamicNe => c"dynamic_ne",
                };
                LLVMGetNamedFunction(self.module, func_name.as_ptr())
            };
            self.runtime_functions.insert(func, llvm_func);
            llvm_func
        }
    }
}
impl Drop for CodegenContext {
    fn drop(&mut self) {
        unsafe {
            LLVMDisposeBuilder(self.builder);
            LLVMDisposeModule(self.module);
            LLVMContextDispose(self.context);
            LLVMDisposeTargetMachine(self.target_machine);
        }
    }
}

pub fn get_malloc(context: &mut CodegenContext) -> (LLVMTypeRef, LLVMValueRef) { unsafe {
    let mut function = LLVMGetNamedFunction(context.module, c"malloc".as_ptr());
    if function.is_null() {
        let function_ty = LLVMFunctionType(LLVMPointerTypeInContext(context.context, 0),
                                           vec![LLVMInt64TypeInContext(context.context)].as_mut_ptr(), 1, 0);
        function = LLVMAddFunction(context.module, c"malloc".as_ptr(), function_ty);
    }
    (LLVMGlobalGetValueType(function), function)
} }

pub fn emit_runtime_call(context: &mut CodegenContext, func: RuntimeFunction, args: &[AnyValue]) -> Result<AnyValue> { unsafe {
    let llvm_func = context.get_runtime_function(func);
    let llvm_func_type = LLVMGlobalGetValueType(llvm_func);
    LLVMBuildCall2(context.builder, llvm_func_type, llvm_func, args.as_ptr() as *mut LLVMValueRef, args.len() as u32, c"".as_ptr());
    let type_id = LLVMBuildExtractValue(context.builder, llvm_func, 0, c"".as_ptr());
    let result = LLVMBuildExtractValue(context.builder, llvm_func, 1, c"".as_ptr());
    Ok(AnyValue { type_id, value: result })
} }
pub fn cast_value(context: &mut CodegenContext, value: AnyValue, target_llvm_type: LLVMTypeRef) -> Result<AnyValue> { unsafe {
    if target_llvm_type == LLVMPointerTypeInContext(context.context, 0) {
        let value_value = LLVMBuildIntToPtr(context.builder, value.value, target_llvm_type, c"cast_to_ptr".as_ptr());
        return Ok(AnyValue { type_id: value.type_id, value: value_value, });
    }

    let function = LLVMGetBasicBlockParent(LLVMGetInsertBlock(context.builder));
    let str_bb = LLVMAppendBasicBlockInContext(context.context, function, c"cast_str".as_ptr());
    let other_bb = LLVMCreateBasicBlockInContext(context.context, c"cast_other".as_ptr());
    let after_bb = LLVMCreateBasicBlockInContext(context.context, c"after".as_ptr());

    let is_str = LLVMBuildICmp(context.builder, LLVMIntPredicate::LLVMIntEQ, value.type_id, LLVMConstInt(context.type_id_type, 2, 0), c"is_str".as_ptr());
    LLVMBuildCondBr(context.builder, is_str, str_bb, other_bb);

    LLVMPositionBuilderAtEnd(context.builder, str_bb);
    let str_cast = LLVMBuildCast(context.builder, LLVMGetCastOpcode(value.value, 0, target_llvm_type, 0),
                                 value.value, target_llvm_type, c"cast_str".as_ptr());
    LLVMBuildBr(context.builder, after_bb);
    let str_bb = LLVMGetInsertBlock(context.builder);

    LLVMAppendExistingBasicBlock(function, other_bb);
    LLVMPositionBuilderAtEnd(context.builder, other_bb);
    let other_cast = LLVMBuildBitCast(context.builder, value.value, target_llvm_type, c"cast_other".as_ptr());
    LLVMBuildBr(context.builder, after_bb);
    let other_bb = LLVMGetInsertBlock(context.builder);

    LLVMAppendExistingBasicBlock(function, after_bb);
    LLVMPositionBuilderAtEnd(context.builder, after_bb);
    let phi = LLVMBuildPhi(context.builder, target_llvm_type, c"cast_phi".as_ptr());
    LLVMAddIncoming(phi, [str_cast, other_cast].as_mut_ptr(), [str_bb, other_bb].as_mut_ptr(), 2);

    Ok(AnyValue { type_id: value.type_id, value: phi })
} }

// &CodegenContext reference is necessary to prevent double frees
pub fn start_codegen(context: &mut CodegenContext, exprs: Vec<Expr>) -> Result<LLVMValueRef> { unsafe {
    let void = LLVMVoidTypeInContext(context.context);
    let function_type = LLVMFunctionType(void, std::ptr::null_mut(), 0, LLVMBool::from(false));
    let main = LLVMAddFunction(context.module, c"main".as_ptr(), function_type);

    let bb = LLVMAppendBasicBlockInContext(context.context, main, c"entry".as_ptr());
    LLVMPositionBuilderAtEnd(context.builder, bb);

    for expr in exprs {
        match_expr(context, &expr)?;
    }

    LLVMBuildRetVoid(context.builder);

    Ok(main)
} }
pub fn match_expr(context: &mut CodegenContext, expr: &Expr) -> Result<AnyValue> {
    match &expr.kind {
        ExprKind::BinOp(kind, lhs, rhs) => {
            bin_op(context, expr, kind, lhs, rhs)
        }
        ExprKind::Literal(lit) => {
            literal(context, expr, lit)
        }
        ExprKind::Subscript(lhs, index) => {
            subscript(context, lhs, index)
        }
        ExprKind::Array(exprs) => {
            array(context, exprs)
        }
        ExprKind::If(cond, then, else_expr) => {
            if_stmt(context, cond, then, else_expr.as_deref())
        }
        ExprKind::While(cond, block) => {
            while_stmt(context, cond, block)
        }
        ExprKind::Set(variable, value) => {
            set_expr(context, expr, variable, value)
        }
        ExprKind::Variable(variable) => {
            emit_variable(context, expr, variable)
        }
        ExprKind::Group(inner) => {
            match_expr(context, inner)
        }
        ExprKind::Effect(name, args, block) => {
            effect_decl(context, name, args, block)
        }
        ExprKind::EffectCall(name, args) => {
            effect_call(context, name, args)
        }
        ExprKind::NativeFunction(name, binding_id, args, is_variadic, return_type) => {
            native_function(context, name, binding_id, args, *is_variadic, *return_type)
        }
        ExprKind::Call(call) => {
            emit_call(context, expr, call)
        }
        _ => {
            Err(anyhow::anyhow!("Unimplemented expression"))
        }
    }
}

pub fn effect_decl(context: &mut CodegenContext, name: &String, args: &Vec<EffectArg>, block: &Block) -> Result<AnyValue> { unsafe {
    // For now, just emit the block of the effect
    let orig_bb = LLVMGetInsertBlock(context.builder);

    let mut param_types = args.iter().map(|_| [context.type_id_type, context.value_type]).flatten().collect::<Vec<_>>();
    let function_type = LLVMFunctionType(LLVMVoidTypeInContext(context.context),
                                         param_types.as_mut_ptr(), param_types.len() as u32, LLVMBool::from(false));
    let function = LLVMAddFunction(context.module, (name.clone() + "\0").as_ptr() as *const i8,
        function_type);
    let bb = LLVMAppendBasicBlockInContext(context.context, function, c"entry".as_ptr());

    LLVMPositionBuilderAtEnd(context.builder, bb);
    for arg in args {
        let type_alloca = LLVMBuildAlloca(context.builder, context.type_id_type, (arg.name.clone() + ".type\0").as_ptr() as *const i8);
        LLVMBuildStore(context.builder, LLVMGetParam(function, 0), type_alloca);
        let value_alloca = LLVMBuildAlloca(context.builder, context.value_type, (arg.name.clone() + ".value\0").as_ptr() as *const i8);
        LLVMBuildStore(context.builder, LLVMGetParam(function, 1), value_alloca);
        context.named_values.insert(arg.binding_id.unwrap(), (arg.name.clone(), AnyValue::new(type_alloca, value_alloca)));
    }
    emit_block(context, block)?;
    LLVMBuildRetVoid(context.builder);
    LLVMPositionBuilderAtEnd(context.builder, orig_bb);
    Ok(AnyValue::new_void(context))
} }

pub fn effect_call(context: &mut CodegenContext, name: &String, args: &Vec<Expr>) -> Result<AnyValue> { unsafe {
    let function = LLVMGetNamedFunction(context.module, (name.clone() + "\0").as_ptr() as *const i8);

    let mut value_args = Vec::with_capacity(args.len() * 2);
    for arg in args {
        let value = match_expr(context, arg)?;
        value_args.push(value.type_id);
        value_args.push(value.value);
    }
    LLVMBuildCall2(context.builder, LLVMGlobalGetValueType(function), function,
        value_args.as_mut_ptr(), value_args.len() as u32, c"".as_ptr());

    Ok(AnyValue::new_void(context))
} }
pub fn native_function(context: &mut CodegenContext, name: &String, _binding_id: &BindingId, args: &Vec<NativeFunctionArg>, is_variadic: bool, return_type: CType) -> Result<AnyValue> { unsafe {
    let args = args.iter().map(|arg|
        (arg.name.clone(), arg.ctype.as_llvm_type(context))).collect::<Vec<_>>();
    let (_, arg_types): (Vec<_>, Vec<_>) = args.into_iter().unzip();
    let function_type = LLVMFunctionType(return_type.as_llvm_type(context),
                                         arg_types.as_ptr() as *mut LLVMTypeRef, arg_types.len() as u32,
                                         LLVMBool::from(is_variadic));
    let function = LLVMAddFunction(context.module, (name.clone() + "\0").as_ptr() as *const i8,
        function_type);

    Ok(AnyValue::new_void(context))
} }

pub fn if_stmt(context: &mut CodegenContext, cond: &Expr, then: &Block, else_expr: Option<&Expr>) -> Result<AnyValue> { unsafe {
    let cond_val = match_expr(context, cond)?;

    let function = LLVMGetBasicBlockParent(LLVMGetInsertBlock(context.builder));
    let type_error_bb = LLVMAppendBasicBlockInContext(context.context, function, c"type_error".as_ptr());
    let condition_bb = LLVMCreateBasicBlockInContext(context.context, c"condition".as_ptr());
    let then_bb = LLVMCreateBasicBlockInContext(context.context, c"then".as_ptr());
    let else_bb = LLVMCreateBasicBlockInContext(context.context, c"else".as_ptr());
    let merge_bb = LLVMCreateBasicBlockInContext(context.context, c"ifcont".as_ptr());

    let type_check = LLVMBuildICmp(context.builder, LLVMIntPredicate::LLVMIntNE, cond_val.type_id, LLVMConstInt(context.type_id_type, 3, 0), c"ifcond".as_ptr());
    LLVMBuildCondBr(context.builder, type_check, type_error_bb, condition_bb);
    LLVMPositionBuilderAtEnd(context.builder, type_error_bb);
    let type_check_func = LLVMGetNamedFunction(context.module, c"expected_bool".as_ptr());
    let type_check_func_type = LLVMGlobalGetValueType(type_check_func);
    LLVMBuildCall2(context.builder, type_check_func_type, type_check_func, [cond_val.type_id].as_mut_ptr(), 1, c"".as_ptr());
    LLVMBuildUnreachable(context.builder);

    LLVMAppendExistingBasicBlock(function, condition_bb);
    LLVMPositionBuilderAtEnd(context.builder, condition_bb);

    let casted_cond = LLVMBuildCast(context.builder, LLVMGetCastOpcode(cond_val.value, 0, LLVMInt1TypeInContext(context.context), 0),
                  cond_val.value, LLVMInt1TypeInContext(context.context), c"ifcond".as_ptr());
    LLVMBuildCondBr(context.builder, casted_cond, then_bb, else_bb);

    LLVMAppendExistingBasicBlock(function, then_bb);
    LLVMPositionBuilderAtEnd(context.builder, then_bb);
    let then_val = emit_block(context, then)?;
    LLVMBuildBr(context.builder, merge_bb);
    let then_bb = LLVMGetInsertBlock(context.builder);

    LLVMAppendExistingBasicBlock(function, else_bb);
    LLVMPositionBuilderAtEnd(context.builder, else_bb);
    let else_val = if let Some(else_expr) = else_expr {
        match &else_expr.kind {
            ExprKind::Block(else_block) => {
                emit_block(context, else_block)?
            }
            ExprKind::If(cond, then, else_expr) => {
                if_stmt(context, &cond, &then, else_expr.as_deref())?
            }
            _ => {
                return Err(anyhow!("Found unexpected expression in else branch: {:?}", else_expr.kind));
            }
        }
    } else {
        AnyValue::new_void(context)
    };
    LLVMBuildBr(context.builder, merge_bb);
    let else_bb = LLVMGetInsertBlock(context.builder);

    LLVMAppendExistingBasicBlock(function, merge_bb);
    LLVMPositionBuilderAtEnd(context.builder, merge_bb);
    let type_phi_node = LLVMBuildPhi(context.builder, context.type_id_type, c"iftmp.type".as_ptr());
    //let value_phi_node = LLVMBuildPhi(context.builder, context.get_type(Ty::Void), c"".as_ptr());
    LLVMAddIncoming(type_phi_node, [then_val.type_id, else_val.type_id].as_mut_ptr(), [then_bb, else_bb].as_mut_ptr(), 2);
    //LLVMAddIncoming(value_phi_node, [then_val.value, else_val.value].as_mut_ptr(), [then_bb, else_bb].as_mut_ptr(), 2);
    Ok(AnyValue { type_id: type_phi_node, value: LLVMConstNull(context.get_type(Ty::Void)) })
} }
pub fn while_stmt(context: &mut CodegenContext, cond: &Expr, then: &Block) -> Result<AnyValue> { unsafe {
    let function = LLVMGetBasicBlockParent(LLVMGetInsertBlock(context.builder));
    let while_start_bb = LLVMAppendBasicBlockInContext(context.context, function, c"whilestart".as_ptr());
    
    LLVMBuildBr(context.builder, while_start_bb);
    LLVMPositionBuilderAtEnd(context.builder, while_start_bb);
    let cond_val = match_expr(context, cond)?;

    let type_error_bb = LLVMCreateBasicBlockInContext(context.context, c"typeerror".as_ptr());
    let cond_bb = LLVMCreateBasicBlockInContext(context.context, c"whilecond".as_ptr());
    let body_bb = LLVMCreateBasicBlockInContext(context.context, c"whilebody".as_ptr());
    let after_bb = LLVMCreateBasicBlockInContext(context.context, c"whilecont".as_ptr());

    let type_check = LLVMBuildICmp(context.builder, LLVMIntPredicate::LLVMIntNE, cond_val.type_id, LLVMConstInt(context.type_id_type, BOOL_ID, 0), c"whilecond".as_ptr());
    LLVMBuildCondBr(context.builder, type_check, type_error_bb, cond_bb);
    LLVMAppendExistingBasicBlock(function, type_error_bb);
    LLVMPositionBuilderAtEnd(context.builder, type_error_bb);
    let type_check_func = LLVMGetNamedFunction(context.module, c"expected_bool".as_ptr());
    let type_check_func_type = LLVMGlobalGetValueType(type_check_func);
    LLVMBuildCall2(context.builder, type_check_func_type, type_check_func, [cond_val.type_id].as_mut_ptr(), 1, c"".as_ptr());
    LLVMBuildUnreachable(context.builder);

    LLVMAppendExistingBasicBlock(function, cond_bb);
    LLVMPositionBuilderAtEnd(context.builder, cond_bb);

    let casted_cond = LLVMBuildCast(context.builder, LLVMGetCastOpcode(cond_val.value, 0, LLVMInt1TypeInContext(context.context), 0),
        cond_val.value, LLVMInt1TypeInContext(context.context), c"whilecond".as_ptr());
    LLVMBuildCondBr(context.builder, casted_cond, body_bb, after_bb);

    LLVMAppendExistingBasicBlock(function, body_bb);
    LLVMPositionBuilderAtEnd(context.builder, body_bb);
    emit_block(context, then)?;
    LLVMBuildBr(context.builder, while_start_bb);

    LLVMAppendExistingBasicBlock(function, after_bb);
    LLVMPositionBuilderAtEnd(context.builder, after_bb);

    Ok(AnyValue::new_void(context))
} }

pub fn emit_block(context: &mut CodegenContext, block: &Block) -> Result<AnyValue> {
    for expr in &block.exprs {
        match_expr(context, &expr)?;
    }
    Ok(AnyValue::new_void(context))
}

pub fn set_expr(context: &mut CodegenContext, _expr: &Expr, variable: &Variable, value: &Expr) -> Result<AnyValue> { unsafe {
    let binding_id = variable.binding_id;
    let alloca = if let Some(alloca) = context.named_values.get(&binding_id).map(|(_, alloca)| alloca) {
        *alloca
    } else {
        AnyValue::new(
            LLVMBuildAlloca(context.builder, context.type_id_type, (variable.name.clone() + ".type\0").as_ptr() as *const i8),
            LLVMBuildAlloca(context.builder, context.value_type, (variable.name.clone() + ".value\0").as_ptr() as *const i8)
        )
    };
    let llvm_value = match_expr(context, value)?;
    LLVMBuildStore(context.builder, llvm_value.type_id, alloca.type_id);
    LLVMBuildStore(context.builder, llvm_value.value, alloca.value);
    // binding_id.unwrap() is safe here because the resolver is guaranteed to have worked
    context.named_values.insert(binding_id, (variable.name.clone(), alloca));
    Ok(llvm_value)
} }

pub fn emit_variable(context: &mut CodegenContext, _expr: &Expr, variable: &Variable) -> Result<AnyValue> { unsafe {
    let binding_id = variable.binding_id;
    if let Some((name, alloca)) = context.named_values.get(&binding_id) {
        let type_id = LLVMBuildLoad2(context.builder, context.type_id_type, alloca.type_id, (name.clone() + ".type\0").as_ptr() as *const i8);
        let value = LLVMBuildLoad2(context.builder, context.value_type, alloca.value, (name.clone() + ".value\0").as_ptr() as *const i8);
        Ok(AnyValue { type_id, value })
    } else {
        Err(anyhow::anyhow!("Undefined variable: {}", variable.name))
    }
} }

pub fn emit_call(context: &mut CodegenContext, _expr: &Expr, call: &Call) -> Result<AnyValue> { unsafe {
    let function = LLVMGetNamedFunction(context.module, (call.name.clone() + "\0").as_ptr() as *const i8);
    let function_type = LLVMGlobalGetValueType(function);
    let mut value_args = Vec::with_capacity(call.args.len());

    let param_count = LLVMCountParamTypes(function_type);
    let mut param_types = Vec::with_capacity(param_count as usize);
    let ptr = param_types.as_mut_ptr();
    forget(param_types);
    LLVMGetParamTypes(function_type, ptr);

    for (arg, ctype) in &call.args {
        let arg_val = match_expr(context, arg)?;
        let param_type = ctype.as_llvm_type(context);
        let arg_val = cast_value(context, arg_val, param_type)?;
        value_args.push(arg_val.value);
    }
    let value = LLVMBuildCall2(context.builder, LLVMGlobalGetValueType(function), function, value_args.as_mut_ptr(), value_args.len() as u32, c"".as_ptr());

    Ok(AnyValue::new_from_value(context, call.return_type, value))
} }
pub fn bin_op(context: &mut CodegenContext, _expr: &Expr, kind: &BinOpKind, lhs: &Expr, rhs: &Expr) -> Result<AnyValue> { unsafe {
    let lhs_val = match_expr(context, lhs)?;
    let rhs_val = match_expr(context, rhs)?;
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
    let dynamic_op = context.get_runtime_function(runtime_function);
    let dynamic_op_type = LLVMGlobalGetValueType(dynamic_op);
    let value = LLVMBuildCall2(context.builder, dynamic_op_type, dynamic_op,
                               [lhs_val.type_id, lhs_val.value, rhs_val.type_id, rhs_val.value].as_mut_ptr(), 4, c"".as_ptr());

    let type_id = LLVMBuildExtractValue(context.builder, value, 0, c"".as_ptr());
    let result = LLVMBuildExtractValue(context.builder, value, 1, c"".as_ptr());
    Ok(AnyValue { type_id, value: result })
} }
pub fn literal(context: &mut CodegenContext, _expr: &Expr, lit_kind: &LitKind) -> Result<AnyValue> {
    match lit_kind {
        LitKind::Number(n) => {
            Ok(AnyValue::new_number(context, *n))
        }
        LitKind::Bool(value) => {
            Ok(AnyValue::new_bool(context, *value))
        }
        LitKind::Text(text ) => {
            Ok(AnyValue::new_text(context, text))
        }
    }
}

pub fn subscript(context: &mut CodegenContext, lhs: &Expr, index: &Expr) -> Result<AnyValue> { unsafe {
    let array = match_expr(context, lhs)?;
    let array_ptr = LLVMBuildIntToPtr(context.builder, array.value,
                                      LLVMPointerTypeInContext(context.context, 0), c"array_ptr".as_ptr());

    let index_type = LLVMInt64TypeInContext(context.context);
    let index = match_expr(context, index)?;
    let index_value = LLVMBuildBitCast(
        context.builder,
        index.value,
        LLVMDoubleTypeInContext(context.context),
        c"".as_ptr(),
    );
    let index_value = LLVMBuildCast(
        context.builder,
        LLVMGetCastOpcode(index_value, 0, context.value_type, 0),
        index_value,
        index_type,
        c"casted_index".as_ptr(),
    );
    let index_type_id = LLVMBuildMul(context.builder, index_value, LLVMConstInt(index_type, 2, 0), c"".as_ptr());
    let index_value = LLVMBuildAdd(context.builder, index_type_id, LLVMConstInt(index_type, 1, 0), c"".as_ptr());
    let type_id = LLVMBuildInBoundsGEP2(context.builder, context.value_type, array_ptr,
                                [index_type_id].as_mut_ptr(), 1, c"".as_ptr());
    let value = LLVMBuildInBoundsGEP2(context.builder, context.value_type, array_ptr,
                              [index_value].as_mut_ptr(), 1, c"".as_ptr());
    let type_id = LLVMBuildLoad2(context.builder, context.value_type, type_id, c"".as_ptr());
    let value = LLVMBuildLoad2(context.builder, context.value_type, value, c"".as_ptr());

    Ok(AnyValue {
        type_id,
        value,
    })
} }
pub fn array(context: &mut CodegenContext, exprs: &Vec<Expr>) -> Result<AnyValue> { unsafe {
    let values = exprs.iter().map(|e| match_expr(context, e)).collect::<Result<Vec<AnyValue>>>()?;
    let array = AnyValue::new_array(context, values.len() * 2);
    for (i, value) in values.iter().enumerate() {
        let element_type = LLVMBuildGEP2(context.builder, context.value_type, array.value, [LLVMConstInt(context.value_type, (i*2) as u64, 0)].as_mut_ptr(), 1, c"element.type".as_ptr());
        let element_value = LLVMBuildGEP2(context.builder, context.value_type, array.value, [LLVMConstInt(context.value_type, (i*2+1) as u64, 0)].as_mut_ptr(), 1, c"element.value".as_ptr());
        LLVMBuildStore(context.builder, value.type_id, element_type);
        LLVMBuildStore(context.builder, value.value, element_value);
    }
    let array = AnyValue::new(array.type_id, LLVMBuildPtrToInt(context.builder, array.value, context.value_type, c"".as_ptr()));
    Ok(array)
} }