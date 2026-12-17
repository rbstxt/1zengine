//! `ez-workloads` の計算題材でフレーム時間を出す。CI の比較に使う。
//!
//! `cargo run -p ez-vm --release --example bench_workload`

use std::sync::Arc;
use std::time::Instant;

use ez_vm::{Machine, Program};
use ez_workloads::Workload;

fn main() {
    for workload in [Workload::ManySmall, Workload::Shapes, Workload::Compute] {
        measure(workload);
    }
}

fn measure(workload: Workload) {
    let name = workload.name();
    let file = workload.build(1.0);
    let project = &file.project;

    let compile_start = Instant::now();
    let program = Arc::new(Program::compile(project).expect("workload"));
    let compile_ms = compile_start.elapsed().as_secs_f64() * 1.0e3;

    let init_start = Instant::now();
    let mut machine = Machine::new(program).expect("workload init");
    let init_ms = init_start.elapsed().as_secs_f64() * 1.0e3;

    let mut out = Vec::new();
    machine.frame(0.0, &mut out).expect("準備");
    let times = 20;
    let mut frames = Vec::with_capacity(times);
    let mut draws = 0_usize;
    for index in 0..times {
        let start = Instant::now();
        machine
            .frame(index as f64 * 0.05, &mut out)
            .expect("フレーム");
        frames.push(start.elapsed().as_secs_f64() * 1.0e6);
        draws += out.len();
    }
    let average = frames.iter().sum::<f64>() / frames.len() as f64;
    frames.sort_by(f64::total_cmp);
    let p95 = frames[((frames.len() - 1) as f64 * 0.95) as usize];
    println!(
        "{name} compile_ms={compile_ms:.3} init_ms={init_ms:.3} frame_us_avg={average:.1} frame_us_p95={p95:.1} draws_avg={:.1}",
        draws as f64 / times as f64,
    );
}
