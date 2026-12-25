//! Whether the machine runs short of memory.

/// The machine is short of memory with less than this free, in bytes. **Proposed.**
const LEAST_FREE: u64 = 512 * 1024 * 1024;

/// Whether the machine runs short of memory, as far as the system says.
pub fn is_low() -> bool {
    free().is_some_and(|free| free < LEAST_FREE)
}

/// The bytes of the machine's memory nothing uses.
#[cfg(windows)]
#[allow(unsafe_code)]
fn free() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: it writes the one struct it is given, whose length is set.
    let read = unsafe { GlobalMemoryStatusEx(&mut status) };
    (read != 0).then_some(status.ullAvailPhys)
}

#[cfg(target_os = "linux")]
fn free() -> Option<u64> {
    let all = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = all
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kilobytes: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// Elsewhere the system is not asked.
#[cfg(not(any(windows, target_os = "linux")))]
fn free() -> Option<u64> {
    None
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    #[test]
    fn the_system_says_how_much_memory_is_free() {
        assert!(super::free().unwrap() > 0);
    }
}
