//! One GCD memory-pressure source for the Mac launcher. Service events on
//! the default queue even while the window is in the background. Only the
//! current level is shared with a playing guest.
use larp_core::apple_pressure::Level;

#[cfg(target_os = "macos")]
mod darwin {
    use super::*;
    use dispatch2::{
        _dispatch_source_type_memorypressure, DispatchObject, DispatchRetained, DispatchSource,
        dispatch_source_memorypressure_flags_t as Flags,
    };
    use std::{
        ffi::c_void,
        sync::{
            OnceLock,
            atomic::{AtomicU8, Ordering},
        },
    };

    static SOURCE: OnceLock<DispatchRetained<DispatchSource>> = OnceLock::new();
    static LEVEL: AtomicU8 = AtomicU8::new(Level::Normal as u8);

    extern "C" fn pressure(context: *mut c_void) {
        // SAFETY: the source is retained for the process lifetime. This
        // handler is the only caller of dispatch_source_get_data.
        let source = unsafe { &*context.cast::<DispatchSource>() };
        LEVEL.store(Level::from_dispatch(source.data()) as u8, Ordering::Relaxed);
    }

    pub(super) fn level() -> Level {
        SOURCE.get_or_init(|| {
            let mask = Flags::DISPATCH_MEMORYPRESSURE_NORMAL.0
                | Flags::DISPATCH_MEMORYPRESSURE_WARN.0
                | Flags::DISPATCH_MEMORYPRESSURE_CRITICAL.0;
            // SAFETY: public memory-pressure source with no handle and
            // only the three documented notification flags. Publish the
            // source as its own context before activation.
            let source = unsafe {
                let kind = (&raw const _dispatch_source_type_memorypressure).cast_mut();
                let source = DispatchSource::new(kind, 0, mask as usize, None);
                source.set_context(DispatchRetained::as_ptr(&source).as_ptr().cast());
                source
            };
            source.set_event_handler_f(pressure);
            source.activate();
            source
        });
        Level::decode(LEVEL.load(Ordering::Relaxed)).unwrap_or_default()
    }
}

pub(super) fn level() -> Level {
    #[cfg(target_os = "macos")]
    return darwin::level();
    #[cfg(not(target_os = "macos"))]
    Level::Normal
}

#[test]
fn registers_without_generating_memory_pressure() {
    let _ = level();
    let _ = level();
}
