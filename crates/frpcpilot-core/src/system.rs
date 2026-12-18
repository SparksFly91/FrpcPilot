use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Networks, RefreshKind, System};

use crate::models::SystemDetails;

pub fn details() -> SystemDetails {
    let networks = Networks::new_with_refreshed_list();
    let mut ips = networks
        .values()
        .flat_map(|network| network.ip_networks())
        .filter_map(|network| match network.addr {
            std::net::IpAddr::V4(ip)
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() =>
            {
                Some(ip)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    ips.sort_unstable();
    ips.dedup();
    SystemDetails {
        hostname: System::host_name().unwrap_or_default(),
        os: System::long_os_version()
            .or_else(System::name)
            .unwrap_or_default(),
        arch: System::cpu_arch(),
        ips: ips.into_iter().map(|ip| ip.to_string()).collect(),
    }
}

/// 系统资源占用（CPU / 内存百分比）。
///
/// 通过后台线程定时刷新并缓存，命令调用时直接读取缓存值，
/// 避免每次请求都阻塞等待 CPU 采样间隔。
#[derive(Clone, Default)]
pub struct SystemStats {
    cpu: Arc<AtomicU32>,
    memory: Arc<AtomicU32>,
}

impl SystemStats {
    /// 启动后台刷新线程（每秒刷新一次 CPU / 内存占用）
    pub fn start(&self) {
        let cpu = self.cpu.clone();
        let memory = self.memory.clone();

        thread::spawn(move || {
            // 仅刷新 CPU 使用率与内存，避免枚举进程导致首次采样过慢
            #[cfg(windows)]
            let mut native_cpu = WindowsCpuTimes::read();
            #[cfg(windows)]
            let use_sysinfo = native_cpu.is_none();
            #[cfg(not(windows))]
            let use_sysinfo = true;
            let refresh =
                RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
            let mut sys = System::new_with_specifics(if use_sysinfo {
                refresh.with_cpu(CpuRefreshKind::nothing().with_cpu_usage())
            } else {
                refresh
            });
            // 首次刷新后间隔一小段时间再采样，保证 CPU 使用率准确
            thread::sleep(Duration::from_millis(500));

            loop {
                if use_sysinfo {
                    sys.refresh_cpu_usage();
                    cpu.store(
                        sys.global_cpu_usage().round().clamp(0., 100.) as u32,
                        Ordering::Relaxed,
                    );
                }
                #[cfg(windows)]
                if !use_sysinfo
                    && let Some(sample) = WindowsCpuTimes::read()
                    && let Some(previous) = native_cpu.replace(sample)
                    && let Some(usage) = sample.usage_since(previous)
                {
                    cpu.store(usage, Ordering::Relaxed);
                }
                sys.refresh_memory();

                memory.store(
                    usage_percent(sys.used_memory(), sys.total_memory()),
                    Ordering::Relaxed,
                );

                thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// 读取当前缓存的占用百分比
    pub fn snapshot(&self) -> (u32, u32) {
        (
            self.cpu.load(Ordering::Relaxed),
            self.memory.load(Ordering::Relaxed),
        )
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct WindowsCpuTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

#[cfg(windows)]
impl WindowsCpuTimes {
    fn read() -> Option<Self> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetActiveProcessorCount, GetSystemTimes};

        // GetSystemTimes covers only the caller's processor group on large systems.
        if unsafe { GetActiveProcessorCount(u16::MAX) } > 64 {
            return None;
        }
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // These pointers refer to writable FILETIME values for the duration of the call.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let ticks =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Some(Self {
            idle: ticks(idle),
            kernel: ticks(kernel),
            user: ticks(user),
        })
    }

    fn usage_since(self, previous: Self) -> Option<u32> {
        let idle = self.idle.checked_sub(previous.idle)?;
        let kernel = self.kernel.checked_sub(previous.kernel)?;
        let user = self.user.checked_sub(previous.user)?;
        let total = kernel.checked_add(user)?;
        // Windows includes idle ticks in the kernel counter.
        let busy = total.checked_sub(idle)?;
        (total != 0).then(|| usage_percent(busy, total))
    }
}

/// 计算百分比（0 - 100）
fn usage_percent(used: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    ((used as f64 / total as f64) * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_cpu_usage_excludes_idle_kernel_time() {
        let previous = WindowsCpuTimes {
            idle: 50,
            kernel: 75,
            user: 25,
        };
        let current = WindowsCpuTimes {
            idle: 130,
            kernel: 165,
            user: 35,
        };
        assert_eq!(current.usage_since(previous), Some(20));
        assert_eq!(previous.usage_since(previous), None);
    }

    #[test]
    fn snapshot_returns_real_percentages() {
        let stats = SystemStats::default();
        stats.start();
        // 首次采样依赖 sysinfo 初始化与 500ms CPU 采样间隔，轮询等待而非固定睡眠。
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (mut cpu, mut memory) = stats.snapshot();
        while memory == 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
            (cpu, memory) = stats.snapshot();
        }
        println!("real cpu = {cpu}%, memory = {memory}%");
        assert!(cpu <= 100, "cpu out of range: {cpu}");
        assert!(memory <= 100, "memory out of range: {memory}");
        assert!(memory > 0, "memory should be greater than 0");
    }
}
