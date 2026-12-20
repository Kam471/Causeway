//! Recording support for a mesh PSO split into compute and vertex stages.
//! The graphics bind has already resolved the guest buffers, tables and
//! descriptors. Copy those exact arguments, including the complete value
//! of any partially updated constant block.
use super::{Arg, Had, HostList, Sent, State};
use crate::pipeline::host::replay::Pipeline;
use windows::Win32::Graphics::Direct3D::{
    D3D_PRIMITIVE_TOPOLOGY, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D12::*;

impl Sent {
    fn mesh_arguments(&self, count: u32) -> Option<&[Had]> {
        let args = self.had[0].get(..count as usize)?;
        args.iter()
            .all(|arg| {
                (Arg::Srv as u8..=Arg::Table as u8).contains(&arg.kind)
                    || arg.kind == Arg::Constants as u8 && !arg.words.is_empty()
            })
            .then_some(args)
    }
}

/// # Safety
/// The pipeline has the same parameter order on compute as on graphics up
/// to its output, and all addresses and descriptor heaps stay bound.
unsafe fn set_compute(list: &ID3D12GraphicsCommandList, args: &[Had]) {
    for (index, arg) in args.iter().enumerate() {
        let i = index as u32;
        let address = arg.value;
        // SAFETY: caller's signature and lifetime guarantees. The argument
        // slice was checked by Sent::mesh_arguments before recording.
        unsafe {
            match arg.kind {
                k if k == Arg::Srv as u8 => list.SetComputeRootShaderResourceView(i, address),
                k if k == Arg::Cbv as u8 => list.SetComputeRootConstantBufferView(i, address),
                k if k == Arg::Uav as u8 => list.SetComputeRootUnorderedAccessView(i, address),
                k if k == Arg::Table as u8 => list
                    .SetComputeRootDescriptorTable(i, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: address }),
                k if k == Arg::Constants as u8 => list.SetComputeRoot32BitConstants(
                    i,
                    arg.words.len() as u32,
                    arg.words.as_ptr().cast(),
                    0,
                ),
                _ => unreachable!("validated mesh input"),
            }
        }
    }
}

impl State {
    fn with_mesh_inputs(&mut self, list: &HostList, p: &Pipeline, record: impl FnOnce()) -> bool {
        let Some(inputs) = self.sent.mesh_arguments(p.output) else {
            once!("compute mesh: missing graphics root arguments");
            return false;
        };
        let previous = self.fixed.at(list).topology;
        list.keep_pair(&p.compute, &p.compute_root);
        crate::barriers::mesh_replay(list, true);
        // SAFETY: the graphics bind retained all referenced objects. The
        // compute signature is its mesh subset in original order.
        unsafe {
            list.list.SetComputeRootSignature(&p.compute_root);
            set_compute(&list.list, inputs);
        }
        record();
        crate::barriers::mesh_replay(list, false);
        // The vertex pass changed IA state behind the fixed-state cache.
        // Restore what the guest last set, even if it issues no further
        // topology calls before its next ordinary draw.
        if let Some(previous) = previous
            && previous != D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST.0
        {
            // SAFETY: previous is a host topology set on this list.
            unsafe {
                list.list
                    .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(previous))
            };
        }
        self.host_compute_lost();
        true
    }

    pub(super) fn replay_indirect(
        &mut self,
        list: &HostList,
        p: &Pipeline,
        plan: crate::pipeline::host::replay::indirect::Plan,
        src: (&ID3D12Resource, u64),
        count: Option<(&ID3D12Resource, u64)>,
    ) -> bool {
        use crate::pipeline::host::replay::indirect::Commands;
        let Some(commands) = Commands::host() else {
            return false;
        };
        if self.sent.mesh_arguments(p.output).is_none() {
            return false;
        }
        let Some(output) = list.mesh_output(plan.batches.bytes.into()) else {
            return false;
        };
        let Some(args) = list.mesh_arguments(plan.bytes()) else {
            return false;
        };
        // The normal clamp barrier targets EXECUTE_INDIRECT. Order the
        // additional compute read of its output and the live counter.
        crate::barriers::mesh_replay(list, true);
        // SAFETY: the clamp, the refreshed counter and both private
        // buffers stay on this list. The helper PSO has session lifetime.
        let generated = unsafe { commands.generate(&list.list, p, plan, src, count, &args) };
        if generated.is_none() {
            return false;
        }
        self.with_mesh_inputs(list, p, || {
            // SAFETY: same plan, inputs and resources as the generation
            // above. The compute stage now has the original mesh bindings.
            unsafe { p.record_indirect(&list.list, commands, plan, &args, &output) };
        })
    }

    pub(super) fn replay_direct(&mut self, list: &HostList, p: &Pipeline, groups: u32) -> bool {
        if groups == 0 {
            return true;
        }
        let Some(batches) = p.batches(groups) else {
            return false;
        };
        let Some(output) = list.mesh_output(batches.bytes.into()) else {
            once!("compute mesh: cannot allocate output buffer");
            return false;
        };
        // Allocate all uploads before recording the first batch. Failing
        // halfway through could leave a partial draw with guest side effects.
        let bases = if p.reads_base {
            let Some((gpu, data)) = list.scratch(batches.upload_bytes()) else {
                return false;
            };
            // SAFETY: allocated the full upload above.
            unsafe { batches.write_bases(data) };
            gpu
        } else {
            0
        };
        self.with_mesh_inputs(list, p, || {
            // SAFETY: disjoint uploads and one reusable output retained by this list.
            unsafe { p.record_batches(&list.list, &output, bases, batches) };
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_copies_only_known_mesh_arguments_and_keeps_partial_constants() {
        let mut sent = Sent::default();
        assert!(sent.mesh_arguments(0).unwrap().is_empty());
        assert!(sent.mesh_arguments(1).is_none());
        sent.at(false, 0).kind = Arg::Srv as u8;
        sent.at(false, 1).kind = Arg::Table as u8;
        sent.update_constants(false, 2, &[1, 2, 3, 4]);
        sent.update_constants(false, 2, &[1, 9, 3, 4]);
        sent.at(false, 3).kind = Arg::Cbv as u8;
        sent.at(false, 4).kind = Arg::Uav as u8;
        sent.begin(true);
        assert_eq!(sent.mesh_arguments(5).unwrap()[2].words, [1, 9, 3, 4]);
        sent.forget(false, 4);
        assert!(sent.mesh_arguments(5).is_none());
        assert!(sent.mesh_arguments(4).is_some());
        sent.begin(false);
        assert!(sent.mesh_arguments(1).is_none());
    }
}
