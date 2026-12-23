pub mod lexer;
pub mod parser;
pub mod span;
pub mod codegen;
pub mod analysis;

use std::ffi::{CStr, CString};
use std::process::Output;
use anyhow::{anyhow, Result};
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

    #[clap(short)]
    output: Option<String>,
}

fn main() -> Result<()> {
    let options = Options::parse();

    let contents = std::fs::read_to_string(options.input.clone())?;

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

    let output_path = "output.o";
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

        LLVMTargetMachineEmitToFile(
            codegen_context.target_machine,
            codegen_context.module,
            CString::new(output_path).unwrap().as_ptr(),
            llvm_sys::target_machine::LLVMCodeGenFileType::LLVMObjectFile,
            &mut error,
        );
        LLVMDisposeMessage(error);
    }

    let scrt1 = command("gcc", &["-print-file-name=Scrt1.o"])?;
    let crti = command("gcc", &["-print-file-name=crti.o"])?;
    let crtbeginS = command("gcc", &["-print-file-name=crtbeginS.o"])?;
    let crtendS = command("gcc", &["-print-file-name=crtendS.o"])?;
    let crtn = command("gcc", &["-print-file-name=crtn.o"])?;
    let search_dirs = command("gcc", &["-print-search-dirs"])?;

    let dirs = unsafe { std::str::from_utf8_unchecked(&search_dirs.stdout).trim() };
    let libraries = dirs.find("libraries: ").unwrap();
    let mut search_dirs = dirs[(libraries+12)..].split(":")
        .map(|s| "-L".to_owned() + s.trim()).collect::<Vec<_>>();

    let mut args = vec![
        "-dynamic-linker".to_string(),
        "/lib64/ld-linux-x86-64.so.2".to_string(),
        "-m".to_string(), "elf_x86_64".to_string(),
        "-pie".to_string(),

        unsafe { std::str::from_utf8_unchecked(&scrt1.stdout).trim() }.to_string(),
        unsafe { std::str::from_utf8_unchecked(&crti.stdout).trim() }.to_string(),
        unsafe { std::str::from_utf8_unchecked(&crtbeginS.stdout).trim() }.to_string(),

        output_path.to_string(),

        "-o".to_string(),
        options.output.clone().unwrap_or("output".to_string()).to_string(),
        unsafe { std::str::from_utf8_unchecked(&crtendS.stdout).trim() }.to_string(),
        unsafe { std::str::from_utf8_unchecked(&crtn.stdout).trim() }.to_string(),
        // "/usr/bin/../lib64/gcc/x86_64-pc-linux-gnu/16/crtendS.o".to_string(),
        // "/usr/bin/../lib64/gcc/x86_64-pc-linux-gnu/16/../../../../lib64/crtn.o".to_string(),
    ];
    args.append(&mut search_dirs);
    args.append(&mut vec![
        "-lc".to_string(),
        "-lm".to_string(),
        "-lgcc".to_string(),
        "-lgcc_s".to_string(),
    ]);
    let result = lld_rs::link(lld_rs::LldFlavor::Elf, &args);
    result.ok().map_err(|e| anyhow::anyhow!("Linking failed: {}", e))?;

    std::fs::remove_file(output_path)?;

    println!("Compiled successfully!\n");

    let mut executable = std::process::Command::new(options.output.unwrap_or("output".to_string()));
    let output = executable.output()?;
    println!("{}", String::from_utf8_lossy(&output.stdout).trim());
    Ok(())
}

fn command(process: &str, args: &[&str]) -> Result<Output> {
    let output = std::process::Command::new(process).args(args).output()?;
    if !output.status.success() {
        unsafe {
            return Err(anyhow!("{} {:?} failed with status {}, output {}", process, args, output.status, std::str::from_utf8_unchecked(&output.stderr)));
        }
    }
    Ok(output)
}
