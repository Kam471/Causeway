use object::LittleEndian as LE;
use object::Object;
use object::pe::{self, ImageNtHeaders64};
use object::read::pe::{
    ExportTarget, ImageNtHeaders, ImageOptionalHeader, Import, ImportTable, ImportThunkList,
    PeFile64,
};

use crate::layout::{self, dir};
use crate::{MACHINE_AMD64, PeError};

/// Everything we need to know about a PE32+ image, extracted in one pass.
#[derive(Debug, Clone)]
pub struct ImageInfo {
    pub machine: u16,
    /// `IMAGE_FILE_HEADER::Characteristics`.
    pub characteristics: u16,
    pub timestamp: u32,
    pub subsystem: u16,
    /// `IMAGE_OPTIONAL_HEADER64::DllCharacteristics`.
    pub dll_characteristics: u16,
    pub image_base: u64,
    pub size_of_image: u32,
    pub entry_rva: u32,
    pub stack_reserve: u64,
    pub stack_commit: u64,
    pub sections: Vec<SectionInfo>,
    pub imports: Vec<ImportModule>,
    pub delay_imports: Vec<ImportModule>,
    pub exports: Vec<ExportInfo>,
    pub tls: Option<TlsInfo>,
    pub has_relocations: bool,
    pub has_exception_table: bool,
    pub has_load_config: bool,
    pub codeview: Option<CodeViewInfo>,
}

#[derive(Debug, Clone)]
pub struct SectionInfo {
    pub name: String,
    pub rva: u32,
    pub virtual_size: u32,
    pub file_offset: u32,
    pub file_size: u32,
    pub characteristics: u32,
}

/// One imported DLL and the functions taken from it.
#[derive(Debug, Clone)]
pub struct ImportModule {
    /// DLL name exactly as written in the image (case preserved).
    pub dll: String,
    pub entries: Vec<ImportEntry>,
}

#[derive(Debug, Clone)]
pub struct ImportEntry {
    pub symbol: ImportSymbol,
    /// RVA of the 8-byte IAT slot the loader must fill in.
    pub iat_slot_rva: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportSymbol {
    Name { hint: u16, name: String },
    Ordinal(u16),
}

impl std::fmt::Display for ImportSymbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportSymbol::Name { name, .. } => f.write_str(name),
            ImportSymbol::Ordinal(o) => write!(f, "#{o}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportInfo {
    pub name: Option<String>,
    pub ordinal: u16,
    /// `None` for forwarded exports.
    pub rva: Option<u32>,
    /// `"dll.name"` or `"dll.#ordinal"` for forwarded exports.
    pub forward: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TlsInfo {
    /// RVA of `IMAGE_TLS_DIRECTORY64`.
    pub directory_rva: u32,
    /// VA (at the preferred base) of the callback array, 0 if none.
    pub callbacks_va: u64,
    /// Callback RVAs, in call order.
    pub callback_rvas: Vec<u32>,
}

/// CodeView (RSDS) record: identifies the exact build that produced an image.
#[derive(Debug, Clone)]
pub struct CodeViewInfo {
    pub pdb_path: String,
    pub guid: [u8; 16],
    pub age: u32,
}

impl CodeViewInfo {
    /// The key symbol servers use: GUID (Windows byte order) + age.
    pub fn symbol_key(&self) -> String {
        let g = &self.guid;
        let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
        let d2 = u16::from_le_bytes([g[4], g[5]]);
        let d3 = u16::from_le_bytes([g[6], g[7]]);
        let mut s = format!("{d1:08X}{d2:04X}{d3:04X}");
        for b in &g[8..] {
            s.push_str(&format!("{b:02X}"));
        }
        s.push_str(&format!("{:X}", self.age));
        s
    }
}

/// Upper bound on TLS callbacks we are willing to walk (defends against garbage).
const MAX_TLS_CALLBACKS: usize = 1024;

impl ImageInfo {
    /// Parses a complete PE32+ x86-64 image from its file bytes.
    pub fn parse(data: &[u8]) -> Result<Self, PeError> {
        let kind = object::FileKind::parse(data)?;
        if kind != object::FileKind::Pe64 {
            return Err(PeError::Unsupported(format!(
                "expected PE32+, found {kind:?}"
            )));
        }
        let file = PeFile64::parse(data)?;
        let nt = file.nt_headers();
        let fh = nt.file_header();
        let opt = nt.optional_header();

        let machine = fh.machine.get(LE).0;
        if machine != MACHINE_AMD64 {
            return Err(PeError::Unsupported(format!(
                "machine 0x{machine:04x} is not AMD64"
            )));
        }

        let sections: Vec<SectionInfo> = file
            .section_table()
            .iter()
            .map(|s| SectionInfo {
                name: String::from_utf8_lossy(s.raw_name()).into_owned(),
                rva: s.virtual_address.get(LE),
                virtual_size: s.virtual_size.get(LE),
                file_offset: s.pointer_to_raw_data.get(LE),
                file_size: s.size_of_raw_data.get(LE),
                characteristics: s.characteristics.get(LE).0,
            })
            .collect();

        let dir_present = |index: usize| {
            file.data_directory(index)
                .is_some_and(|d| d.virtual_address.get(LE) != 0 && d.size.get(LE) != 0)
        };

        let imports = match file.import_table()? {
            Some(table) => parse_imports(&table, opt.size_of_image())?,
            None => Vec::new(),
        };
        let delay_imports = parse_delay_imports(&file, opt.size_of_image())?;
        let exports = parse_exports(&file)?;
        let tls = parse_tls(&file, &sections, data, opt.image_base())?;
        let codeview = file.pdb_info()?.map(|cv| CodeViewInfo {
            pdb_path: String::from_utf8_lossy(cv.path()).into_owned(),
            guid: cv.guid(),
            age: cv.age(),
        });

        Ok(ImageInfo {
            machine,
            characteristics: fh.characteristics.get(LE).0,
            timestamp: fh.time_date_stamp.get(LE),
            subsystem: opt.subsystem().0,
            dll_characteristics: opt.dll_characteristics().0,
            image_base: opt.image_base(),
            size_of_image: opt.size_of_image(),
            entry_rva: opt.address_of_entry_point(),
            stack_reserve: opt.size_of_stack_reserve(),
            stack_commit: opt.size_of_stack_commit(),
            sections,
            imports,
            delay_imports,
            exports,
            tls,
            has_relocations: dir_present(dir::BASERELOC)
                && !has_flag(
                    fh.characteristics.get(LE).0,
                    layout::file_flags::RELOCS_STRIPPED,
                ),
            has_exception_table: dir_present(dir::EXCEPTION),
            has_load_config: dir_present(dir::LOAD_CONFIG),
            codeview,
        })
    }

    pub fn is_dll(&self) -> bool {
        has_flag(self.characteristics, layout::file_flags::DLL)
    }

    /// Maps an RVA to an offset in the file, if it is backed by file data.
    pub fn rva_to_file_offset(&self, rva: u32) -> Option<u32> {
        file_range(&self.sections, rva).map(|(offset, _)| offset)
    }

    pub fn import_count(&self) -> usize {
        self.imports.iter().map(|m| m.entries.len()).sum()
    }

    pub fn subsystem_name(&self) -> &'static str {
        use layout::subsystem::*;
        match self.subsystem {
            WINDOWS_GUI => "windows-gui",
            WINDOWS_CUI => "windows-cui",
            XBOX => "xbox",
            XBOX_CODE_CATALOG => "xbox-code-catalog",
            _ => "other",
        }
    }
}

/// The file offset of `rva` and how many bytes of its section's file data
/// follow it, if `rva` is backed by file data.
fn file_range(sections: &[SectionInfo], rva: u32) -> Option<(u32, u32)> {
    sections.iter().find_map(|s| {
        let delta = rva.checked_sub(s.rva)?;
        // Raw data may be padded past the virtual size; that padding is
        // not part of the section in memory.
        let backed = match s.virtual_size {
            0 => s.file_size,
            vs => vs.min(s.file_size),
        };
        // Header values are untrusted: an offset near 4 GiB overflows.
        (delta < backed).then(|| Some((s.file_offset.checked_add(delta)?, backed - delta)))?
    })
}

/// The file data at `rva` to the end of its section, mapped as
/// [`ImageInfo::rva_to_file_offset`] maps it.
fn data_at<'a>(sections: &[SectionInfo], data: &'a [u8], rva: u32) -> Option<&'a [u8]> {
    let (offset, len) = file_range(sections, rva)?;
    let start = usize::try_from(offset).ok()?;
    data.get(start..start.checked_add(usize::try_from(len).ok()?)?)
}

fn has_flag(value: u16, flag: u16) -> bool {
    value & flag != 0
}

fn utf8(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn convert_import(import: Import<'_>) -> ImportSymbol {
    match import {
        Import::Ordinal(o) => ImportSymbol::Ordinal(o),
        Import::Name(hint, name) => ImportSymbol::Name {
            hint,
            name: utf8(name),
        },
    }
}

fn parse_imports(
    table: &ImportTable<'_>,
    size_of_image: u32,
) -> Result<Vec<ImportModule>, PeError> {
    let mut modules = Vec::new();
    let mut descriptors = table.descriptors()?;
    while let Some(desc) = descriptors.next()? {
        let iat_rva = desc.first_thunk.get(LE);
        // Prefer the unbound name table; fall back to the IAT for old linkers.
        let int_rva = match desc.original_first_thunk.get(LE) {
            0 => iat_rva,
            rva => rva,
        };
        modules.push(ImportModule {
            dll: utf8(table.name(desc.name.get(LE))?),
            entries: entries(table.thunks(int_rva)?, iat_rva, size_of_image, |t| {
                table.import::<ImageNtHeaders64>(t)
            })?,
        });
    }
    Ok(modules)
}

fn parse_delay_imports(
    file: &PeFile64<'_>,
    size_of_image: u32,
) -> Result<Vec<ImportModule>, PeError> {
    let Some(table) = file.delay_load_import_table()? else {
        return Ok(Vec::new());
    };
    let mut modules = Vec::new();
    let mut descriptors = table.descriptors()?;
    while let Some(desc) = descriptors.next()? {
        modules.push(ImportModule {
            dll: utf8(table.name(desc.dll_name_rva.get(LE))?),
            entries: entries(
                table.thunks(desc.import_name_table_rva.get(LE))?,
                desc.import_address_table_rva.get(LE),
                size_of_image,
                |t| table.import::<ImageNtHeaders64>(t),
            )?,
        });
    }
    Ok(modules)
}

/// Pairs each name-table entry with its IAT slot. The IAT RVA is not checked
/// by `object`, so every slot is checked to lie inside the image here.
fn entries<'data>(
    mut thunks: ImportThunkList<'data>,
    iat_rva: u32,
    size_of_image: u32,
    import: impl Fn(pe::ImageThunkData64) -> object::read::Result<Import<'data>>,
) -> Result<Vec<ImportEntry>, PeError> {
    let mut entries = Vec::new();
    while let Some(thunk) = thunks.next::<ImageNtHeaders64>()? {
        let iat_slot_rva = u32::try_from(entries.len() * 8)
            .ok()
            .and_then(|offset| iat_rva.checked_add(offset))
            .filter(|&rva| rva.checked_add(8).is_some_and(|end| end <= size_of_image))
            .ok_or_else(|| {
                PeError::Malformed(format!("IAT at {iat_rva:#x} runs outside the image"))
            })?;
        entries.push(ImportEntry {
            symbol: convert_import(import(thunk)?),
            iat_slot_rva,
        });
    }
    Ok(entries)
}

fn parse_exports(file: &PeFile64<'_>) -> Result<Vec<ExportInfo>, PeError> {
    let Some(table) = file.export_table()? else {
        return Ok(Vec::new());
    };
    Ok(table
        .exports()?
        .into_iter()
        // An address of 0 marks an unused slot in the address table (a gap
        // in the ordinals), not an export at the image base.
        .filter(|e| !matches!(e.target, ExportTarget::Address(0)))
        .map(|e| {
            let (rva, forward) = match e.target {
                ExportTarget::Address(rva) => (Some(rva), None),
                ExportTarget::ForwardByName(d, n) => {
                    (None, Some(format!("{}.{}", utf8(d), utf8(n))))
                }
                ExportTarget::ForwardByOrdinal(d, o) => {
                    (None, Some(format!("{}.#{}", utf8(d), o.0)))
                }
            };
            ExportInfo {
                name: e.name.map(utf8),
                ordinal: e.ordinal.0,
                rva,
                forward,
            }
        })
        .collect())
}

fn parse_tls(
    file: &PeFile64<'_>,
    sections: &[SectionInfo],
    data: &[u8],
    image_base: u64,
) -> Result<Option<TlsInfo>, PeError> {
    let Some(dd) = file.data_directory(pe::IMAGE_DIRECTORY_ENTRY_TLS) else {
        return Ok(None);
    };
    let directory_rva = dd.virtual_address.get(LE);
    if directory_rva == 0 {
        return Ok(None);
    }
    // The section table as this crate maps it (a zero VirtualSize falls back
    // to SizeOfRawData), not `object`'s `pe_data_at`, which maps nothing of
    // such a section.
    let tls = data_at(sections, data, directory_rva)
        .ok_or_else(|| PeError::Malformed("TLS directory outside of sections".into()))?;
    let callbacks_va = layout::read_u64(tls, layout::TLS64_ADDRESS_OF_CALLBACKS)
        .ok_or_else(|| PeError::Malformed("truncated TLS directory".into()))?;

    let mut callback_rvas = Vec::new();
    if callbacks_va != 0 {
        let array_rva = va_to_rva(callbacks_va, image_base)?;
        let array = data_at(sections, data, array_rva)
            .ok_or_else(|| PeError::Malformed("TLS callback array outside of sections".into()))?;
        for slot in array.as_chunks::<8>().0.iter().take(MAX_TLS_CALLBACKS) {
            let va = u64::from_le_bytes(*slot);
            if va == 0 {
                break;
            }
            callback_rvas.push(va_to_rva(va, image_base)?);
        }
    }
    Ok(Some(TlsInfo {
        directory_rva,
        callbacks_va,
        callback_rvas,
    }))
}

fn va_to_rva(va: u64, image_base: u64) -> Result<u32, PeError> {
    va.checked_sub(image_base)
        .and_then(|rva| u32::try_from(rva).ok())
        .ok_or_else(|| PeError::Malformed(format!("VA 0x{va:x} is outside the image")))
}

#[cfg(test)]
mod tests {
    use super::{SectionInfo, data_at, file_range};
    use crate::{PeError, layout};

    fn u16_at(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn u32_at(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn u64_at(bytes: &mut [u8], at: usize, value: u64) {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    /// A hand-built PE32+ image with one section, a TLS callback and
    /// non-empty relocation, exception and load-config directories. It
    /// carries no title content and parses on both host platforms.
    fn synthetic_pe() -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..2].copy_from_slice(b"MZ");
        let pe = 0x80usize;
        u32_at(&mut b, layout::DOS_E_LFANEW, pe as u32);
        b[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let coff = pe + 4;
        u16_at(&mut b, coff, crate::MACHINE_AMD64);
        u16_at(&mut b, coff + 2, 1); // NumberOfSections
        u32_at(&mut b, coff + 4, 0x1234_5678);
        u16_at(&mut b, coff + 16, 240); // SizeOfOptionalHeader
        u16_at(&mut b, coff + 18, 0x0022); // executable | large address aware
        let opt = coff + 20;
        u16_at(&mut b, opt, 0x20b); // PE32+
        u32_at(&mut b, opt + 16, 0x1060); // AddressOfEntryPoint
        u64_at(&mut b, opt + 24, 0x1_4000_0000); // ImageBase
        u32_at(&mut b, opt + 32, 0x1000); // SectionAlignment
        u32_at(&mut b, opt + 36, 0x200); // FileAlignment
        u32_at(&mut b, opt + 56, 0x2000); // SizeOfImage
        u32_at(&mut b, opt + 60, 0x200); // SizeOfHeaders
        u16_at(&mut b, opt + 68, 3); // Windows CUI
        u16_at(&mut b, opt + 70, 0x8160); // dynamic base, NX, high entropy, CFG
        u64_at(&mut b, opt + 72, 0x100000);
        u64_at(&mut b, opt + 80, 0x1000);
        u32_at(&mut b, opt + 108, 16);
        let dirs = opt + 112;
        // Index 0 export, 1 import, 3 exception, 5 base relocations,
        // 9 TLS and 10 load config.
        for (index, (rva, size)) in [
            (0usize, (0u32, 0u32)),
            (layout::dir::IMPORT, (0, 0)),
            (layout::dir::EXCEPTION, (0x1180, 8)),
            (layout::dir::BASERELOC, (0x11a0, 8)),
            (9usize, (0x1100, 40)),
            (layout::dir::LOAD_CONFIG, (0x11c0, 8)),
        ] {
            u32_at(&mut b, dirs + index * 8, rva);
            u32_at(&mut b, dirs + index * 8 + 4, size);
        }
        let section = opt + 240;
        b[section..section + 8].copy_from_slice(b".text\0\0\0");
        u32_at(&mut b, section + 8, 0x200); // VirtualSize
        u32_at(&mut b, section + 12, 0x1000); // VirtualAddress
        u32_at(&mut b, section + 16, 0x200); // SizeOfRawData
        u32_at(&mut b, section + 20, 0x200); // PointerToRawData
        u32_at(&mut b, section + 36, 0x6000_0020); // code | execute | read
        let file_at = |rva: u32| 0x200 + (rva - 0x1000) as usize;
        // TLS directory: callbacks at VA image_base + 0x1140 -> RVA 0x1140.
        let tls = file_at(0x1100);
        u64_at(
            &mut b,
            tls + layout::TLS64_ADDRESS_OF_CALLBACKS,
            0x1_4000_1140,
        );
        let callbacks = file_at(0x1140);
        u64_at(&mut b, callbacks, 0x1_4000_1060);
        u64_at(&mut b, callbacks + 8, 0);
        b
    }

    #[test]
    fn a_synthetic_pe_decodes_headers_sections_flags_and_tls() {
        let info = super::ImageInfo::parse(&synthetic_pe()).unwrap();
        assert_eq!(info.machine, crate::MACHINE_AMD64);
        assert_eq!(info.timestamp, 0x1234_5678);
        assert_eq!(info.subsystem, 3);
        assert_eq!(info.subsystem_name(), "windows-cui");
        assert_eq!(info.image_base, 0x1_4000_0000);
        assert_eq!(info.entry_rva, 0x1060);
        assert_eq!(info.size_of_image, 0x2000);
        assert_eq!(info.stack_reserve, 0x100000);
        assert_eq!(info.stack_commit, 0x1000);
        assert_eq!(info.sections.len(), 1);
        assert_eq!(info.sections[0].name, ".text");
        assert_eq!(info.sections[0].rva, 0x1000);
        assert_eq!(info.sections[0].file_offset, 0x200);
        assert_eq!(info.rva_to_file_offset(0x1000), Some(0x200));
        assert_eq!(info.rva_to_file_offset(0x11ff), Some(0x3ff));
        assert_eq!(info.rva_to_file_offset(0x1200), None);
        assert!(
            info.imports.is_empty() && info.delay_imports.is_empty() && info.exports.is_empty()
        );
        assert!(info.has_relocations && info.has_exception_table && info.has_load_config);
        let tls = info.tls.as_ref().expect("TLS directory");
        assert_eq!(tls.directory_rva, 0x1100);
        assert_eq!(tls.callbacks_va, 0x1_4000_1140);
        assert_eq!(tls.callback_rvas, vec![0x1060]);
        assert!(!info.is_dll());
        let mut wrong = synthetic_pe();
        u16_at(&mut wrong, 0x84, 0xaa64);
        assert!(matches!(
            super::ImageInfo::parse(&wrong),
            Err(PeError::Unsupported(_))
        ));
        let short = synthetic_pe();
        assert!(matches!(
            super::ImageInfo::parse(&short[..0x100]),
            Err(PeError::Malformed(_))
        ));
    }

    fn section(rva: u32, virtual_size: u32, file_offset: u32, file_size: u32) -> SectionInfo {
        SectionInfo {
            name: ".tls".into(),
            rva,
            virtual_size,
            file_offset,
            file_size,
            characteristics: 0,
        }
    }

    /// Both TLS lookups share this mapping: a section with VirtualSize 0 is
    /// mapped over its SizeOfRawData, as `rva_to_file_offset` maps it.
    #[test]
    fn a_zero_virtual_size_section_maps_over_its_raw_data() {
        let sections = [section(0x1000, 0, 0x200, 0x400)];
        assert_eq!(file_range(&sections, 0x1000), Some((0x200, 0x400)));
        assert_eq!(file_range(&sections, 0x13FF), Some((0x5FF, 1)));
        assert_eq!(file_range(&sections, 0x1400), None);
        let data = [0u8; 0x600];
        assert_eq!(data_at(&sections, &data, 0x1000).map(<[u8]>::len), Some(0x400));
        assert_eq!(data_at(&sections, &data, 0x1200).map(<[u8]>::len), Some(0x200));
    }

    #[test]
    fn a_nonzero_virtual_size_caps_at_the_smaller_of_it_and_the_raw_size() {
        let sections = [section(0x2000, 0x100, 0x400, 0x300)];
        assert_eq!(file_range(&sections, 0x2000), Some((0x400, 0x100)));
        assert_eq!(file_range(&sections, 0x2100), None);
        let small = [section(0x3000, 0x400, 0x600, 0x200)];
        assert_eq!(file_range(&small, 0x31FF), Some((0x7FF, 1)));
        assert_eq!(file_range(&small, 0x3200), None);
    }
}
