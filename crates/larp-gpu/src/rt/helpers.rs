//! Compilation choices for the layer-owned ray tracing preparation passes.
//! Root parameter indices and caller data are the same for every choice.
//! Generated DXIL uses the translator's space 1 for raw buffers.
use super::{Pass, RootShape};
use anyhow::{Context, Result};
use std::borrow::Cow;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kernel {
    Decode,
    Positions,
    Instances,
    Sanitized,
    Triangles,
    Paired,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Windows,
    Wine,
    #[cfg(larp_helper_dxc)]
    Precompiled,
}

impl Mode {
    pub(super) fn runtime() -> Self {
        if crate::wine_hlsl::enabled() {
            Self::Wine
        } else {
            Self::Windows
        }
    }
}

impl Kernel {
    pub(super) fn source(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Decode => super::DECODE,
            Self::Positions => super::POSITIONS,
            Self::Instances => super::INSTANCES,
            Self::Sanitized => super::INSTANCES_SANITIZED,
            Self::Triangles => super::TRIANGLES,
            Self::Paired => return Cow::Owned(super::paired_triangles()),
            Self::Copy => super::COPY,
        })
    }

    pub(super) fn shape(self) -> &'static RootShape {
        match self {
            Self::Decode => &super::DECODE_ROOT,
            Self::Positions => &super::POSITIONS_ROOT,
            Self::Instances | Self::Sanitized => &super::INSTANCES_ROOT,
            Self::Triangles | Self::Paired => &super::TRIANGLES_ROOT,
            Self::Copy => &super::COPY_ROOT,
        }
    }

    #[cfg(larp_helper_dxc)]
    fn precompiled(self) -> &'static [u8] {
        macro_rules! shader {
            ($name:literal) => {
                include_bytes!(concat!(env!("OUT_DIR"), "/rt-", $name, ".dxil"))
            };
        }
        match self {
            Self::Decode => shader!("decode"),
            Self::Positions => shader!("positions"),
            Self::Instances => shader!("instances"),
            Self::Sanitized => shader!("instances_sanitized"),
            Self::Triangles => shader!("triangles"),
            Self::Paired => shader!("paired"),
            Self::Copy => shader!("copy"),
        }
    }

    pub(super) fn compile(self, mode: Mode) -> Result<(Cow<'static, [u8]>, u32)> {
        use larp_shader::emit::{ROOT_CBV_SPACE, ray_copy_program, ray_instances_program};
        match mode {
            #[cfg(larp_helper_dxc)]
            Mode::Precompiled => Ok((Cow::Borrowed(self.precompiled()), 0)),
            Mode::Wine if matches!(self, Self::Instances | Self::Sanitized | Self::Copy) => {
                // Wine 10 lacks RWByteAddressBuffer.Load4 and InterlockedAdd.
                // Keep the original counter update even in the fallback.
                let mut bytes = if self == Self::Copy {
                    ray_copy_program()
                } else {
                    ray_instances_program(self == Self::Sanitized)
                };
                crate::d3dmetal::Backend::D3DMetal
                    .identify_shader(&mut bytes)
                    .map_err(anyhow::Error::msg)?;
                Ok((Cow::Owned(bytes), ROOT_CBV_SPACE))
            }
            Mode::Wine => {
                // Model 5.0 avoids broken register spaces in Wine 10 DXBC.
                let bytes = crate::wine_hlsl::compile_for(
                    &self.source(),
                    s!("main"),
                    crate::wine_hlsl::Stage::Compute,
                    true,
                )?;
                Ok((Cow::Owned(bytes), 0))
            }
            Mode::Windows => {
                let bytes = crate::host::compile(&self.source(), s!("main"), s!("cs_5_1"))?;
                Ok((Cow::Owned(bytes), 0))
            }
        }
    }

    pub(super) fn pipeline(self, device: &ID3D12Device, mode: Mode) -> Result<Pass> {
        let shape = self.shape();
        let (bytes, space) = self.compile(mode).context("compile ray tracing helper")?;
        create(device, shape, &bytes, space)
    }

    pub(super) fn preferred(self, device: &ID3D12Device) -> Result<Pass> {
        let mode = Mode::runtime();
        #[cfg(larp_helper_dxc)]
        if mode == Mode::Wine {
            match self.pipeline(device, Mode::Precompiled) {
                Ok(pass) => return Ok(pass),
                Err(error) => {
                    tracing::warn!(kernel=?self, %error, "host ray tracing: retrying the runtime helper")
                }
            }
        }
        self.pipeline(device, mode)
    }

    pub(super) fn pass(self, device: &ID3D12Device) -> Option<Pass> {
        self.preferred(device).inspect_err(|error| {
            tracing::warn!(kernel = ?self, error = %format!("{error:#}"), "host ray tracing: helper unavailable")
        }).ok()
    }
}

pub(super) fn create(
    device: &ID3D12Device,
    shape: &RootShape,
    bytes: &[u8],
    space: u32,
) -> Result<Pass> {
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    for (kind, count) in [
        (D3D12_ROOT_PARAMETER_TYPE_SRV, shape.srvs),
        (D3D12_ROOT_PARAMETER_TYPE_UAV, shape.uavs),
    ] {
        for r in 0..count {
            let mut param = crate::host::root_param_descriptor(kind, r);
            param.Anonymous.Descriptor.RegisterSpace = space;
            params.push(param);
        }
    }
    let root = crate::host::root_signature_from_params(device, &params)
        .context("create ray tracing helper root")?;
    // SAFETY: borrowed signature and bytes outlive synchronous creation.
    let pso = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })
    }
    .context("create ray tracing helper pipeline")?;
    Ok(Pass { root, pso })
}
