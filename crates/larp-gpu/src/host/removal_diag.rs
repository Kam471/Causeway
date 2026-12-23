//! Device-removed diagnostic data for Host (moved out of host.rs for the policy size limit).

use super::*;

/// The debug name a list of ours carries while device-removed data is on
/// ([`dred_name`]): the address we hold it at, so that a breadcrumb node
/// whose list pointer is not that address still names the list.
fn dred_list_name(list: *mut std::ffi::c_void) -> String {
    format!("larp list {list:p}")
}

/// Names a new list of ours ([`dred_list_name`]) when device-removed data
/// is on, for [`Host::removal_data`] to tell the breadcrumb nodes by.
pub(crate) fn dred_name(list: &ID3D12GraphicsCommandList) {
    if !dred_on() {
        return;
    }
    if let Ok(object) = list.cast::<ID3D12Object>() {
        // SAFETY: a plain call on a list of ours.
        let _ = unsafe { object.SetName(&windows::core::HSTRING::from(dred_list_name(list.as_raw()))) };
    }
}

/// Which of the lists `runs` (the addresses we hold them at) a breadcrumb
/// node is of: by the node's list pointer, else by the name [`dred_name`]
/// gave the list. A real GPU hang's node pointers can differ from the list
/// addresses, so the name is the fallback.
fn node_run(
    pointer: Option<*mut std::ffi::c_void>,
    name: Option<&str>,
    runs: &[*mut std::ffi::c_void],
) -> Option<usize> {
    pointer
        .and_then(|p| runs.iter().position(|&r| r == p))
        .or_else(|| name.and_then(|n| runs.iter().position(|&r| dred_list_name(r) == n)))
}

/// The debug name of a breadcrumb node's list, if it has one.
///
/// # Safety
/// `node` is a node of the runtime's breadcrumb output, valid while the device lives.
unsafe fn node_name(node: &D3D12_AUTO_BREADCRUMB_NODE) -> Option<String> {
    // SAFETY: the runtime's NUL-terminated name, or null.
    (!node.pCommandListDebugNameW.is_null())
        .then(|| unsafe { node.pCommandListDebugNameW.to_string() }.ok())
        .flatten()
}

impl Host {
    /// With `LARP_D3D12_DRED`: the faulting address and the allocations
    /// it lies in (by the names we give them) or the title memory copy just
    /// below it; for each list that did not finish, the command it stopped
    /// at and what the draws and dispatches in flight there run (the whole
    /// command in a diagnostics build, the program in one without; or, in
    /// lists that never started, the pipelines they bind).
    pub(super) fn removal_data(&self, runs: &[&HostList]) -> String {
        super::report_begins();
        if !dred_on() {
            return dred_next_start().to_owned();
        }
        let Ok(dred) = self.device.cast::<ID3D12DeviceRemovedExtendedData1>() else {
            // vkd3d-proton has only the settings, as stubs: no data.
            return "; no device-removed data from this D3D12".to_owned();
        };
        let mut text = String::new();
        let mut fault_va = None;
        // SAFETY: the outputs are the runtime's, valid while the device
        // lives; nodes are walked as linked, histories have their counts.
        unsafe {
            if let Ok(fault) = dred.GetPageFaultAllocationOutput1()
                && fault.PageFaultVA != 0
            {
                let va = fault.PageFaultVA;
                fault_va = Some(va);
                text.push_str(&format!("; page fault at {va:#x}"));
                for (what, head) in [
                    ("inside", fault.pHeadExistingAllocationNode),
                    ("inside freed", fault.pHeadRecentFreedAllocationNode),
                ] {
                    let mut names = Vec::new();
                    let mut node = head;
                    while let Some(n) = node.as_ref()
                        && names.len() < 8
                    {
                        let name = if n.ObjectNameW.is_null() {
                            "unnamed".to_owned()
                        } else {
                            n.ObjectNameW.to_string().unwrap_or_default()
                        };
                        names.push(format!("{name} (type {})", n.AllocationType.0));
                        node = n.pNext;
                    }
                    if !names.is_empty() {
                        text.push_str(&format!("; {what} {names:?}"));
                    }
                }
                text.push_str(&crate::shadow::near(va));
                text.push_str(&crate::descriptor::host::near_heaps(va));
            }
            // The plain output: the extended one (with marker texts) came
            // back without stopped lists on this host.
            let crumbs = match dred.GetAutoBreadcrumbsOutput() {
                Ok(crumbs) => crumbs,
                // Without the settings the runtime answers DXGI_ERROR_UNSUPPORTED
                // (0x887A0004), which reads like the removal's reason: it is not.
                Err(_) if !dred_on() => {
                    text.push_str(
                        "; no breadcrumbs: device-removed data is off (LARP_D3D12_DRED=1 records the command \
                         each list stopped at and the faulting address)",
                    );
                    return text;
                }
                Err(e) => {
                    text.push_str(&format!("; no breadcrumbs ({e})"));
                    return text;
                }
            };
            // Every list's progress (done/count), in the runtime's order.
            let mut progress = Vec::new();
            let held: Vec<*mut std::ffi::c_void> = runs.iter().map(|r| r.list.as_raw()).collect();
            let mut node = crumbs.pHeadAutoBreadcrumbNode;
            while let Some(p) = node.as_ref() {
                let done = p.pLastBreadcrumbValue.as_ref().copied().unwrap_or(0);
                let ours = p.pCommandList.as_ref().map(|l| l.as_raw());
                let index = node_run(ours, node_name(p).as_deref(), &held);
                progress.push(format!("{done}/{} {index:?}", p.BreadcrumbCount));
                node = p.pNext;
            }
            text.push_str(&format!("; breadcrumbs (done/count, list) {progress:?}"));
            // No list in flight and no faulting address: the GPU was not
            // stopped in a command of ours. The removal came from outside the
            // lists (the driver itself, e.g. NVIDIA's shader heap filled, or
            // a reset), which a switch on what the lists do will not change.
            if progress.is_empty() && fault_va.is_none() {
                text.push_str(
                    "; no list was in flight and no page fault: the device was removed outside our command \
                     lists (on NVIDIA check the shader heap: larp.exe nv-profile)",
                );
            }
            let mut plain = crumbs.pHeadAutoBreadcrumbNode;
            while let Some(p) = plain.as_ref() {
                let done = p.pLastBreadcrumbValue.as_ref().copied().unwrap_or(0);
                if done < p.BreadcrumbCount && !p.pCommandHistory.is_null() {
                    let history =
                        std::slice::from_raw_parts(p.pCommandHistory, p.BreadcrumbCount as usize);
                    let list = p.pCommandList.as_ref().map(|l| l.as_raw());
                    let name = node_name(p);
                    let run = node_run(list, name.as_deref(), &held).map(|i| runs[i]);
                    // A list of none of the runs (a prelude, a list behind, one
                    // of the layer's own) says which list of ours it is by name.
                    let named = match (run, &name) {
                        (None, Some(name)) => format!(", list {name:?}"),
                        _ => String::new(),
                    };
                    text.push_str(&format!(
                        "; a list stopped at command {done} of {} (op {}){named}",
                        p.BreadcrumbCount, history[done as usize].0
                    ));
                    // The k-th marker command is the k-th note.
                    let markers: Vec<(u32, String)> = run.map_or_else(Vec::new, |r| {
                        let notes = r.notes.lock().unwrap_or_else(|e| e.into_inner());
                        history
                            .iter()
                            .enumerate()
                            .filter(|(_, op)| **op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER)
                            .zip(notes.iter())
                            .map(|((at, _), (note, range))| {
                                let place = fault_va.zip(*range).map(|(va, r)| fault_in(va, r));
                                (at as u32, format!("{note}{}", place.unwrap_or_default()))
                            })
                            .collect()
                    });
                    if done > 0 {
                        text.push_str(&in_flight(history, &markers, done as usize));
                    } else if let Some(r) = run {
                        let pipelines = r.pipelines.lock().unwrap_or_else(|e| e.into_inner());
                        text.push_str(&format!(", its pipelines {pipelines:?}"));
                    }
                }
                plain = p.pNext;
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadcrumb_node_matched_by_pointer_then_by_name() {
        let at = std::ptr::without_provenance_mut::<std::ffi::c_void>;
        let runs = [at(0x1000), at(0x2000)];
        // The node's list pointer is one we hold.
        assert_eq!(node_run(Some(at(0x2000)), None, &runs), Some(1));
        // Another pointer for the same list: the name we gave it tells.
        let name = dred_list_name(at(0x1000));
        assert_eq!(node_run(Some(at(0x3000)), Some(&name), &runs), Some(0));
        // A list the node names, when its pointer is absent.
        assert_eq!(node_run(None, Some(&name), &runs), Some(0));
        // A list of ours of no run, or one with no name: none.
        let other = dred_list_name(at(0x3000));
        assert_eq!(node_run(Some(at(0x3000)), Some(&other), &runs), None);
        assert_eq!(node_run(None, None, &runs), None);
        assert_eq!(name, format!("larp list {:p}", at(0x1000)));
    }
}
