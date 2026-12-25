//! Real OS memory telemetry (Working Set + available physical RAM).
//! Never fabricates or hardcodes RAM measurements on unsupported platforms.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemorySnapshot {
    pub working_set_mb: f32,
    #[cfg_attr(not(feature = "local-whisper"), allow(dead_code))]
    pub available_ram_mb: u32,
    pub total_ram_mb: u32,
}

#[cfg(target_os = "windows")]
const BYTES_PER_MIB: f64 = 1024.0 * 1024.0;
/// Minimum headroom kept free for Windows + target foreground app.
#[cfg_attr(not(feature = "local-whisper"), allow(dead_code))]
pub const RAM_SAFETY_HEADROOM_MB: u32 = 128;

#[cfg(target_os = "windows")]
pub fn current_snapshot() -> Option<MemorySnapshot> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) == 0 {
            return None;
        }

        let mut status: MEMORYSTATUSEX = zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0 {
            return None;
        }

        let working_set_mb = (pmc.WorkingSetSize as f64 / BYTES_PER_MIB) as f32;
        let available_ram_mb = (status.ullAvailPhys as f64 / BYTES_PER_MIB) as u32;
        let total_ram_mb = (status.ullTotalPhys as f64 / BYTES_PER_MIB) as u32;

        Some(MemorySnapshot {
            working_set_mb,
            available_ram_mb,
            total_ram_mb,
        })
    }
}

#[cfg(not(target_os = "windows"))]
pub fn current_snapshot() -> Option<MemorySnapshot> {
    None
}

pub fn format_ram_readout(snapshot: Option<MemorySnapshot>, budget_mb: u32) -> String {
    match snapshot {
        Some(mem) => format!("RAM {:.1} / {} MB", mem.working_set_mb, budget_mb),
        None => format!("RAM n/a (limit {} MB)", budget_mb),
    }
}

#[cfg_attr(not(feature = "local-whisper"), allow(dead_code))]
pub fn check_model_ram_guard(
    model_id: &str,
    est_peak_ram_mb: u32,
    budget_mb: u32,
    snapshot: Option<MemorySnapshot>,
) -> Result<(), String> {
    if est_peak_ram_mb > budget_mb {
        return Err(format!(
            "Model '{model_id}' needs ~{est_peak_ram_mb} MB peak RAM, above the {budget_mb} MB ceiling."
        ));
    }
    if let Some(mem) = snapshot {
        let required_free = est_peak_ram_mb.saturating_add(RAM_SAFETY_HEADROOM_MB);
        if mem.available_ram_mb < required_free {
            return Err(format!(
                "Insufficient free RAM for '{model_id}': {} MB free, need >= {} MB (includes {} MB OS headroom). Close apps or switch to BYOK Cloud mode.",
                mem.available_ram_mb, required_free, RAM_SAFETY_HEADROOM_MB
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_guard_blocks_model_above_budget() {
        let err = check_model_ram_guard("huge-model", 220, 150, None).unwrap_err();
        assert!(err.contains("220 MB"));
        assert!(err.contains("150 MB"));
    }

    #[test]
    fn ram_guard_blocks_low_available_physical_ram() {
        let snap = MemorySnapshot {
            working_set_mb: 24.5,
            available_ram_mb: 200,
            total_ram_mb: 4096,
        };
        let err = check_model_ram_guard("ggml-base.en-q5_1", 142, 150, Some(snap)).unwrap_err();
        assert!(err.contains("200 MB free"));
        assert!(err.contains("BYOK Cloud"));
    }

    #[test]
    fn ram_guard_allows_when_headroom_sufficient() {
        let snap = MemorySnapshot {
            working_set_mb: 22.0,
            available_ram_mb: 900,
            total_ram_mb: 4096,
        };
        assert!(check_model_ram_guard("ggml-tiny.en-q5_1", 110, 150, Some(snap)).is_ok());
    }

    #[test]
    fn format_ram_readout_never_invents_numbers() {
        assert_eq!(format_ram_readout(None, 150), "RAM n/a (limit 150 MB)");
        let snap = MemorySnapshot {
            working_set_mb: 21.34,
            available_ram_mb: 1024,
            total_ram_mb: 4096,
        };
        assert_eq!(format_ram_readout(Some(snap), 150), "RAM 21.3 / 150 MB");
    }
}
