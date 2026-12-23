//! Identify already-loaded graphics DLLs in the diagnostic process. The
//! selected compatibility profile cannot tell which DLLs Wine picked.
//! Use only VERSIONINFO from the live modules, never paths, binary scans,
//! registry settings or free-form vendor text. This is a hint, not a
//! reason to enable a workaround or accept a device.
//! Apple's Game Porting Toolkit 4 forwarders carry no VERSIONINFO resource,
//! so their report is "unknown". Do not weaken the rule to name them from
//! paths or binary contents; the D3D12 capability lines carry that evidence.

#[cfg(windows)]
pub(super) fn report() {
    println!(
        "D3D12: loaded libraries d3d12 {}, d3d12core {}, dxgi {}.",
        loaded(c"d3d12.dll"),
        loaded(c"d3d12core.dll"),
        loaded(c"dxgi.dll"),
    );
}

#[cfg(windows)]
fn loaded(name: &std::ffi::CStr) -> &'static str {
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            FindResourceA, GetModuleHandleExA, LoadResource, LockResource, SizeofResource,
        },
    };
    struct Reference(HMODULE);
    impl Drop for Reference {
        fn drop(&mut self) {
            // SAFETY: balance only the reference acquired by GetModuleHandleExA.
            unsafe { FreeLibrary(self.0) };
        }
    }

    let mut handle = std::ptr::null_mut();
    // SAFETY: a terminated name and an initialized output slot. Flags 0
    // take a reference without loading an absent module.
    if unsafe { GetModuleHandleExA(0, name.as_ptr().cast(), &mut handle) } == 0 {
        return "absent";
    }
    let module = Reference(handle);
    // SAFETY: MAKEINTRESOURCE(1) and RT_VERSION identify the version
    // resource. The reference keeps the module and its resource alive
    // until parsing finishes. The returned labels are static literals.
    unsafe {
        let info = FindResourceA(
            module.0,
            std::ptr::without_provenance(1),
            std::ptr::without_provenance(16),
        );
        if info.is_null() {
            // GPTK 4's forwarders have no VERSIONINFO resource; "unknown"
            // is the honest answer for them here.
            return "unknown";
        }
        let size = SizeofResource(module.0, info) as usize;
        if !(6..=512 * 1024).contains(&size) {
            return "unknown";
        }
        let blob = LoadResource(module.0, info);
        if blob.is_null() {
            return "unknown";
        }
        let data = LockResource(blob);
        if data.is_null() {
            return "unknown";
        }
        identity(std::slice::from_raw_parts(data.cast(), size)).unwrap_or("unknown")
    }
}

// A VERSIONINFO node has three words, a nul-terminated UTF-16 key,
// a DWORD-aligned value and aligned children. wLength is always in
// bytes. wValueLength counts words only for text nodes.
struct Node<'a> {
    key: String,
    value: &'a [u8],
    text: bool,
    children: &'a [u8],
}

fn wide(input: &[u8]) -> Option<String> {
    if !input.len().is_multiple_of(2) || input.len() > 1024 {
        return None;
    }
    char::decode_utf16(
        input
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]])),
    )
    .collect::<Result<_, _>>()
    .ok()
}

fn node<'a>(rest: &mut &'a [u8]) -> Option<Node<'a>> {
    let header = rest.get(..6)?;
    let word = |i| u16::from_le_bytes([header[i], header[i + 1]]) as usize;
    let len = word(0);
    let text = match word(4) {
        0 => false,
        1 => true,
        _ => return None,
    };
    let bytes = rest.get(..len)?;
    let key_end = 6 + bytes
        .get(6..)?
        .chunks_exact(2)
        .take(65)
        .position(|p| p == [0, 0])?
        * 2;
    let key = wide(&bytes[6..key_end])?;
    let start = (key_end + 2).next_multiple_of(4);
    let end = start + word(2) * if text { 2 } else { 1 };
    let value = bytes.get(start..end)?;
    let children = bytes.get(end.next_multiple_of(4)..).unwrap_or_default();
    *rest = rest.get(len.next_multiple_of(4)..).unwrap_or_default();
    Some(Node {
        key,
        text,
        value,
        children,
    })
}

fn identity(mut resource: &[u8]) -> Option<&'static str> {
    let mut root = node(&mut resource)?;
    if root.key != "VS_VERSION_INFO" || root.text {
        return None;
    }
    let mut found = None;
    let mut microsoft_company = false;
    while !root.children.is_empty() {
        let mut info = node(&mut root.children)?;
        if info.key != "StringFileInfo" {
            continue;
        }
        while !info.children.is_empty() {
            let mut table = node(&mut info.children)?;
            while !table.children.is_empty() {
                let item = node(&mut table.children)?;
                if !item.text
                    || !matches!(
                        item.key.as_str(),
                        "CompanyName" | "FileDescription" | "ProductName"
                    )
                {
                    continue;
                }
                let text = wide(item.value.strip_suffix(&[0, 0])?)?;
                if text.contains('\0') {
                    return None;
                }
                for word in text.split(|c: char| !c.is_alphanumeric()) {
                    let provider = match word.to_ascii_lowercase().as_str() {
                        "d3dmetal" => "D3DMetal",
                        "dxvk" => "DXVK",
                        "dxmt" => "DXMT",
                        "vkd3d" => "vkd3d",
                        "wine" => "Wine",
                        "apple" => "Apple",
                        // Wine 10 DXGI uses "Microsoft Corporation" for
                        // CompanyName and identifies Wine in both other fields.
                        "microsoft" if item.key == "CompanyName" => {
                            microsoft_company = true;
                            continue;
                        }
                        "microsoft" => "Microsoft",
                        _ => continue,
                    };
                    found = match (found, provider) {
                        (None, p) => Some(p),
                        (Some(p), q) if p == q => Some(p),
                        // Both company and product can identify the same stack.
                        (Some("Apple"), "D3DMetal") | (Some("D3DMetal"), "Apple") => {
                            Some("D3DMetal")
                        }
                        _ => return None,
                    };
                }
            }
        }
    }
    if microsoft_company {
        match found {
            None | Some("Microsoft") => Some("Microsoft"),
            Some("Wine") => Some("Wine"),
            _ => None,
        }
    } else {
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn record(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![0, 0];
        let n = if text { value.len() / 2 } else { value.len() };
        bytes.extend((n as u16).to_le_bytes());
        bytes.extend(u16::from(text).to_le_bytes());
        bytes.extend(utf16(key));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend(value);
        for child in children {
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            bytes.extend(child);
        }
        let len = bytes.len() as u16;
        bytes[..2].copy_from_slice(&len.to_le_bytes());
        bytes
    }

    fn resource(fields: &[(&str, &str)]) -> Vec<u8> {
        let strings = fields
            .iter()
            .map(|(key, value)| record(key, &utf16(value), true, &[]))
            .collect::<Vec<_>>();
        let table = record("040904b0", &[], true, &strings);
        let info = record("StringFileInfo", &[], true, &[table]);
        let vars = record(
            "VarFileInfo",
            &[],
            true,
            &[record("Translation", &[9, 4, 176, 4], false, &[])],
        );
        record("VS_VERSION_INFO", &[1; 52], false, &[vars, info])
    }

    #[test]
    fn only_product_or_vendor_words_reach_the_report() {
        for (text, label) in [
            ("vkd3d-proton (d3d12)", "vkd3d"),
            ("DXVK", "DXVK"),
            ("DXMT project", "DXMT"),
            ("Wine project", "Wine"),
            ("Microsoft® Windows®", "Microsoft"),
            ("Apple Inc.", "Apple"),
            ("Apple d3dmetal 3", "D3DMetal"),
        ] {
            let data = resource(&[("Comments", "Wine"), ("FileDescription", text)]);
            assert_eq!(identity(&data), Some(label));
        }
        assert_eq!(
            identity(&resource(&[
                ("CompanyName", "Apple"),
                ("ProductName", "D3DMetal")
            ])),
            Some("D3DMetal")
        );
        for value in [
            "MyWine",
            "DXVKPrivate",
            "vkd3d\0Wine",
            "Apple3D",
            "d3d12.dll",
            "無名",
        ] {
            assert_eq!(identity(&resource(&[("ProductName", value)])), None);
        }
        assert_eq!(
            identity(&resource(&[
                ("ProductName", "Wine"),
                ("CompanyName", "DXVK")
            ])),
            None
        );
        assert_eq!(identity(&resource(&[("Comments", "Wine")])), None);
    }

    #[test]
    fn wine_dxgi_can_use_the_windows_company_name() {
        let company = ("CompanyName", "Microsoft Corporation");
        assert_eq!(
            identity(&resource(&[
                company,
                ("ProductName", "Wine"),
                ("FileDescription", "Wine DXGI")
            ])),
            Some("Wine")
        );
        assert_eq!(identity(&resource(&[company])), Some("Microsoft"));
        assert_eq!(
            identity(&resource(&[company, ("ProductName", "DXMT")])),
            None
        );
    }

    #[test]
    fn truncated_or_corrupt_resources_cannot_publish_arbitrary_text() {
        let mut data = resource(&[("ProductName", "DXVK")]);
        for end in 0..data.len() {
            assert_eq!(identity(&data[..end]), None);
        }
        for i in 0..data.len() {
            let previous = data[i];
            for b in [0, 1, 255] {
                data[i] = b;
                assert!(matches!(identity(&data), None | Some("DXVK")));
            }
            data[i] = previous;
        }
        for len in [0, 1, 6, 74, u16::MAX] {
            data[..2].copy_from_slice(&len.to_le_bytes());
            assert_eq!(identity(&data), None);
        }
    }
}
