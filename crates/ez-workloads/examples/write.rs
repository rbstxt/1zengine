//! 計測の題材の `.1z` をまとめて書き出す。
//!
//! `cargo run -p ez-workloads --example write -- <出力先フォルダー> [scale]`

use std::path::PathBuf;
use std::process::ExitCode;

use ez_workloads::Workload;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let out_dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("workloads"));
    let scale = args
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1.0);

    if let Err(error) = run(&out_dir, scale) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(out_dir: &std::path::Path, scale: f64) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{out_dir:?} を作れません: {e}"))?;
    for workload in Workload::ALL {
        let file = workload.build(scale);
        let bytes = file.write().map_err(|e| e.to_string())?;
        let path = out_dir.join(format!("{}.1z", workload.name()));
        std::fs::write(&path, &bytes).map_err(|e| format!("{path:?} を書けません: {e}"))?;
        println!(
            "{}: {} バイト -> {}",
            workload.name(),
            bytes.len(),
            path.display()
        );
    }
    Ok(())
}
