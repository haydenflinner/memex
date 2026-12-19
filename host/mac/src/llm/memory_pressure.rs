//! macOS OS memory-pressure hook for unloading the ~18 GB Metal sidecar.
//!
//! Uses `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` (`WARN | CRITICAL`) directly from
//! libSystem via `libc` so `host/mac/Cargo.toml` needs no new dependencies.

// r[impl host.native.llm-memory-pressure]
/// OS memory-pressure severity reported by Grand Central Dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressureLevel {
    Normal,
    Warn,
    Critical,
}

impl PressureLevel {
    pub const FLAG_NORMAL: usize = 0x01;
    pub const FLAG_WARN: usize = 0x02;
    pub const FLAG_CRITICAL: usize = 0x04;

    pub fn from_dispatch_flags(flags: usize) -> Self {
        if flags & Self::FLAG_CRITICAL != 0 {
            Self::Critical
        } else if flags & Self::FLAG_WARN != 0 {
            Self::Warn
        } else {
            Self::Normal
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warn => "warn",
            Self::Critical => "critical",
        }
    }
}

/// Pure eviction policy: immediately unload the large Metal sidecar on OS
/// `WARN` or `CRITICAL` pressure so Memex never stalls or OOMs.
pub fn should_evict(level: PressureLevel) -> bool {
    matches!(level, PressureLevel::Warn | PressureLevel::Critical)
}

#[cfg(target_os = "macos")]
mod darwin {
    use super::{PressureLevel, should_evict};
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    type DispatchQueueT = *mut c_void;
    type DispatchSourceT = *mut c_void;
    type DispatchSourceTypeT = *const c_void;
    type DispatchFunctionT = extern "C" fn(*mut c_void);

    const DISPATCH_QUEUE_PRIORITY_DEFAULT: isize = 0;

    unsafe extern "C" {
        static _dispatch_source_type_memorypressure: u8;
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> DispatchQueueT;
        fn dispatch_source_create(
            source_type: DispatchSourceTypeT,
            handle: usize,
            mask: usize,
            queue: DispatchQueueT,
        ) -> DispatchSourceT;
        fn dispatch_source_get_data(source: DispatchSourceT) -> usize;
        fn dispatch_source_set_event_handler_f(source: DispatchSourceT, handler: DispatchFunctionT);
        fn dispatch_set_context(object: *mut c_void, context: *mut c_void);
        fn dispatch_resume(object: *mut c_void);
    }

    type EvictCallback = Box<dyn Fn(PressureLevel) + Send + Sync + 'static>;

    static CALLBACK: OnceLock<Mutex<Option<EvictCallback>>> = OnceLock::new();
    static SOURCE_ADDR: OnceLock<usize> = OnceLock::new();

    extern "C" fn on_memory_pressure(ctx: *mut c_void) {
        let source = ctx as DispatchSourceT;
        let flags = unsafe { dispatch_source_get_data(source) };
        let level = PressureLevel::from_dispatch_flags(flags);
        if !should_evict(level) {
            return;
        }
        if let Some(slot) = CALLBACK.get() {
            if let Ok(guard) = slot.lock() {
                if let Some(cb) = guard.as_ref() {
                    cb(level);
                }
            }
        }
    }

    /// Install the global GCD memory-pressure observer once, updating the
    /// eviction callback if called again.
    pub fn install<F>(on_evict: F)
    where
        F: Fn(PressureLevel) + Send + Sync + 'static,
    {
        let slot = CALLBACK.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(Box::new(on_evict));
        }
        SOURCE_ADDR.get_or_init(|| unsafe {
            let queue = dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT, 0);
            let source_type = (&_dispatch_source_type_memorypressure as *const u8).cast::<c_void>();
            let mask = PressureLevel::FLAG_WARN | PressureLevel::FLAG_CRITICAL;
            let source = dispatch_source_create(source_type, 0, mask, queue);
            if source.is_null() {
                return 0;
            }
            dispatch_set_context(source, source);
            dispatch_source_set_event_handler_f(source, on_memory_pressure);
            dispatch_resume(source);
            source as usize
        });
    }
}

#[cfg(target_os = "macos")]
pub use darwin::install;

#[cfg(not(target_os = "macos"))]
pub fn install<F>(_on_evict: F)
where
    F: Fn(PressureLevel) + Send + Sync + 'static,
{
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify host.native.llm-memory-pressure]
    #[test]
    fn memory_pressure_evicts_on_warn_and_critical_only() {
        assert_eq!(
            PressureLevel::from_dispatch_flags(PressureLevel::FLAG_NORMAL),
            PressureLevel::Normal
        );
        assert_eq!(
            PressureLevel::from_dispatch_flags(PressureLevel::FLAG_WARN),
            PressureLevel::Warn
        );
        assert_eq!(
            PressureLevel::from_dispatch_flags(PressureLevel::FLAG_CRITICAL),
            PressureLevel::Critical
        );
        assert_eq!(
            PressureLevel::from_dispatch_flags(
                PressureLevel::FLAG_WARN | PressureLevel::FLAG_CRITICAL
            ),
            PressureLevel::Critical
        );
        assert!(!should_evict(PressureLevel::Normal));
        assert!(should_evict(PressureLevel::Warn));
        assert!(should_evict(PressureLevel::Critical));
    }
}
