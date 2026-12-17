pub mod lexer;
pub mod parser;
pub mod span;
pub mod codegen;
pub mod analysis;

use anyhow::Result;
use clap::Parser as ClapParser;
use llvm_sys::analysis::LLVMVerifyModule;
use llvm_sys::core::{LLVMCreatePassManager, LLVMDisposeMessage, LLVMDumpModule};
use llvm_sys::target_machine::LLVMTargetMachineEmitToFile;
use crate::analysis::resolution::Resolver;
use crate::codegen::{start_codegen, CodegenContext};
use crate::lexer::tokenize;
use span::error::PError;
use crate::parser::Parser;
use crate::span::SourceFile;

#[derive(ClapParser)]
struct Options {
    input: String,
}

fn main() -> Result<()> {
    let options = Options::parse();

    let contents = std::fs::read_to_string(options.input.clone())?;

    // let tokens = tokenize(&contents, 0).collect::<Vec<_>>();
    // println!("{:?}", tokens);
    let mut did_error = false;

    let source_file = SourceFile::new(contents.clone());
    let mut effect_parser = Parser::new(tokenize(&contents, 0), source_file.clone());

    let mut effects_result = Vec::new();
    loop {
        effects_result.push(effect_parser.find_effect());
        if effect_parser.is_eof() {
            break;
        }
    }
    let mut effects = effects_result.iter().filter_map(|expr| {
        match expr {
            Ok(expr) => expr.clone(),
            Err(e) => {
                if let Some(error) = e.downcast_ref::<PError>() {
                    let mut error = error.clone();
                    error.fill_in_data(&source_file);
                    eprintln!("{}", error);
                } else {
                    eprintln!("{}", e);
                }
                did_error = true;
                None
            }
        }
    }).collect::<Vec<_>>();
    if did_error {
        return Ok(());
    }

    let mut parser = Parser::new(tokenize(&contents, 0), source_file.clone()).with_effects(effects);
    let mut exprs_result = Vec::new();
    loop {
        let expr = parser.expr_statement();
        exprs_result.push(expr);
        if parser.is_eof() {
            break;
        }
    }
    let mut exprs = exprs_result.iter().filter_map(|expr| {
        match expr {
            Ok(expr) => Some(expr.clone()),
            Err(e) => {
                if let Some(error) = e.downcast_ref::<PError>() {
                    let mut error = error.clone();
                    error.fill_in_data(&source_file);
                    eprintln!("{}", error);
                } else {
                    eprintln!("{}", e);
                }
                did_error = true;
                None
            }
        }
    }).collect::<Vec<_>>();
    // don't do codegen with incomplete expressions
    if did_error {
        return Ok(());
    }
    println!("Finished parsing");

    let mut resolver = Resolver::new();
    for expr in exprs.iter_mut() {
        if let Err(e) = resolver.resolve_expr(expr) {
            if let Some(error) = e.downcast_ref::<PError>() {
                let mut error = error.clone();
                error.fill_in_data(&source_file);
                eprintln!("{}", error);
            } else {
                eprintln!("{}", e);
            }
            did_error = true;
        }
    }
    if did_error {
        return Ok(());
    }
    println!("Finished resolving");

    let mut type_checker = analysis::type_check::TypeChecker {};
    let typed_exprs = exprs.iter_mut().filter_map(|expr| {
        match type_checker.check_expr(expr) {
            Ok(expr) => Some(expr),
            Err(e) => {
                if let Some(error) = e.downcast_ref::<PError>() {
                    let mut error = error.clone();
                    error.fill_in_data(&source_file);
                    eprintln!("{}", error);
                } else {
                    eprintln!("{}", e);
                }
                did_error = true;
                None
            }
        }
    }).collect::<Vec<_>>();
    if did_error {
        return Ok(());
    }
    println!("Finished type checking");
    println!("Typed expressions: {:#?}", typed_exprs);

    let mut codegen_context = CodegenContext::new(source_file);

    unsafe {
        start_codegen(&mut codegen_context, typed_exprs.clone())?;

        LLVMDumpModule(codegen_context.module);
        let mut error = std::ptr::null_mut();
        if LLVMVerifyModule(
            codegen_context.module,
            llvm_sys::analysis::LLVMVerifierFailureAction::LLVMPrintMessageAction,
            &mut error,
        ) != 0 {
            eprintln!("LLVM module verification failed: {:?}", error);
            std::process::exit(1);
        }

        let output_path = c"target/debug/output.o";
        LLVMTargetMachineEmitToFile(
            codegen_context.target_machine,
            codegen_context.module,
            output_path.as_ptr(),
            llvm_sys::target_machine::LLVMCodeGenFileType::LLVMObjectFile,
            &mut error,
        );
        LLVMDisposeMessage(error);
    }


    Ok(())
}
