//! The title-derived data of the layer: the addresses of the title's
//! functions and globals, the bytes a hook compares before it writes, the
//! hashes of the title's shaders and executable. None of it is in git: the
//! repository holds stubs (`stub/`) with the same items and neutral values,
//! and a build with `LARP_TITLE_DATA` set to the folder of the real files
//! takes those instead (`build.rs`).
//!
//! A source file takes its data in place, by the data file's name (the
//! source's path with `/` as `-`): `larp_title::items!("apps-larp-src-mips");`
//! where items stood, `larp_title::expr!("...")` where an expression did.
//! With the stubs every hook that needs the data finds no build, no site or
//! no signature it knows, and stays off.

include!(concat!(env!("OUT_DIR"), "/macros.rs"));

/// Whether the real title data is built in (`LARP_TITLE_DATA` was set).
pub const PRESENT: bool = cfg!(larp_title_data);
