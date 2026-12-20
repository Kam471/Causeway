//! Exercise the guest shader translator on an offline host without title
//! files, a D3D12 device or a graphics toolkit. External validation is opt-in.
use anyhow::{Context, Result, ensure};
use larp_shader::emit::{self, validator::Validator};
use larp_shader::{Container, FourCC};

const PIXEL: u32 = 0;
const VERTEX: u32 = 1;
const GEOMETRY: u32 = 2;
const COMPUTE: u32 = 5;
const MESH: u32 = 13;
const PROGRAMS: usize = 67;

fn check_stage(bytes: &[u8], stage: u32) -> Result<()> {
    let shader = Container::parse(bytes)?;
    let data = shader.part(FourCC::DXIL).context("missing DXIL")?.data;
    let word = data.first_chunk::<4>().context("missing program version")?;
    ensure!(
        u32::from_le_bytes(*word) >> 16 == stage,
        "incorrect shader stage"
    );
    ensure!(
        shader.part(FourCC::PSV0).is_some(),
        "missing pipeline metadata"
    );
    Ok(())
}

fn check(mut validator: Option<Validator>) -> Result<usize> {
    let mut count = 0;
    let mut program = |name: &str, stage, mut code: Vec<u8>| -> Result<()> {
        check_stage(&code, stage).with_context(|| format!("reading {name}"))?;
        if let Some(v) = &mut validator {
            v.validate(&mut code)
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("validating {name}"))?;
        }
        count += 1;
        Ok(())
    };

    for code in emit::offset_programs()? {
        program("translated offset sample", COMPUTE, code)?;
    }
    for code in emit::gradient_programs(true)? {
        program("translated explicit gradient", COMPUTE, code)?;
    }
    for code in emit::gather_programs(true)? {
        program("translated gather positions", COMPUTE, code)?;
    }
    for code in emit::offset_comparisons()? {
        program("pixel comparison with offset", PIXEL, code)?;
    }
    for variant in [false, true] {
        program(
            "writable image dimensions",
            COMPUTE,
            emit::image_dimensions_probe(variant),
        )?;
        program(
            "64-bit image atomics",
            COMPUTE,
            emit::image_atomic_probe(variant),
        )?;
        program("3D texture access", COMPUTE, emit::volume_program(variant))?;
        program(
            "instance preparation",
            COMPUTE,
            emit::ray_instances_program(variant),
        )?;
        for half in [false, true] {
            program(
                "three-channel buffer",
                COMPUTE,
                emit::rgb32_program(variant, half)?,
            )?;
        }
    }
    program(
        "combined 64-bit image maxima",
        COMPUTE,
        emit::image_atomic_umax_probe(),
    )?;
    program("packed light writes", COMPUTE, emit::lighting_program(true))?;
    program("shared exponent loads", COMPUTE, emit::lighting_program(false))?;
    program("depth plane loads", COMPUTE, emit::depth_program())?;
    program("ray copy", COMPUTE, emit::ray_copy_program())?;
    program(
        "software ray traversal",
        COMPUTE,
        emit::software_ray_program()?,
    )?;
    program("indirect arguments", COMPUTE, emit::mesh_argument_program())?;
    let pixel = emit::mesh_probe_pixel();
    for (batch, source) in [
        (false, emit::mesh_probe_source()),
        (true, emit::mesh_batch_source()),
    ] {
        let original = emit::translate(&source)?;
        if !batch {
            let linked = emit::link_mesh(&source, &original, Some(&pixel))
                .context("linking mesh to pixel input")?;
            let depth = emit::link_mesh(&source, &original, None).context("linking depth mesh")?;
            program("linked mesh", MESH, linked)?;
            program("depth mesh", MESH, depth)?;
        }
        let pair = emit::mesh_replay(&source, &original).context("creating mesh replay")?;
        ensure!(pair.reads_base == batch, "unexpected mesh group input");
        program("mesh", MESH, original.dxil)?;
        program("mesh replay compute", COMPUTE, pair.compute)?;
        program("mesh replay vertex", VERTEX, pair.vertex)?;
    }
    program("mesh pixel", PIXEL, pixel)?;
    let ms = emit::mesh_weights_source();
    let ps = emit::mesh_weights_pixel();
    let mesh = emit::translate(&ms)?;
    let pixel = emit::translate(&ps)?;
    let (pair, linked) = emit::mesh_replay_weights(&ms, &mesh, &ps, &pixel, false)
        .context("linking per-corner pixel inputs")?;
    let vs = emit::triangle_weights_vertex();
    let (gs, fragment) = emit::triangle_weights(&vs, &ps, &pixel, false)
        .context("linking indexed triangle inputs")?;
    program("indexed vertex", VERTEX, vs)?;
    program("triangle geometry", GEOMETRY, gs)?;
    program("indexed triangle pixel", PIXEL, fragment)?;
    program("weighted mesh", MESH, mesh.dxil)?;
    program("native triangle weights", PIXEL, pixel.dxil)?;
    program("weighted mesh compute", COMPUTE, pair.compute)?;
    program("triangle weight producer", VERTEX, pair.vertex)?;
    program("interpolated triangle weights", PIXEL, linked)?;
    ensure!(count == PROGRAMS, "incomplete offline shader check");
    Ok(count)
}

pub fn run(validate: bool) -> Result<()> {
    let validator = validate
        .then(Validator::checked)
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let count = check(validator)?;
    println!("Offline shaders: {count} synthetic programs checked.");
    if validate {
        println!("DXIL validator accepted all {count} programs.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_programs_are_complete_without_a_driver_or_validator() {
        assert_eq!(check(None).unwrap(), PROGRAMS);
    }

    #[test]
    fn incorrect_stage_and_truncation_fail() {
        let code = emit::image_dimensions_probe(true);
        assert!(check_stage(&code, PIXEL).is_err());
        assert!(check_stage(&code[..32], COMPUTE).is_err());
    }
}
