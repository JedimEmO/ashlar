//! What a library material costs to bake: on the CPU, and on the GPU split
//! into compiling its kernels and running them.
//!
//! `bake-cost [resolution] [key...]`
//!
//! For each material it prints one tab-separated line:
//!
//! - `cpu_ms`: `ashlar_material::bake::bake` with mips, on four threads;
//! - `gpu_cold_ms` and `gpu_warm_ms`: `ashlar_bevy::gpu::bake_with_report`,
//!   twice on one baker. The first compiles every kernel; the baker keeps the
//!   pipelines it compiled, so the second compiles none and is the run alone.
//!   Set `__GL_SHADER_DISK_CACHE=0` on NVIDIA to keep the driver's own shader
//!   cache out of the cold column;
//! - `compile_pinned_ms` and `compile_plain_ms`: the kernels a GPU bake
//!   compiles (planned with `bake::device_plan`, so float and colour
//!   parameters are read from the uniform block), emitted with each
//!   `wgsl::Arithmetic` and turned into compute pipelines, which is naga's
//!   translation and the driver's compile and nothing else;
//! - `kernels` and `wgsl_bytes`: how many kernels the bake dispatches and how
//!   much pinned WGSL they are;
//! - whether the device can dispatch the graph at all, since one that cannot
//!   falls back to the CPU.
use std::{collections::BTreeMap, num::NonZeroUsize, time::Instant};

use anyhow::{Context, Result};
use ashlar_bevy::gpu::{GpuBaker, bake_with_report, dispatchable};
use ashlar_material::{
    bake::{self, BakeRequest},
    partition::{is_plane_port, over_planes, plane_port},
    wgsl::{self, Arithmetic, MeshInputs},
};
use bevy::render::render_resource::{
    PipelineCompilationOptions, RawComputePipelineDescriptor, ShaderModuleDescriptor, ShaderSource,
};

/// A handful that spans the library: masonry with a lattice, the reference
/// cobblestone, a metal, a timber, a ground, a city glazing, and the grass,
/// whose strand planes are a CPU pass on either backend.
const DEFAULT_KEYS: [&str; 8] = [
    "library:brick",
    "library:soi-cobblestone",
    "library:rusted-steel",
    "library:varnished-oak",
    "library:formed-concrete",
    "library:office-window",
    "library:road",
    "library:grass",
];

const THREADS: Option<NonZeroUsize> = NonZeroUsize::new(4);

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// Every kernel a GPU bake of `plan` emits, as `GpuBaker::rasterise` emits
/// them: one per plane that is not a strand plane, then one for the outputs.
fn kernels(plan: &bake::Plan, resolution: u32, arithmetic: Arithmetic) -> Result<Vec<String>> {
    let split = over_planes(&plan.ir, resolution)?;
    let mut modules = Vec::new();
    for (index, buffer) in split.runtime().buffers().iter().enumerate() {
        if buffer.strands.is_some() {
            continue;
        }
        let size = buffer.resolution.unwrap_or(split.resolution()).max(1);
        let kernel = wgsl::emit_compute_with(
            &split,
            size,
            std::slice::from_ref(&plane_port(index)),
            MeshInputs::Uniform,
            0,
            arithmetic,
        )?;
        modules.push(kernel.module().to_owned());
    }
    let ports: Vec<String> = split
        .runtime()
        .roots()
        .keys()
        .filter(|port| !is_plane_port(port))
        .cloned()
        .collect();
    let kernel = wgsl::emit_compute_with(
        &split,
        resolution,
        &ports,
        MeshInputs::Uniform,
        0,
        arithmetic,
    )?;
    modules.push(kernel.module().to_owned());
    Ok(modules)
}

fn compile(baker: &GpuBaker, modules: &[String]) -> f64 {
    let device = baker.device();
    let started = Instant::now();
    for (index, source) in modules.iter().enumerate() {
        let label = format!("bake-cost {index}");
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some(&label),
            source: ShaderSource::Wgsl(source.as_str().into()),
        });
        let _pipeline = device.create_compute_pipeline(&RawComputePipelineDescriptor {
            label: Some(&label),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: PipelineCompilationOptions::default(),
            cache: None,
        });
    }
    ms(started)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let resolution: u32 = args
        .next()
        .map_or(Ok(512), |r| r.parse())
        .context("resolution")?;
    let mut keys: Vec<String> = args.collect();
    if keys.is_empty() {
        keys = DEFAULT_KEYS.iter().map(|k| (*k).to_owned()).collect();
    }
    let library = ashlar_showcase::materials::graphs();
    let baker = GpuBaker::headless();
    let params = BTreeMap::new();
    println!(
        "key\tresolution\tcpu_ms\tgpu_cold_ms\tgpu_warm_ms\tcompile_pinned_ms\tcompile_plain_ms\tkernels\twgsl_bytes\tdispatchable"
    );
    for key in &keys {
        let graph = library
            .get(key)
            .with_context(|| format!("no graph {key}"))?;
        let request = BakeRequest {
            graph,
            library: &library,
            params: &params,
            resolution,
            mips: true,
            threads: THREADS,
        };
        let started = Instant::now();
        if let Err(error) = bake::bake(&request) {
            println!("{key}\t{resolution}\tdoes not bake: {error}");
            continue;
        }
        let cpu = ms(started);
        let plan = bake::device_plan(&request)?;
        let can = dispatchable(&plan.ir, resolution);
        let (cold, warm, pinned_ms, plain_ms, count, bytes) = if can {
            let started = Instant::now();
            bake_with_report(&baker, &request)?;
            let cold = ms(started);
            let started = Instant::now();
            bake_with_report(&baker, &request)?;
            let warm = ms(started);
            let pinned_modules = kernels(&plan, resolution, Arithmetic::Pinned)?;
            let plain_modules = kernels(&plan, resolution, Arithmetic::Plain)?;
            let bytes: usize = pinned_modules.iter().map(String::len).sum();
            (
                cold,
                warm,
                compile(&baker, &pinned_modules),
                compile(&baker, &plain_modules),
                pinned_modules.len(),
                bytes,
            )
        } else {
            (f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0, 0)
        };
        println!(
            "{key}\t{resolution}\t{cpu:.0}\t{cold:.0}\t{warm:.0}\t{pinned_ms:.0}\t{plain_ms:.0}\t{count}\t{bytes}\t{can}"
        );
    }
    Ok(())
}
