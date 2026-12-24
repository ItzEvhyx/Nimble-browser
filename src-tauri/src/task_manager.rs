use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(target_os = "linux")]
use std::fs;
use std::sync::OnceLock;
use std::time::Instant;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskManagerProcessEntry {
    pub pid: u32,
    pub role: String,
    pub label: String,
    pub memory_bytes: u64,
    pub cpu_percent: f64,
    pub threads: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskManagerTabEntry {
    pub id: u64,
    pub window_label: String,
    pub title: String,
    pub url: String,
    pub page_kind: String,
    pub favicon_data_url: Option<String>,
    pub is_active: bool,
    pub is_sleeping: bool,
    pub is_playing_audio: bool,
    pub is_muted: bool,
    pub is_pinned: bool,
    pub can_end_process: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskManagerSnapshot {
    pub total_memory_bytes: u64,
    pub system_memory_bytes: u64,
    pub total_cpu_percent: f64,
    pub cpu_cores: u32,
    pub processes: Vec<TaskManagerProcessEntry>,
    pub tabs: Vec<TaskManagerTabEntry>,
}

#[derive(Default)]
pub struct CpuSampler {
    #[cfg(target_os = "linux")]
    prev_total_ticks: Option<u64>,
    #[cfg(target_os = "linux")]
    prev_proc_ticks: HashMap<u32, u64>,
    #[cfg(not(target_os = "linux"))]
    sys: Option<sysinfo::System>,
    last_sample: Option<Instant>,
}

#[cfg(target_os = "linux")]
fn read_total_system_cpu_ticks() -> Option<u64> {
    let raw = fs::read_to_string("/proc/stat").ok()?;
    let first_line = raw.lines().next()?;
    let rest = first_line.strip_prefix("cpu ")?;
    let sum: u64 = rest
        .split_whitespace()
        .filter_map(|part| part.parse::<u64>().ok())
        .sum();
    Some(sum)
}

#[cfg(target_os = "linux")]
pub fn read_system_total_memory_bytes() -> u64 {
    static TOTAL_MEM: OnceLock<u64> = OnceLock::new();
    *TOTAL_MEM.get_or_init(|| {
        let Ok(raw) = fs::read_to_string("/proc/meminfo") else {
            return 0;
        };
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                return kb.saturating_mul(1024);
            }
        }
        0
    })
}

#[cfg(not(target_os = "linux"))]
pub fn read_system_total_memory_bytes() -> u64 {
    static TOTAL_MEM: OnceLock<u64> = OnceLock::new();
    *TOTAL_MEM.get_or_init(|| {
        use sysinfo::{MemoryRefreshKind, RefreshKind, System};
        let sys = System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        );
        sys.total_memory()
    })
}

pub fn available_cpu_cores() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

#[cfg(target_os = "linux")]
fn read_proc_stat(pid: u32) -> Option<(u32, u64, u32)> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = raw.rfind(')')?;
    let after = raw.get(rparen + 2..)?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // fields[0] = state, fields[1] = ppid, fields[11] = utime, fields[12] = stime, fields[17] = num_threads
    let ppid = fields.get(1)?.parse::<u32>().ok()?;
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    let threads = fields
        .get(17)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(1);
    Some((ppid, utime.saturating_add(stime), threads))
}

#[cfg(target_os = "linux")]
fn proc_kib_bytes(raw: &str, field: &str) -> Option<u64> {
    let value = raw.lines().find_map(|line| line.strip_prefix(field))?;
    value
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

#[cfg(target_os = "linux")]
fn parse_drm_size_bytes(raw_value: &str) -> Option<u64> {
    let mut parts = raw_value.split_whitespace();
    let val = parts.next()?.parse::<u64>().ok()?;
    let mult = match parts.next() {
        Some("KiB") | Some("kB") => 1024u64,
        Some("MiB") | Some("MB") => 1024 * 1024,
        Some("GiB") | Some("GB") => 1024 * 1024 * 1024,
        _ => 1,
    };
    Some(val.saturating_mul(mult))
}

#[cfg(target_os = "linux")]
fn parse_drm_fdinfo_resident_sys_bytes(raw: &str) -> Option<(String, u64)> {
    let mut client_id: Option<&str> = None;
    let mut sys_bytes: u64 = 0;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("drm-client-id:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                client_id = Some(trimmed);
            }
        } else if let Some(rest) = line
            .strip_prefix("drm-resident-gtt:")
            .or_else(|| line.strip_prefix("drm-resident-system0:"))
            .or_else(|| line.strip_prefix("drm-resident-system:"))
            && let Some(bytes) = parse_drm_size_bytes(rest)
        {
            sys_bytes = sys_bytes.saturating_add(bytes);
        }
    }
    let cid = client_id?;
    (sys_bytes > 0).then(|| (cid.to_string(), sys_bytes))
}

#[cfg(target_os = "linux")]
fn read_proc_drm_sys_bytes(pid: u32) -> u64 {
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fdinfo")) else {
        return 0;
    };
    let mut seen_clients = HashSet::new();
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let Ok(raw) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Some((client_id, bytes)) = parse_drm_fdinfo_resident_sys_bytes(&raw)
            && seen_clients.insert(client_id)
        {
            total_bytes = total_bytes.saturating_add(bytes);
        }
    }
    total_bytes
}

#[cfg(target_os = "linux")]
fn read_proc_memory_bytes(pid: u32) -> u64 {
    // Match the Linux tab preview (`procname.c`) for CPU mappings (Pss avoids
    // double-counting shared WebKit/GTK/Mesa libraries), plus deduplicated resident
    // DRM system RAM (`drm-resident-gtt` on AMD/nouveau, `drm-resident-system0` on
    // Intel i915/Xe) which consumes real system RAM without appearing in `smaps_rollup`.
    let cpu_bytes = fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
        .ok()
        .and_then(|raw| proc_kib_bytes(&raw, "Pss:"))
        .or_else(|| {
            let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
            proc_kib_bytes(&status, "VmRSS:")
        })
        .unwrap_or(0);
    cpu_bytes.saturating_add(read_proc_drm_sys_bytes(pid))
}

#[cfg(target_os = "linux")]
fn read_proc_role(pid: u32, main_pid: u32) -> (String, String) {
    if pid == main_pid {
        return ("browser".to_string(), "Nimble Browser (Main)".to_string());
    }
    // A bwrap command line also contains the renderer it wraps.
    let exe = fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default();
    let cmd = exe.file_name().unwrap_or_default().to_string_lossy();
    if cmd.contains("WebKitNetworkProcess") {
        ("network".to_string(), "Network Process".to_string())
    } else if cmd.contains("WebKitGPUProcess") {
        ("gpu".to_string(), "GPU Process".to_string())
    } else if cmd.contains("WebKitWebProcess") {
        ("web".to_string(), "Web Content Process".to_string())
    } else if cmd.contains("bwrap") || cmd.contains("xdg-dbus-proxy") {
        ("sandbox".to_string(), "Sandbox Helper".to_string())
    } else {
        ("helper".to_string(), "Helper Process".to_string())
    }
}

#[cfg(target_os = "linux")]
pub fn collect_process_entries(
    sampler: &mut CpuSampler,
) -> (Vec<TaskManagerProcessEntry>, u64, f64) {
    let main_pid = std::process::id();
    let total_ticks_now = read_total_system_cpu_ticks();
    let total_delta = match (sampler.prev_total_ticks, total_ticks_now) {
        (Some(prev), Some(now)) if now > prev => Some(now - prev),
        _ => None,
    };
    let num_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);

    // Single pass over /proc: capture (ppid, cpu_ticks, threads) for every numeric PID once,
    // then BFS from main_pid to include direct children and nested WebKit/sandbox descendants.
    let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut stat_by_pid: HashMap<u32, (u64, u32)> = HashMap::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            if !name_str.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(pid) = name_str.parse::<u32>() else {
                continue;
            };
            if let Some((ppid, ticks, threads)) = read_proc_stat(pid) {
                stat_by_pid.insert(pid, (ticks, threads));
                children_by_ppid.entry(ppid).or_default().push(pid);
            }
        }
    }

    let mut pids = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(main_pid);
    visited.insert(main_pid);
    while let Some(pid) = queue.pop_front() {
        pids.push(pid);
        if let Some(kids) = children_by_ppid.get(&pid) {
            for &kid in kids {
                if visited.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
    }

    let mut next_proc_ticks = HashMap::with_capacity(pids.len());
    let mut processes = Vec::with_capacity(pids.len());
    let mut total_memory = 0u64;
    let mut total_cpu = 0.0f64;

    for pid in pids {
        let Some(&(proc_ticks, threads)) = stat_by_pid.get(&pid) else {
            continue;
        };
        next_proc_ticks.insert(pid, proc_ticks);
        let cpu_percent = match (sampler.prev_proc_ticks.get(&pid), total_delta) {
            (Some(&prev_p), Some(dt)) if proc_ticks >= prev_p => {
                (((proc_ticks - prev_p) as f64 / dt as f64) * 100.0 * num_cpus * 10.0).round()
                    / 10.0
            }
            _ => 0.0,
        };
        let memory_bytes = read_proc_memory_bytes(pid);
        let (role, label) = read_proc_role(pid, main_pid);
        total_memory = total_memory.saturating_add(memory_bytes);
        total_cpu += cpu_percent;
        processes.push(TaskManagerProcessEntry {
            pid,
            role,
            label,
            memory_bytes,
            cpu_percent,
            threads,
        });
    }

    sampler.prev_total_ticks = total_ticks_now;
    sampler.prev_proc_ticks = next_proc_ticks;
    sampler.last_sample = Some(Instant::now());

    processes.sort_by(|a, b| {
        (a.pid != main_pid)
            .cmp(&(b.pid != main_pid))
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
    });

    (processes, total_memory, (total_cpu * 10.0).round() / 10.0)
}

#[cfg(not(target_os = "linux"))]
pub fn collect_process_entries(
    sampler: &mut CpuSampler,
) -> (Vec<TaskManagerProcessEntry>, u64, f64) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    let main_pid = std::process::id();
    let sys = sampler.sys.get_or_insert_with(System::new);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory().with_cpu(),
    );

    let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, proc_) in sys.processes() {
        if let Some(parent) = proc_.parent() {
            children_by_ppid
                .entry(parent.as_u32())
                .or_default()
                .push(pid.as_u32());
        }
    }

    let mut pids = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(main_pid);
    visited.insert(main_pid);
    while let Some(pid) = queue.pop_front() {
        pids.push(pid);
        if let Some(kids) = children_by_ppid.get(&pid) {
            for &kid in kids {
                if visited.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
    }

    let mut processes = Vec::with_capacity(pids.len());
    let mut total_memory = 0u64;
    let mut total_cpu = 0.0f64;

    for pid in pids {
        let Some(proc_) = sys.process(Pid::from_u32(pid)) else {
            continue;
        };
        let memory_bytes = proc_.memory();
        let cpu_percent = (f64::from(proc_.cpu_usage()) * 10.0).round() / 10.0;
        let name = proc_.name().to_string_lossy().to_string();
        let (role, label) = if pid == main_pid {
            ("browser".to_string(), "Browser".to_string())
        } else if name.to_ascii_lowercase().contains("gpu") {
            ("gpu".to_string(), "GPU Process".to_string())
        } else if name.to_ascii_lowercase().contains("network") {
            ("network".to_string(), "Network Process".to_string())
        } else {
            ("web".to_string(), format!("Web Content ({name})"))
        };
        total_memory = total_memory.saturating_add(memory_bytes);
        total_cpu += cpu_percent;
        processes.push(TaskManagerProcessEntry {
            pid,
            role,
            label,
            memory_bytes,
            cpu_percent,
            threads: 1,
        });
    }

    sampler.last_sample = Some(Instant::now());
    processes.sort_by(|a, b| {
        (a.pid != main_pid)
            .cmp(&(b.pid != main_pid))
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
    });
    (processes, total_memory, (total_cpu * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn proportional_memory_excludes_swap_and_component_fields() {
        let raw = "Rss: 9216 kB\nPss_Anon: 128 kB\nSwapPss: 99 kB\nPss:  512 kB\n";
        assert_eq!(proc_kib_bytes(raw, "Pss:"), Some(512 * 1024));
        assert_eq!(proc_kib_bytes("Pss: 0 kB", "Pss:"), Some(0));
        assert_eq!(proc_kib_bytes("SwapPss: 9 kB", "Pss:"), None);
        assert_eq!(proc_kib_bytes("Pss: -1 kB", "Pss:"), None);
        assert_eq!(proc_kib_bytes("VmRSS: 12 kB", "VmRSS:"), Some(12288));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_drm_fdinfo_resident_sys_bytes_for_amd_and_intel() {
        let amd = "drm-driver:\tamdgpu\ndrm-client-id:\t50\ndrm-resident-gtt:\t357844 KiB\n";
        assert_eq!(
            parse_drm_fdinfo_resident_sys_bytes(amd),
            Some(("50".to_string(), 357_844 * 1024))
        );
        let intel = "drm-driver:\ti915\ndrm-client-id:\t592\ndrm-resident-system0:\t61484 KiB\n";
        assert_eq!(
            parse_drm_fdinfo_resident_sys_bytes(intel),
            Some(("592".to_string(), 61_484 * 1024))
        );
        let mib = "drm-client-id:\t12\ndrm-resident-gtt:\t42 MiB\n";
        assert_eq!(
            parse_drm_fdinfo_resident_sys_bytes(mib),
            Some(("12".to_string(), 42 * 1024 * 1024))
        );
        let zero = "drm-client-id:\t7\ndrm-resident-gtt:\t0\n";
        assert_eq!(parse_drm_fdinfo_resident_sys_bytes(zero), None);
    }

    #[test]
    fn collects_current_process_memory_and_cpu() {
        let mut sampler = CpuSampler::default();
        let (procs, total_mem, _) = collect_process_entries(&mut sampler);
        assert!(!procs.is_empty());
        assert_eq!(procs[0].pid, std::process::id());
        assert_eq!(procs[0].role, "browser");
        assert!(procs[0].threads >= 1);
        assert!(total_mem > 0);
        assert_eq!(total_mem, procs.iter().map(|p| p.memory_bytes).sum::<u64>());
        assert!(read_system_total_memory_bytes() > 0);
        assert!(available_cpu_cores() >= 1);
    }
}
