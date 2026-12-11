//! Native numbers for the same entry points the wasm build exports, plus
//! the JIT for comparison. `cargo run --release --example bench --features jit -- file.vm`
use std::time::Instant;

use fidget::{
    context::Context,
    eval::Function,
    raster::voxel,
    render::{CancelToken, RenderHints, VoxelSize},
    shape::{BoundShape, Shape},
};

fn grid<F: Function + Clone>(s: &Shape<F>, n: usize) -> (f64, f64) {
    let tape = s.float_slice_tape(Default::default());
    let mut eval = Shape::<F>::new_float_slice_eval();
    let mut xs = Vec::with_capacity(n * n);
    let mut ys = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            xs.push(-1.0 + 2.0 * (i as f32 + 0.5) / n as f32);
            ys.push(1.0 - 2.0 * (j as f32 + 0.5) / n as f32);
        }
    }
    let zs = vec![0.0f32; n * n];
    let t = Instant::now();
    let mut sum = 0.0f64;
    for k in (0..n * n).step_by(256) {
        let e = (k + 256).min(n * n);
        let r = eval.eval(&tape, &xs[k..e], &ys[k..e], &zs[k..e]).unwrap();
        sum += r.iter().map(|v| *v as f64).sum::<f64>();
    }
    (t.elapsed().as_secs_f64(), sum)
}

fn render<F: Function + RenderHints + Clone>(s: &Shape<F>, size: u32) -> (f64, usize) {
    let cfg = voxel::RenderConfig::from_size(VoxelSize::from(size));
    let ev = voxel::EvalConfig { tile_sizes: None, threads: None, cancel: CancelToken::new() };
    let t = Instant::now();
    let img = voxel::render(BoundShape::try_from(s.clone()).unwrap(), &cfg, &ev).unwrap();
    let hit = img.into_iter().filter(|p| p.depth > 0).count();
    (t.elapsed().as_secs_f64(), hit)
}

fn run<F: Function + RenderHints + Clone>(name: &str, s: Shape<F>) {
    for n in [256, 1024] {
        let best = (0..5).map(|_| grid(&s, n)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        println!("{name} grid {n}^2: {:.2} ms, {:.0} kpts/s, sum {:.3}", best.0 * 1e3, (n * n) as f64 / best.0 / 1e3, best.1);
    }
    for size in [64, 256, 512] {
        let best = (0..5).map(|_| render(&s, size)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        println!("{name} voxel render {size}^3 (1 thread): {:.2} ms, {} hit px", best.0 * 1e3, best.1);
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("file.vm");
    let text = std::fs::read_to_string(&path).unwrap();
    let t = Instant::now();
    let (ctx, root) = Context::from_text(text.as_bytes()).unwrap();
    let vm = fidget::vm::VmShape::new(&ctx, root).unwrap();
    println!("{path}: parse+compile {:.2} ms, tape {} ops", t.elapsed().as_secs_f64() * 1e3, vm.size());
    run("vm ", vm);
    #[cfg(feature = "jit")]
    {
        let t = Instant::now();
        let jit = fidget::jit::JitShape::new(&ctx, root).unwrap();
        println!("jit compile {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
        run("jit", jit);
    }
}
