//! Current process only. Missing counters stay unavailable instead of
//! appearing as zero. No system-wide enumeration or performance service.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Counters {
    pub cpu_ns: Option<u64>,
    pub resident: Option<u64>,
    pub peak: Option<u64>,
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub resources: Option<u64>,
}

#[cfg(target_os = "linux")]
mod platform {
    use super::Counters;
    use std::{fs::File, io::Read};

    pub const RESOURCE: &str = "Threads";
    fn read(name: &str) -> String {
        let mut text = String::new();
        if let Ok(f) = File::open(name) {
            let _ = f.take(16384).read_to_string(&mut text);
        }
        text
    }
    fn field(text: &str, name: &str) -> Option<u64> {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if name != k {
                return None;
            }
            let mut words = v.split_ascii_whitespace();
            let n = words.next()?.parse::<u64>().ok()?;
            match words.next() {
                Some("kB") => n.checked_mul(1024),
                None => Some(n),
                _ => None,
            }
        })
    }
    fn cpu_time() -> Option<u64> {
        let mut value = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime initializes only the supplied timespec.
        let code = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut value) };
        if code != 0 {
            return None;
        }
        u64::try_from(value.tv_sec)
            .ok()?
            .checked_mul(1_000_000_000)?
            .checked_add(u64::try_from(value.tv_nsec).ok()?)
    }
    pub fn sample() -> Counters {
        let status = read("/proc/self/status");
        let io = read("/proc/self/io");
        Counters {
            cpu_ns: cpu_time(),
            resident: field(&status, "VmRSS"),
            peak: field(&status, "VmHWM"),
            read: field(&io, "rchar"),
            written: field(&io, "wchar"),
            resources: field(&status, "Threads"),
        }
    }
    #[cfg(test)]
    mod tests {
        use super::field;
        #[test]
        fn proc_units_are_explicit_and_overflow_is_rejected() {
            let sample =
                "VmRSS: 1234 kB\nThreads:\t7\nVmHWM: 18446744073709551615 kB\nOther: 12 MB";
            assert_eq!(field(sample, "VmRSS"), Some(1234 * 1024));
            assert_eq!(field(sample, "Threads"), Some(7));
            assert_eq!(field(sample, "VmHWM"), None);
            assert_eq!(field(sample, "Other"), None);
            assert_eq!(field(sample, "Unknown"), None);
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::Counters;
    use std::ffi::c_void;

    pub const RESOURCE: &str = "Handles";
    type Handle = *mut c_void;
    #[derive(Default, Clone, Copy)]
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.high) << 32) | u64::from(self.low)
        }
    }
    // PROCESS_MEMORY_COUNTERS consists of two DWORDs followed by eight
    // pointer-width SIZE_T values. This is the base version, without PrivateUsage.
    #[derive(Default)]
    #[repr(C)]
    struct Memory {
        cb: u32,
        faults: u32,
        peak: usize,
        resident: usize,
        peak_paged: usize,
        paged: usize,
        peak_nonpaged: usize,
        nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[derive(Default)]
    #[repr(C)]
    struct Io {
        reads: u64,
        writes: u64,
        other: u64,
        bytes_read: u64,
        bytes_written: u64,
        other_bytes: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn GetProcessTimes(
            handle: Handle,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn K32GetProcessMemoryInfo(handle: Handle, values: *mut Memory, size: u32) -> i32;
        fn GetProcessIoCounters(handle: Handle, values: *mut Io) -> i32;
        fn GetProcessHandleCount(handle: Handle, count: *mut u32) -> i32;
    }
    pub fn sample() -> Counters {
        let [mut created, mut exited, mut kernel, mut user] = [FileTime::default(); 4];
        let mut io = Io::default();
        let size = std::mem::size_of::<Memory>() as u32;
        let mut memory = Memory {
            cb: size,
            ..Default::default()
        };
        let mut handles = 0;
        let mut sample = Counters::default();
        // SAFETY: this pseudo-handle always names this process and must not
        // be closed. All writable pointers are distinct, correctly sized
        // stack objects with the Win32 layout. Check BOOL before each read.
        unsafe {
            let handle = GetCurrentProcess();
            if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0 {
                sample.cpu_ns = kernel
                    .ticks()
                    .checked_add(user.ticks())
                    .and_then(|t| t.checked_mul(100));
            }
            if K32GetProcessMemoryInfo(handle, &mut memory, size) != 0 {
                sample.resident = Some(memory.resident as u64);
                sample.peak = Some(memory.peak as u64);
            }
            if GetProcessIoCounters(handle, &mut io) != 0 {
                sample.read = Some(io.bytes_read);
                sample.written = Some(io.bytes_written);
            }
            if GetProcessHandleCount(handle, &mut handles) != 0 {
                sample.resources = Some(u64::from(handles));
            }
        }
        sample
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform {
    pub const RESOURCE: &str = "Resources";
    pub fn sample() -> super::Counters {
        Default::default()
    }
}
pub(super) use platform::{RESOURCE, sample};
