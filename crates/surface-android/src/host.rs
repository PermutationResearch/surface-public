//! The computer the phones run on: how much memory is left for one more.

use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub free_mb: u64,
    pub total_mb: u64,
}

/// `windows_phones` is set when the emulator is a Windows program. Surface may
/// then run in Linux inside Windows, which sees only its own share.
pub fn memory(windows_phones: bool) -> Option<Memory> {
    if windows_phones && cfg!(unix) {
        let ask = "$o = Get-CimInstance Win32_OperatingSystem; \"MemTotal: $($o.TotalVisibleMemorySize) kB\"; \"MemAvailable: $($o.FreePhysicalMemory) kB\"";
        return meminfo(&run(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", ask],
        )?);
    }
    own()
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(windows)]
fn own() -> Option<Memory> {
    #[repr(C)]
    struct Status {
        length: u32,
        load: u32,
        total: u64,
        free: u64,
        others: [u64; 5],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut status = Status {
        length: std::mem::size_of::<Status>() as u32,
        load: 0,
        total: 0,
        free: 0,
        others: [0; 5],
    };
    // SAFETY: the layout is that of MEMORYSTATUSEX and `length` holds its size.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0).then_some(Memory {
        free_mb: status.free >> 20,
        total_mb: status.total >> 20,
    })
}

#[cfg(target_os = "macos")]
fn own() -> Option<Memory> {
    let total: u64 = run("/usr/sbin/sysctl", &["-n", "hw.memsize"])?
        .trim()
        .parse()
        .ok()?;
    Some(Memory {
        free_mb: vm_stat(&run("/usr/bin/vm_stat", &[])?)?,
        total_mb: total >> 20,
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn own() -> Option<Memory> {
    meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// Linux and Android both write `MemAvailable:   1234 kB`.
pub(crate) fn meminfo(text: &str) -> Option<Memory> {
    let mb = |name: &str| -> Option<u64> {
        let line = text
            .lines()
            .find_map(|line| line.trim().strip_prefix(name))?;
        let kb: u64 = line.split_whitespace().next()?.parse().ok()?;
        Some(kb / 1024)
    };
    Some(Memory {
        free_mb: mb("MemAvailable:")?,
        total_mb: mb("MemTotal:")?,
    })
}

/// A Mac keeps memory it can hand out at once in three lists.
#[cfg(any(test, target_os = "macos"))]
fn vm_stat(text: &str) -> Option<u64> {
    let page: u64 = text
        .split("page size of ")
        .nth(1)?
        .split(' ')
        .next()?
        .parse()
        .ok()?;
    let pages: u64 = text
        .lines()
        .filter(|line| {
            ["Pages free", "Pages inactive", "Pages speculative"]
                .iter()
                .any(|name| line.starts_with(name))
        })
        .filter_map(|line| {
            line.rsplit(' ')
                .next()?
                .trim_end_matches('.')
                .parse::<u64>()
                .ok()
        })
        .sum();
    Some((pages * page) >> 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_reports_its_memory() {
        let linux = "MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:    4096000 kB\n";
        assert_eq!(
            meminfo(linux),
            Some(Memory {
                free_mb: 4000,
                total_mb: 15625
            })
        );
        assert_eq!(meminfo("nothing"), None);
        let mac = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               64000.\nPages active:                            500000.\nPages inactive:                          128000.\nPages speculative:                        64000.\n";
        assert_eq!(vm_stat(mac), Some(4000));
        assert!(own().is_some_and(|memory| memory.total_mb >= memory.free_mb));
    }
}
