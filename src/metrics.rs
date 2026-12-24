use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MemoryMetrics {
    pub app_bytes: u64,
    pub webview_bytes: u64,
    pub total_bytes: u64,
    pub webview_processes: u32,
}

#[cfg(target_os = "windows")]
mod platform {
    use super::MemoryMetrics;
    use std::collections::{HashMap, HashSet, VecDeque};
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    fn process_creation_time(handle: HANDLE) -> Option<u64> {
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetProcessTimes(handle, &mut create, &mut exit, &mut kernel, &mut user) }
            .ok()
            .map(|()| filetime_to_u64(create))
    }

    /// Queries Private Working Set (`PROCESS_MEMORY_COUNTERS_EX2::PrivateWorkingSetSize`),
    /// matching Windows Task Manager's Memory column (physical private RAM, excluding shared
    /// DLLs and uncommitted virtual pools). Falls back to `PrivateUsage` on older Windows builds.
    fn process_private_working_set(handle: HANDLE) -> u64 {
        let cb2 = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let mut pmc2 = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: cb2,
            ..Default::default()
        };
        let ok2 = unsafe {
            K32GetProcessMemoryInfo(
                handle,
                (&mut pmc2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
                cb2,
            )
        };
        if ok2.as_bool() && pmc2.PrivateWorkingSetSize > 0 {
            return pmc2.PrivateWorkingSetSize as u64;
        }

        let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb,
            ..Default::default()
        };
        let ok = unsafe {
            K32GetProcessMemoryInfo(
                handle,
                (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                cb,
            )
        };
        if ok.as_bool() {
            if pmc.PrivateUsage > 0 {
                pmc.PrivateUsage as u64
            } else {
                pmc.WorkingSetSize as u64
            }
        } else {
            0
        }
    }

    fn is_webview2_exe_name(wide: &[u16]) -> bool {
        let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..len]).eq_ignore_ascii_case("msedgewebview2.exe")
    }

    fn collect_webview_descendant_pids(root_pid: u32) -> Vec<u32> {
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        if snap.is_invalid() {
            return Vec::new();
        }
        let _snap_guard = HandleGuard(snap);

        let mut children: HashMap<u32, Vec<(u32, bool)>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                if entry.th32ProcessID != entry.th32ParentProcessID {
                    let is_wv = is_webview2_exe_name(&entry.szExeFile);
                    children
                        .entry(entry.th32ParentProcessID)
                        .or_default()
                        .push((entry.th32ProcessID, is_wv));
                }
                if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                    break;
                }
            }
        }

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        let mut result = Vec::new();
        visited.insert(root_pid);
        queue.push_back(root_pid);

        // Only traverse and sum WebView2 child subtrees (`msedgewebview2.exe`) so unrelated
        // spawned apps (e.g. a second CaelMark window or external browser/PDF viewer) are excluded.
        while let Some(pid) = queue.pop_front() {
            if let Some(kids) = children.get(&pid) {
                for &(kid, is_wv) in kids {
                    if is_wv && visited.insert(kid) {
                        result.push(kid);
                        queue.push_back(kid);
                    }
                }
            }
        }
        result
    }

    pub fn sample_memory_metrics() -> MemoryMetrics {
        let self_handle = unsafe { GetCurrentProcess() };
        let app_bytes = process_private_working_set(self_handle);
        let self_created = process_creation_time(self_handle);
        let my_pid = unsafe { GetCurrentProcessId() };
        let mut webview_bytes = 0u64;
        let mut webview_processes = 0u32;
        for pid in collect_webview_descendant_pids(my_pid) {
            if let Ok(proc_handle) =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                if !proc_handle.is_invalid() {
                    let guard = HandleGuard(proc_handle);
                    // Guard against PID reuse: skip any process older than our host process.
                    if let (Some(host_t), Some(child_t)) =
                        (self_created, process_creation_time(guard.0))
                    {
                        if child_t < host_t {
                            continue;
                        }
                    }
                    let bytes = process_private_working_set(guard.0);
                    if bytes > 0 {
                        webview_bytes = webview_bytes.saturating_add(bytes);
                        webview_processes = webview_processes.saturating_add(1);
                    }
                }
            }
        }
        MemoryMetrics {
            app_bytes,
            webview_bytes,
            total_bytes: app_bytes.saturating_add(webview_bytes),
            webview_processes,
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::MemoryMetrics;
    use std::collections::{HashSet, VecDeque};

    pub(crate) fn parse_proc_status(raw: &str) -> (Option<u32>, u64) {
        let mut ppid = None;
        let mut rss_bytes = 0u64;
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("PPid:") {
                ppid = rest.trim().parse::<u32>().ok();
            } else if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        rss_bytes = kb.saturating_mul(1024);
                    }
                }
            }
        }
        (ppid, rss_bytes)
    }

    pub(crate) fn parse_smaps_rollup_pss(raw: &str) -> Option<u64> {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("Pss:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        return Some(kb.saturating_mul(1024));
                    }
                }
            }
        }
        None
    }

    fn read_pid_memory(pid: u32) -> u64 {
        if let Ok(rollup) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
            if let Some(pss) = parse_smaps_rollup_pss(&rollup) {
                if pss > 0 {
                    return pss;
                }
            }
        }
        std::fs::read_to_string(format!("/proc/{pid}/status"))
            .map(|s| parse_proc_status(&s).1)
            .unwrap_or(0)
    }

    fn read_direct_children(pid: u32) -> Option<Vec<u32>> {
        let task_dir = format!("/proc/{pid}/task");
        let entries = std::fs::read_dir(task_dir).ok()?;
        let mut kids = Vec::new();
        let mut saw_children_file = false;
        for entry in entries.flatten() {
            let children_path = entry.path().join("children");
            if let Ok(raw) = std::fs::read_to_string(children_path) {
                saw_children_file = true;
                for tok in raw.split_whitespace() {
                    if let Ok(child_pid) = tok.parse::<u32>() {
                        if child_pid != pid {
                            kids.push(child_pid);
                        }
                    }
                }
            }
        }
        saw_children_file.then_some(kids)
    }

    fn is_webkit_or_sandbox_comm(pid: u32) -> (bool, bool) {
        let Ok(raw) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
            return (false, false);
        };
        let name = raw.trim();
        let is_webkit = name.starts_with("WebKit");
        let traverse = is_webkit || name == "bwrap" || name == "xdg-dbus-proxy";
        (is_webkit, traverse)
    }

    pub fn sample_memory_metrics() -> MemoryMetrics {
        let my_pid = std::process::id();
        let app_bytes = read_pid_memory(my_pid);

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        let mut webview_bytes = 0u64;
        let mut webview_processes = 0u32;
        visited.insert(my_pid);
        queue.push_back(my_pid);

        // Prefer targeted `/proc/<pid>/task/*/children` traversal and filter to WebKit child
        // processes so external apps (xdg-open / second CaelMark windows) are never miscounted.
        while let Some(pid) = queue.pop_front() {
            if let Some(kids) = read_direct_children(pid) {
                for kid in kids {
                    if visited.insert(kid) {
                        let (is_webkit, traverse) = is_webkit_or_sandbox_comm(kid);
                        if is_webkit {
                            let bytes = read_pid_memory(kid);
                            if bytes > 0 {
                                webview_bytes = webview_bytes.saturating_add(bytes);
                                webview_processes = webview_processes.saturating_add(1);
                            }
                        }
                        if traverse {
                            queue.push_back(kid);
                        }
                    }
                }
            }
        }

        MemoryMetrics {
            app_bytes,
            webview_bytes,
            total_bytes: app_bytes.saturating_add(webview_bytes),
            webview_processes,
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform {
    use super::MemoryMetrics;

    pub fn sample_memory_metrics() -> MemoryMetrics {
        MemoryMetrics::default()
    }
}

pub fn sample_memory_metrics() -> MemoryMetrics {
    platform::sample_memory_metrics()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sample_memory_metrics_returns_nonzero_app_memory() {
        let m = sample_memory_metrics();
        assert!(m.app_bytes > 0, "expected nonzero host process memory");
        assert_eq!(m.total_bytes, m.app_bytes.saturating_add(m.webview_bytes));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_parse_proc_status_and_pss() {
        let sample = "Name:\tcaelmark\nPPid:\t1234\nVmSize:\t200000 kB\nVmRSS:\t16384 kB\n";
        let (ppid, rss) = platform::parse_proc_status(sample);
        assert_eq!(ppid, Some(1234));
        assert_eq!(rss, 16384 * 1024);

        let rollup = "Rss:               24000 kB\nPss:               12500 kB\n";
        assert_eq!(platform::parse_smaps_rollup_pss(rollup), Some(12500 * 1024));
    }
}
