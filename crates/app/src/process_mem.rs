//! Process RSS / peak working set and CPU time for SLA memory/idle assertions.

/// Tracks peak RSS delta from a baseline (plan §3.2 load peak < 1.5×).
#[derive(Debug, Clone)]
pub struct RssPeakTracker {
    baseline: u64,
    peak: u64,
}

impl RssPeakTracker {
    pub fn start() -> Option<Self> {
        let baseline = current_rss_bytes()?;
        Some(Self {
            baseline,
            peak: baseline,
        })
    }

    /// Sample current RSS; updates internal peak.
    pub fn sample(&mut self) {
        if let Some(rss) = current_rss_bytes() {
            self.peak = self.peak.max(rss);
        }
    }

    /// RSS delta from baseline to the highest sample (or OS peak counter when higher).
    pub fn peak_delta(&self) -> u64 {
        let sampled = self.peak.saturating_sub(self.baseline);
        if let Some(hw_peak) = peak_rss_bytes() {
            hw_peak.saturating_sub(self.baseline).max(sampled)
        } else {
            sampled
        }
    }

    pub fn baseline(&self) -> u64 {
        self.baseline
    }
}

pub fn current_rss_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        windows_working_set()
    }
    #[cfg(target_os = "linux")]
    {
        linux_vm_rss()
    }
    #[cfg(target_os = "macos")]
    {
        macos_rss()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub fn peak_rss_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        windows_peak_working_set()
    }
    #[cfg(target_os = "linux")]
    {
        linux_vm_hwm()
    }
    #[cfg(target_os = "macos")]
    {
        macos_rss()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Total process CPU time (user + kernel) in nanoseconds, for idle SLA sampling.
pub fn process_cpu_time_ns() -> Option<u64> {
    #[cfg(windows)]
    {
        windows_cpu_time_ns()
    }
    #[cfg(target_os = "linux")]
    {
        linux_process_cpu_time_ns()
    }
    #[cfg(target_os = "macos")]
    {
        macos_process_cpu_time_ns()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

#[cfg(windows)]
fn windows_cpu_time_ns() -> Option<u64> {
    #[repr(C)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcessTimes(
            process: *mut core::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    unsafe {
        let mut creation = FileTime {
            dw_low_date_time: 0,
            dw_high_date_time: 0,
        };
        let mut exit = FileTime {
            dw_low_date_time: 0,
            dw_high_date_time: 0,
        };
        let mut kernel = FileTime {
            dw_low_date_time: 0,
            dw_high_date_time: 0,
        };
        let mut user = FileTime {
            dw_low_date_time: 0,
            dw_high_date_time: 0,
        };
        let current_process = (-1isize) as *mut core::ffi::c_void;
        if GetProcessTimes(
            current_process,
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        ) == 0
        {
            return None;
        }
        let to_100ns = |ft: FileTime| -> u64 {
            ((ft.dw_high_date_time as u64) << 32) | ft.dw_low_date_time as u64
        };
        Some(to_100ns(kernel).saturating_add(to_100ns(user)))
    }
}

#[cfg(target_os = "linux")]
fn linux_process_cpu_time_ns() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/stat").ok()?;
    let tail = text.rsplit(')').next()?.trim();
    let fields: Vec<&str> = tail.split_whitespace().collect();
    if fields.len() < 15 {
        return None;
    }
    let utime: u64 = fields[11].parse().ok()?;
    let stime: u64 = fields[12].parse().ok()?;
    let clk_tck = 1_000_000_000u64 / 100;
    Some((utime.saturating_add(stime)).saturating_mul(clk_tck))
}

#[cfg(target_os = "macos")]
fn macos_process_cpu_time_ns() -> Option<u64> {
    #[repr(C)]
    struct RUsage {
        ru_utime: [u64; 2],
        ru_stime: [u64; 2],
        _rest: [i64; 14],
    }
    extern "C" {
        fn getrusage(who: i32, usage: *mut RUsage) -> i32;
    }
    const RUSAGE_SELF: i32 = 0;
    unsafe {
        let mut ru: RUsage = std::mem::zeroed();
        if getrusage(RUSAGE_SELF, &mut ru) != 0 {
            return None;
        }
        let user_ns = ru.ru_utime[0]
            .saturating_mul(1_000_000_000)
            .saturating_add(ru.ru_utime[1]);
        let sys_ns = ru.ru_stime[0]
            .saturating_mul(1_000_000_000)
            .saturating_add(ru.ru_stime[1]);
        Some(user_ns.saturating_add(sys_ns))
    }
}

#[cfg(windows)]
fn windows_working_set() -> Option<u64> {
    windows_counters().map(|c| c.working_set)
}

#[cfg(windows)]
fn windows_peak_working_set() -> Option<u64> {
    windows_counters().map(|c| c.peak_working_set)
}

#[cfg(windows)]
struct WinCounters {
    working_set: u64,
    peak_working_set: u64,
}

#[cfg(windows)]
fn windows_counters() -> Option<WinCounters> {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    unsafe {
        let mut pmc = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let current_process = (-1isize) as *mut core::ffi::c_void;
        let ok = GetProcessMemoryInfo(current_process, &mut pmc, pmc.cb);
        if ok == 0 {
            return None;
        }
        Some(WinCounters {
            working_set: pmc.working_set_size as u64,
            peak_working_set: pmc.peak_working_set_size as u64,
        })
    }
}

#[cfg(target_os = "linux")]
fn linux_vm_rss() -> Option<u64> {
    linux_status_kb("VmRSS:")
}

#[cfg(target_os = "linux")]
fn linux_vm_hwm() -> Option<u64> {
    linux_status_kb("VmHWM:")
}

#[cfg(target_os = "linux")]
fn linux_status_kb(key: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn macos_rss() -> Option<u64> {
    #[repr(C)]
    struct RUsage {
        ru_utime: [u64; 2],
        ru_stime: [u64; 2],
        ru_maxrss: i64,
        _rest: [i64; 14],
    }
    extern "C" {
        fn getrusage(who: i32, usage: *mut RUsage) -> i32;
    }
    const RUSAGE_SELF: i32 = 0;
    unsafe {
        let mut ru: RUsage = std::mem::zeroed();
        if getrusage(RUSAGE_SELF, &mut ru) != 0 {
            return None;
        }
        Some((ru.ru_maxrss as u64).saturating_mul(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_peak_tracker_samples_without_panic() {
        if let Some(mut tracker) = RssPeakTracker::start() {
            tracker.sample();
            let _ = tracker.peak_delta();
            let _ = tracker.baseline();
        }
    }

    #[test]
    fn current_rss_bytes_on_supported_platforms() {
        if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            assert!(
                current_rss_bytes().is_some(),
                "RSS measurement required on supported SLA platforms"
            );
        }
    }
}
