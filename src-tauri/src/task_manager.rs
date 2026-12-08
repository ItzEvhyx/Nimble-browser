use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskManagerTabEntry {
    pub id: u64,
    pub window_label: String,
    pub title: String,
    pub url: String,
    pub page_kind: String,
    pub is_active: bool,
    pub is_sleeping: bool,
    pub is_playing_audio: bool,
    pub can_end_process: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskManagerSnapshot {
    pub total_memory_bytes: u64,
    pub total_cpu_percent: f64,
    pub processes: Vec<TaskManagerProcessEntry>,
    pub tabs: Vec<TaskManagerTabEntry>,
}

#[derive(Default)]
pub struct CpuSampler {
    prev_total_ticks: Option<u64>,
    prev_proc_ticks: HashMap<u32, u64>,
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
fn read_proc_stat(pid: u32) -> Option<(u32, u64)> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = raw.rfind(')')?;
    let after = raw.get(rparen + 2..)?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // fields[0] = state, fields[1] = ppid, fields[11] = utime, fields[12] = stime
    let ppid = fields.get(1)?.parse::<u32>().ok()?;
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    Some((ppid, utime.saturating_add(stime)))
}

#[cfg(target_os = "linux")]
fn read_proc_rss_bytes(pid: u32) -> u64 {
    let Ok(raw) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            return kb.saturating_mul(1024);
        }
    }
    0
}

#[cfg(target_os = "linux")]
fn read_proc_role(pid: u32, main_pid: u32) -> (String, String) {
    if pid == main_pid {
        return ("browser".to_string(), "Nimble Browser (Main)".to_string());
    }
    let cmd = fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| String::from_utf8_lossy(&bytes).replace('\0', " "))
        .unwrap_or_default();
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
pub fn collect_process_entries(sampler: &mut CpuSampler) -> (Vec<TaskManagerProcessEntry>, u64, f64) {
    let main_pid = std::process::id();
    let total_ticks_now = read_total_system_cpu_ticks();
    let total_delta = match (sampler.prev_total_ticks, total_ticks_now) {
        (Some(prev), Some(now)) if now > prev => Some(now - prev),
        _ => None,
    };
    let num_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);

    // Single pass over /proc: capture (ppid, cpu_ticks) for every numeric PID once,
    // then BFS from main_pid to include direct children and nested WebKit/sandbox descendants.
    let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut ticks_by_pid: HashMap<u32, u64> = HashMap::new();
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
            if let Some((ppid, ticks)) = read_proc_stat(pid) {
                ticks_by_pid.insert(pid, ticks);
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
        let Some(&proc_ticks) = ticks_by_pid.get(&pid) else {
            continue;
        };
        next_proc_ticks.insert(pid, proc_ticks);
        let cpu_percent = match (sampler.prev_proc_ticks.get(&pid), total_delta) {
            (Some(&prev_p), Some(dt)) if proc_ticks >= prev_p => {
                (((proc_ticks - prev_p) as f64 / dt as f64) * 100.0 * num_cpus * 10.0).round() / 10.0
            }
            _ => 0.0,
        };
        let memory_bytes = read_proc_rss_bytes(pid);
        let (role, label) = read_proc_role(pid, main_pid);
        total_memory = total_memory.saturating_add(memory_bytes);
        total_cpu += cpu_percent;
        processes.push(TaskManagerProcessEntry {
            pid,
            role,
            label,
            memory_bytes,
            cpu_percent,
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

    (
        processes,
        total_memory,
        (total_cpu * 10.0).round() / 10.0,
    )
}

#[cfg(not(target_os = "linux"))]
pub fn collect_process_entries(_sampler: &mut CpuSampler) -> (Vec<TaskManagerProcessEntry>, u64, f64) {
    (Vec::new(), 0, 0.0)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn collects_current_process_memory_and_cpu() {
        let mut sampler = CpuSampler::default();
        let (procs, total_mem, _) = collect_process_entries(&mut sampler);
        assert!(!procs.is_empty());
        assert_eq!(procs[0].pid, std::process::id());
        assert_eq!(procs[0].role, "browser");
        assert!(total_mem > 0);
    }
}
