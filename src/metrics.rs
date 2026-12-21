use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MemoryMetrics {
    pub app_bytes: u64,
    pub webview_bytes: u64,
    pub total_bytes: u64,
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

    fn process_private_memory(handle: HANDLE) -> u64 {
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

    fn collect_descendant_pids(root_pid: u32) -> Vec<u32> {
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        if snap.is_invalid() {
            return Vec::new();
        }
        let _snap_guard = HandleGuard(snap);

        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                if entry.th32ProcessID != entry.th32ParentProcessID {
                    children
                        .entry(entry.th32ParentProcessID)
                        .or_default()
                        .push(entry.th32ProcessID);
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

        while let Some(pid) = queue.pop_front() {
            if let Some(kids) = children.get(&pid) {
                for &kid in kids {
                    if visited.insert(kid) {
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
        let app_bytes = process_private_memory(self_handle);
        let self_created = process_creation_time(self_handle);
        let my_pid = unsafe { GetCurrentProcessId() };
        let mut webview_bytes = 0u64;
        for pid in collect_descendant_pids(my_pid) {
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
                    webview_bytes = webview_bytes.saturating_add(process_private_memory(guard.0));
                }
            }
        }
        MemoryMetrics {
            app_bytes,
            webview_bytes,
            total_bytes: app_bytes.saturating_add(webview_bytes),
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

    pub fn sample_memory_metrics() -> MemoryMetrics {
        let my_pid = std::process::id();
        let app_bytes = std::fs::read_to_string("/proc/self/status")
            .map(|s| parse_proc_status(&s).1)
            .unwrap_or(0);

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        let mut webview_bytes = 0u64;
        visited.insert(my_pid);
        queue.push_back(my_pid);

        // Prefer targeted `/proc/<pid>/task/*/children` traversal so we never scan unrelated PIDs.
        while let Some(pid) = queue.pop_front() {
            if let Some(kids) = read_direct_children(pid) {
                for kid in kids {
                    if visited.insert(kid) {
                        if let Ok(raw) = std::fs::read_to_string(format!("/proc/{kid}/status")) {
                            webview_bytes = webview_bytes.saturating_add(parse_proc_status(&raw).1);
                        }
                        queue.push_back(kid);
                    }
                }
            }
        }

        MemoryMetrics {
            app_bytes,
            webview_bytes,
            total_bytes: app_bytes.saturating_add(webview_bytes),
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
    fn test_parse_proc_status() {
        let sample = "Name:\tcaelmark\nPPid:\t1234\nVmSize:\t200000 kB\nVmRSS:\t16384 kB\n";
        let (ppid, rss) = platform::parse_proc_status(sample);
        assert_eq!(ppid, Some(1234));
        assert_eq!(rss, 16384 * 1024);
    }
}
