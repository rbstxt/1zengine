//! `.1z` を `.sb3` に変換する。
//!
//! `cargo run -p ez-build --example build -- 入力.1z 出力.sb3`

use std::process::ExitCode;

use ez_build::BuildOptions;
use ez_file::EzFile;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("使い方: cargo run -p ez-build --example build -- 入力.1z 出力.sb3");
        return ExitCode::FAILURE;
    }
    match run(&args[0], &args[1]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(input: &str, output: &str) -> Result<(), String> {
    let input_bytes = std::fs::read(input).map_err(|e| format!("{input} を読めません: {e}"))?;
    let file = EzFile::read(&input_bytes).map_err(|e| e.to_string())?;
    let built = ez_build::build(&file, &BuildOptions::default()).map_err(|errors| {
        errors
            .iter()
            .map(|error| format!("エラー: {}", error.message))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    std::fs::write(output, &built.sb3).map_err(|e| format!("{output} を書けません: {e}"))?;
    println!("{}", built.report.summary_line());
    for warning in &built.report.warnings {
        eprintln!("警告: {warning}");
    }
    Ok(())
}
