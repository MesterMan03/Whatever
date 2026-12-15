//! Coarse process and local video-memory readings, sampled outside the VM.
//! No heap walks, cross-process handles or adapter-wide estimates.
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub resident: Option<u64>,
    pub private: Option<u64>,
    pub local: Option<u64>,
    pub budget: Option<u64>,
}

#[derive(Default)]
pub(crate) struct MemorySampler {
    last: Option<f64>,
    data: Memory,
    #[cfg(all(windows, not(target_vendor = "uwp")))]
    adapter: Option<windows::Win32::Graphics::Dxgi::IDXGIAdapter3>,
}

impl MemorySampler {
    pub fn sample(&mut self, _device: &wgpu::Device) -> Memory {
        let now = super::now_ms();
        if self.last.is_none_or(|last| now - last >= 500.) {
            self.last = Some(now);
            self.data = Memory::default();
            #[cfg(all(windows, not(target_vendor = "uwp")))]
            self.windows(_device);
            #[cfg(target_os = "linux")]
            if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
                self.data.resident = status
                    .lines()
                    .find(|line| line.starts_with("VmRSS:"))
                    .and_then(|line| {
                        line.split_ascii_whitespace()
                            .nth(1)?
                            .parse::<u64>()
                            .ok()?
                            .checked_mul(1024)
                    });
            }
        }
        self.data
    }

    #[cfg(all(windows, not(target_vendor = "uwp")))]
    fn windows(&mut self, device: &wgpu::Device) {
        use windows::Win32::{
            Graphics::Dxgi::{
                CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
                IDXGIFactory4,
            },
            System::{
                ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
                Threading::GetCurrentProcess,
            },
        };
        // SAFETY: the caller owns this stack buffer for the full OS call. The
        // pseudo-handle denotes only this process and must not be closed.
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        if unsafe {
            K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), counters.cb)
        }
        .as_bool()
        {
            self.data.resident = Some(counters.WorkingSetSize as u64);
            self.data.private = Some(counters.PrivateUsage as u64);
        }
        // SAFETY: borrow the device only to copy its LUID, then retain a
        // separately reference-counted DXGI adapter for read-only queries.
        unsafe {
            if self.adapter.is_none() {
                let luid = device.as_hal::<wgpu::hal::api::Dx12, _, _>(|d| {
                    d.map(|d| d.raw_device().GetAdapterLuid())
                });
                self.adapter = luid.and_then(|id| {
                    CreateDXGIFactory1::<IDXGIFactory4>()
                        .ok()?
                        .EnumAdapterByLuid(id)
                        .ok()
                });
            }
            if let Some(adapter) = &self.adapter {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                if adapter
                    .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                    .is_ok()
                {
                    self.data.local = Some(info.CurrentUsage);
                    self.data.budget = Some(info.Budget);
                }
            }
        }
    }
}
