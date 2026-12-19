//! A small, allowlisted description of the test environment. No hostname,
//! serial, registry ID, environment dump or user paths. Metal capabilities
//! apply to the native device, independently of the guest's D3D12 queries.
use std::fmt;

#[derive(Debug, Default)]
pub struct SystemInfo {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub memory_mib: Option<u64>,
    pub logical_cpus: Option<u32>,
    pub device: Option<DeviceInfo>,
}

#[derive(Debug)]
pub struct DeviceInfo {
    pub name: String,
    pub family: Option<u8>,
    pub unified: bool,
    pub working_set_mib: u64,
    pub max_buffer_mib: usize,
    pub bc_textures: bool,
    pub ray_queries: bool,
    pub sample_counts: Vec<usize>,
}

#[cfg(target_os = "macos")]
fn sysctl(key: &str) -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!value.is_empty() && !value.contains(char::is_control)).then_some(value)
}

/// The highest family this version of the bindings knows how to query.
/// A new chip can support all of these. Never infer a chip model from it.
#[cfg(target_os = "macos")]
pub fn system_info() -> SystemInfo {
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily as Family};
    let device = objc2::rc::autoreleasepool(|_| {
        let device = MTLCreateSystemDefaultDevice()?;
        let family = [
            (10, Family::Apple10),
            (9, Family::Apple9),
            (8, Family::Apple8),
            (7, Family::Apple7),
        ]
        .into_iter()
        .find_map(|(n, family)| device.supportsFamily(family).then_some(n));
        Some(DeviceInfo {
            name: device.name().to_string(),
            family,
            unified: device.hasUnifiedMemory(),
            working_set_mib: device.recommendedMaxWorkingSetSize() >> 20,
            max_buffer_mib: device.maxBufferLength() >> 20,
            bc_textures: device.supportsBCTextureCompression(),
            ray_queries: device.supportsRaytracing(),
            sample_counts: [1, 2, 4, 8, 16]
                .into_iter()
                .filter(|&n| device.supportsTextureSampleCount(n))
                .collect(),
        })
    });
    SystemInfo {
        os: sysctl("kern.osproductversion"),
        cpu: sysctl("machdep.cpu.brand_string"),
        memory_mib: sysctl("hw.memsize")
            .and_then(|n| n.parse::<u64>().ok())
            .map(|bytes| bytes >> 20),
        logical_cpus: sysctl("hw.logicalcpu").and_then(|n| n.parse().ok()),
        device,
    }
}

impl fmt::Display for SystemInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "macOS {} · {}",
            self.os.as_deref().unwrap_or("unknown"),
            self.cpu.as_deref().unwrap_or("CPU unknown")
        )?;
        if let Some(threads) = self.logical_cpus {
            write!(f, " · {threads} logical CPUs")?;
        }
        if let Some(mib) = self.memory_mib {
            write!(f, " · {mib} MiB RAM")?;
        }
        let Some(gpu) = &self.device else {
            return write!(
                f,
                "\nNo default Metal device. Hardware checks are unavailable."
            );
        };
        write!(f, "\n{}", gpu.name)?;
        if let Some(family) = gpu.family {
            write!(f, " · Apple GPU family {family}")?;
        }
        let available = |supported| {
            if supported {
                "available"
            } else {
                "unavailable"
            }
        };
        let samples = gpu
            .sample_counts
            .iter()
            .map(|n| format!("{n}×"))
            .collect::<Vec<_>>()
            .join(", ");
        write!(
            f,
            "\nUnified memory {} · Recommended working set {} MiB · Max buffer {} MiB",
            if gpu.unified { "yes" } else { "no" },
            gpu.working_set_mib,
            gpu.max_buffer_mib
        )?;
        write!(
            f,
            "\nBC textures {} · Metal ray tracing API {} · Samples {samples}",
            available(gpu.bc_textures),
            available(gpu.ray_queries)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_runner_can_report_the_cpu_without_a_device() {
        let info = SystemInfo {
            cpu: Some("Apple CPU".into()),
            ..Default::default()
        };
        let report = info.to_string();
        assert!(report.contains("Apple CPU"));
        assert!(report.contains("No default Metal device"));
        assert!(!report.contains("MiB"));
    }

    #[test]
    fn future_chips_need_no_family_name_or_dxr_inference() {
        let info = SystemInfo {
            device: Some(DeviceInfo {
                name: "Test GPU".into(),
                family: None,
                unified: true,
                working_set_mib: 4096,
                max_buffer_mib: 2048,
                bc_textures: true,
                ray_queries: true,
                sample_counts: vec![1, 4],
            }),
            ..Default::default()
        };
        let report = info.to_string();
        assert!(report.contains("Test GPU"));
        assert!(report.contains("4096 MiB"));
        assert!(!report.contains("DXR"));
        assert!(!report.contains("GPU family"));
    }
}
