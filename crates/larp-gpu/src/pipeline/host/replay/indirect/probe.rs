//! A draw with a padded stride and a GPU-resident count. The uncounted
//! pass ends in black, the zero-count pass must do nothing, and only a
//! correctly counted final pass can end in green.
use super::*;
use crate::guest::buffer;
use anyhow::ensure;

const RECORDS: [[u32; 3]; 6] = [
    [1, 1, 1],
    [3, 1, 1],
    [u32::MAX, 1, 1],
    [1, 0, 1],
    [1, 1, 2],
    [1, 1, 1],
];
const COUNTS: [Option<u64>; 3] = [None, Some(4), Some(8)];
const STRIDE: u32 = 20;
const SOURCE_OFFSET: u64 = 12;

pub(in crate::pipeline::host::replay) struct Test {
    commands: Commands,
    plan: Plan,
    upload: ID3D12Resource,
    source: ID3D12Resource,
    arguments: ID3D12Resource,
    readback: ID3D12Resource,
}

impl Test {
    pub(in crate::pipeline::host::replay) fn new(
        device: &ID3D12Device,
        batches: Batches,
    ) -> Result<Self> {
        let commands = Commands::new(device)?;
        let plan =
            Plan::new(batches, RECORDS.len() as u32, STRIDE).context("size indirect mesh pairs")?;
        let mut input = vec![0xcccc_ccccu32, 0, 5];
        for record in RECORDS {
            input.extend(record);
            input.extend([0xdddd_ddddu32, 0xeeee_eeee]);
        }
        let len = (input.len() * 4) as u64;
        let upload = buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            len,
        )?;
        let source = buffer(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COPY_DEST,
            len,
        )?;
        let arguments = buffer(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            plan.bytes(),
        )?;
        let readback = buffer(
            device,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
            plan.bytes() * COUNTS.len() as u64,
        )?;
        // SAFETY: input covers exactly the allocated upload bytes.
        unsafe {
            let mut address = std::ptr::null_mut();
            upload.Map(
                0,
                Some(&D3D12_RANGE { Begin: 0, End: 0 }),
                Some(&mut address),
            )?;
            ensure!(!address.is_null(), "missing indirect mesh upload");
            std::ptr::copy_nonoverlapping(input.as_ptr(), address.cast(), input.len());
            upload.Unmap(0, None);
        }
        Ok(Self {
            commands,
            plan,
            upload,
            source,
            arguments,
            readback,
        })
    }

    /// # Safety
    /// Open direct list with the caller's synthetic graphics state bound.
    /// Retain self and both pipeline resources through queue completion.
    pub(in crate::pipeline::host::replay) unsafe fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        pipeline: &Pipeline,
        scratch: &ID3D12Resource,
    ) -> Result<()> {
        let common = D3D12_RESOURCE_STATE_COMMON;
        let copy = D3D12_RESOURCE_STATE_COPY_SOURCE;
        // SAFETY: all resources are sized in new, including three distinct
        // readback regions. Each round ends with both private buffers COMMON.
        unsafe {
            list.CopyBufferRegion(
                &self.source,
                0,
                &self.upload,
                0,
                self.source.GetDesc().Width,
            );
            list.ResourceBarrier(&[transition(
                &self.source,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            for (i, count) in COUNTS.into_iter().enumerate() {
                self.commands
                    .generate(
                        list,
                        pipeline,
                        self.plan,
                        (&self.source, SOURCE_OFFSET),
                        count.map(|at| (&self.source, at)),
                        &self.arguments,
                    )
                    .context("record indirect mesh arguments")?;
                list.SetComputeRootSignature(&pipeline.compute_root);
                pipeline.record_indirect(list, &self.commands, self.plan, &self.arguments, scratch);
                list.ResourceBarrier(&[transition(&self.arguments, common, copy)]);
                let bytes = self.plan.bytes();
                list.CopyBufferRegion(&self.readback, i as u64 * bytes, &self.arguments, 0, bytes);
                list.ResourceBarrier(&[transition(&self.arguments, copy, common)]);
            }
        }
        Ok(())
    }

    /// Called after the fence. Validate empty commands as carefully as
    /// active ones so that stale tails cannot pass a final pixel check.
    pub(in crate::pipeline::host::replay) fn check(&self) -> Result<()> {
        let mut expected = Vec::new();
        for groups in [[1u32, 3, 0, 0, 0, 1], [0; 6], [1, 3, 0, 0, 0, 0]] {
            for n in groups {
                for base in [0u32, 2] {
                    let size = n.saturating_sub(base).min(2);
                    expected.extend([base, size, 1, 1, 3, size, 0, 0]);
                }
            }
        }
        ensure!(
            expected.len() == 288
                && 4 * expected.len() as u64 == self.plan.bytes() * COUNTS.len() as u64,
            "unexpected mesh probe word count"
        );
        // SAFETY: the fence is complete. The full mapping was written by
        // the copies above and is compared before unmapping.
        let mismatch = unsafe {
            let mut address = std::ptr::null_mut();
            self.readback.Map(0, None, Some(&mut address))?;
            ensure!(
                !address.is_null(),
                "missing indirect mesh argument readback"
            );
            let actual = std::slice::from_raw_parts(address.cast::<u32>(), expected.len());
            let result = actual
                .iter()
                .zip(&expected)
                .position(|(a, b)| a != b)
                .map(|i| (i, actual[i], expected[i]));
            self.readback
                .Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            result
        };
        if let Some((i, value, expected)) = mismatch {
            anyhow::bail!("indirect mesh argument word {i} was {value}, expected {expected}");
        }
        println!("D3D12: indirect mesh batches matched all 288 words.");
        Ok(())
    }
}
