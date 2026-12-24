use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct PipeMessage {
    path: Option<String>,
}

pub fn encode_open_message(path: Option<&Path>) -> Vec<u8> {
    let msg = PipeMessage {
        path: path.map(|p| p.to_string_lossy().into_owned()),
    };
    serde_json::to_vec(&msg).unwrap_or_else(|_| b"{}".to_vec())
}

pub fn decode_open_message(bytes: &[u8]) -> Option<Option<PathBuf>> {
    let msg: PipeMessage = serde_json::from_slice(bytes).ok()?;
    Some(msg.path.filter(|s| !s.is_empty()).map(PathBuf::from))
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{decode_open_message, encode_open_message, MAX_MESSAGE_BYTES};
    use crate::util::to_wide_null;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_ALL, HANDLE, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::{
        AddAccessAllowedAce, EqualSid, GetLengthSid, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, SetSecurityDescriptorDacl, TokenUser, ACE_REVISION, ACL,
        PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, TOKEN_QUERY,
        TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES,
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING, PIPE_ACCESS_INBOUND, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, WaitNamedPipeW,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
        PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, ResetEvent,
        WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    const ACL_REVISION: u32 = 2;
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    pub struct HandleGuard(pub HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    pub struct OwnerSecurityAttributes {
        sd: Box<SECURITY_DESCRIPTOR>,
        _acl_buf: Vec<u64>,
        _token_buf: Vec<u64>,
    }

    impl OwnerSecurityAttributes {
        pub fn create() -> Option<Self> {
            unsafe {
                let mut token_raw = HANDLE::default();
                if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token_raw).is_err() {
                    return None;
                }
                let token_guard = HandleGuard(token_raw);

                let mut needed = 0u32;
                let _ = GetTokenInformation(token_guard.0, TokenUser, None, 0, &mut needed);
                if needed == 0 {
                    return None;
                }
                let u64_len = (needed as usize).div_ceil(std::mem::size_of::<u64>());
                let mut token_buf = vec![0u64; u64_len];
                if GetTokenInformation(
                    token_guard.0,
                    TokenUser,
                    Some(token_buf.as_mut_ptr() as *mut c_void),
                    needed,
                    &mut needed,
                )
                .is_err()
                {
                    return None;
                }

                let token_user = &*(token_buf.as_ptr() as *const TOKEN_USER);
                let sid = token_user.User.Sid;
                let sid_len = GetLengthSid(sid) as usize;
                // ACL header (8) + ACCESS_ALLOWED_ACE header (~8) + SID bytes + margin.
                let acl_bytes = 32 + sid_len;
                let acl_u64_len = acl_bytes.div_ceil(std::mem::size_of::<u64>());
                let mut acl_buf = vec![0u64; acl_u64_len];
                let acl_ptr = acl_buf.as_mut_ptr() as *mut ACL;
                if InitializeAcl(
                    acl_ptr,
                    (acl_u64_len * 8) as u32,
                    ACE_REVISION(ACL_REVISION),
                )
                .is_err()
                {
                    return None;
                }
                if AddAccessAllowedAce(acl_ptr, ACE_REVISION(ACL_REVISION), GENERIC_ALL.0, sid)
                    .is_err()
                {
                    return None;
                }

                let mut sd = Box::<SECURITY_DESCRIPTOR>::default();
                let psd =
                    PSECURITY_DESCRIPTOR((&mut *sd as *mut SECURITY_DESCRIPTOR) as *mut c_void);
                if InitializeSecurityDescriptor(psd, SECURITY_DESCRIPTOR_REVISION).is_err() {
                    return None;
                }
                if SetSecurityDescriptorDacl(psd, true, Some(acl_ptr), false).is_err() {
                    return None;
                }

                Some(Self {
                    sd,
                    _acl_buf: acl_buf,
                    _token_buf: token_buf,
                })
            }
        }

        pub fn as_security_attributes(&mut self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: (&mut *self.sd as *mut SECURITY_DESCRIPTOR) as *mut c_void,
                bInheritHandle: false.into(),
            }
        }
    }

    fn process_user_token_buf(process: HANDLE) -> Option<Vec<u64>> {
        unsafe {
            let mut token_raw = HANDLE::default();
            if OpenProcessToken(process, TOKEN_QUERY, &mut token_raw).is_err() {
                return None;
            }
            let token_guard = HandleGuard(token_raw);
            let mut needed = 0u32;
            let _ = GetTokenInformation(token_guard.0, TokenUser, None, 0, &mut needed);
            if needed == 0 {
                return None;
            }
            let u64_len = (needed as usize).div_ceil(std::mem::size_of::<u64>());
            let mut token_buf = vec![0u64; u64_len];
            if GetTokenInformation(
                token_guard.0,
                TokenUser,
                Some(token_buf.as_mut_ptr() as *mut c_void),
                needed,
                &mut needed,
            )
            .is_err()
            {
                return None;
            }
            Some(token_buf)
        }
    }

    fn current_user_sid_tag() -> Option<String> {
        let token_buf = process_user_token_buf(unsafe { GetCurrentProcess() })?;
        unsafe {
            let token_user = &*(token_buf.as_ptr() as *const TOKEN_USER);
            let sid = token_user.User.Sid;
            let sid_len = GetLengthSid(sid) as usize;
            if sid_len == 0 || sid.0.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(sid.0 as *const u8, sid_len);
            let mut hex = String::with_capacity(sid_len * 2);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            Some(hex)
        }
    }

    fn verify_pipe_server_same_user(pipe_handle: HANDLE) -> bool {
        unsafe {
            let mut server_pid = 0u32;
            if GetNamedPipeServerProcessId(pipe_handle, &mut server_pid).is_err() || server_pid == 0
            {
                return false;
            }
            let Ok(server_proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, server_pid)
            else {
                return false;
            };
            let proc_guard = HandleGuard(server_proc);
            let Some(my_buf) = process_user_token_buf(GetCurrentProcess()) else {
                return false;
            };
            let Some(srv_buf) = process_user_token_buf(proc_guard.0) else {
                return false;
            };
            let my_sid: PSID = (*(my_buf.as_ptr() as *const TOKEN_USER)).User.Sid;
            let srv_sid: PSID = (*(srv_buf.as_ptr() as *const TOKEN_USER)).User.Sid;
            EqualSid(my_sid, srv_sid).is_ok()
        }
    }

    pub fn default_pipe_name() -> String {
        if let Some(sid_hex) = current_user_sid_tag() {
            return format!(r"\\.\pipe\CaelMark-SingleInstance-{sid_hex}");
        }
        let raw_user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let sanitized: String = raw_user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let user = if sanitized.is_empty() {
            "user"
        } else {
            &sanitized
        };
        format!(r"\\.\pipe\CaelMark-SingleInstance-{user}")
    }

    fn open_client_pipe(wide_name: &[u16]) -> Option<HandleGuard> {
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide_name.as_ptr()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | SECURITY_IDENTIFICATION.0),
                None,
            )
        }
        .ok()?;
        if handle.is_invalid() {
            return None;
        }
        let guard = HandleGuard(handle);
        if !verify_pipe_server_same_user(guard.0) {
            return None;
        }
        Some(guard)
    }

    pub fn try_forward_to_existing(pipe_name: &str, path: Option<&Path>) -> bool {
        let payload = encode_open_message(path);
        let wide = to_wide_null(pipe_name);

        let guard = match open_client_pipe(&wide) {
            Some(g) => g,
            None => {
                let available = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 500) };
                if !available.as_bool() {
                    return false;
                }
                match open_client_pipe(&wide) {
                    Some(g) => g,
                    None => return false,
                }
            }
        };

        let mut written_total = 0usize;
        while written_total < payload.len() {
            let mut n = 0u32;
            let ok =
                unsafe { WriteFile(guard.0, Some(&payload[written_total..]), Some(&mut n), None) };
            if ok.is_err() || n == 0 {
                return false;
            }
            written_total += n as usize;
        }
        let _ = unsafe { FlushFileBuffers(guard.0) };
        true
    }

    pub fn start_listener<F>(pipe_name: String, on_open: F)
    where
        F: Fn(Option<PathBuf>) + Send + 'static,
    {
        let _ = std::thread::Builder::new()
            .name("caelmark-single-instance".to_string())
            .spawn(move || {
                let wide = to_wide_null(&pipe_name);
                let Some(mut owner_sec) = OwnerSecurityAttributes::create() else {
                    return;
                };
                let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
                    return;
                };
                let event_guard = HandleGuard(event);
                let mut first_instance = true;
                let create_pipe = |owner_sec: &mut OwnerSecurityAttributes, first: &mut bool| {
                    let sa = owner_sec.as_security_attributes();
                    let open_mode = if *first {
                        *first = false;
                        PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED
                    } else {
                        PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED
                    };
                    let h = unsafe {
                        CreateNamedPipeW(
                            PCWSTR(wide.as_ptr()),
                            open_mode,
                            PIPE_TYPE_BYTE
                                | PIPE_READMODE_BYTE
                                | PIPE_WAIT
                                | PIPE_REJECT_REMOTE_CLIENTS,
                            PIPE_UNLIMITED_INSTANCES,
                            0,
                            8192,
                            0,
                            Some(&sa),
                        )
                    };
                    if h.is_invalid() {
                        None
                    } else {
                        Some(HandleGuard(h))
                    }
                };
                let mut current_pipe = match create_pipe(&mut owner_sec, &mut first_instance) {
                    Some(g) => g,
                    None => return,
                };
                loop {
                    let guard = current_pipe;

                    let _ = unsafe { ResetEvent(event_guard.0) };
                    let mut connect_ov = OVERLAPPED {
                        hEvent: event_guard.0,
                        ..Default::default()
                    };
                    let connected = unsafe { ConnectNamedPipe(guard.0, Some(&mut connect_ov)) };
                    let ok = match connected {
                        Ok(()) => true,
                        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
                        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                            let wait = unsafe { WaitForSingleObject(event_guard.0, INFINITE) };
                            if wait == WAIT_OBJECT_0 {
                                let mut transferred = 0u32;
                                unsafe {
                                    GetOverlappedResult(
                                        guard.0,
                                        &connect_ov,
                                        &mut transferred,
                                        false,
                                    )
                                }
                                .is_ok()
                            } else {
                                let _ = unsafe { CancelIoEx(guard.0, Some(&connect_ov)) };
                                let mut ignored = 0u32;
                                let _ = unsafe {
                                    GetOverlappedResult(guard.0, &connect_ov, &mut ignored, true)
                                };
                                false
                            }
                        }
                        Err(_) => false,
                    };
                    // Immediately create the next listening pipe instance before reading from
                    // this client so simultaneous Explorer opens never hit a no-listener gap.
                    current_pipe = match create_pipe(&mut owner_sec, &mut first_instance) {
                        Some(g) => g,
                        None => break,
                    };
                    if !ok {
                        continue;
                    }

                    // Bound per-client reads to a 1 s total deadline (matching Unix listener)
                    // so a stalled same-user client cannot wedge single-instance forwarding.
                    let deadline = Instant::now() + Duration::from_secs(1);
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while buf.len() < MAX_MESSAGE_BYTES {
                        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                            break;
                        };
                        let rem_ms = rem.as_millis().min(u32::MAX as u128).max(1) as u32;
                        let _ = unsafe { ResetEvent(event_guard.0) };
                        let mut read_ov = OVERLAPPED {
                            hEvent: event_guard.0,
                            ..Default::default()
                        };
                        let res = unsafe {
                            ReadFile(guard.0, Some(&mut chunk), None, Some(&mut read_ov))
                        };
                        let got = match res {
                            Ok(()) => {
                                let mut transferred = 0u32;
                                if unsafe {
                                    GetOverlappedResult(guard.0, &read_ov, &mut transferred, false)
                                }
                                .is_ok()
                                {
                                    transferred
                                } else {
                                    0
                                }
                            }
                            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                                let wait = unsafe { WaitForSingleObject(event_guard.0, rem_ms) };
                                if wait == WAIT_OBJECT_0 {
                                    let mut transferred = 0u32;
                                    if unsafe {
                                        GetOverlappedResult(
                                            guard.0,
                                            &read_ov,
                                            &mut transferred,
                                            false,
                                        )
                                    }
                                    .is_ok()
                                    {
                                        transferred
                                    } else {
                                        0
                                    }
                                } else {
                                    let _ = unsafe { CancelIoEx(guard.0, Some(&read_ov)) };
                                    let mut ignored = 0u32;
                                    let _ = unsafe {
                                        GetOverlappedResult(guard.0, &read_ov, &mut ignored, true)
                                    };
                                    break;
                                }
                            }
                            Err(_) => break,
                        };
                        if got == 0 {
                            break;
                        }
                        let take = (got as usize).min(MAX_MESSAGE_BYTES - buf.len());
                        buf.extend_from_slice(&chunk[..take]);
                    }

                    if let Some(path_opt) = decode_open_message(&buf) {
                        on_open(path_opt);
                    }
                }
            });
    }
}

#[cfg(unix)]
mod platform {
    use super::{decode_open_message, encode_open_message, MAX_MESSAGE_BYTES};
    use std::io::{Read, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    fn current_euid() -> Option<u32> {
        std::fs::metadata("/proc/self").ok().map(|m| m.uid())
    }

    fn is_safe_socket_dir(dir: &Path) -> bool {
        let Ok(meta) = std::fs::symlink_metadata(dir) else {
            return false;
        };
        if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
            return false;
        }
        if (meta.mode() & 0o077) != 0 {
            return false;
        }
        if let Some(uid) = current_euid() {
            if meta.uid() != uid {
                return false;
            }
        }
        true
    }

    pub fn default_pipe_name() -> String {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            let trimmed = runtime_dir.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed)
                    .join("caelmark-single-instance.sock")
                    .to_string_lossy()
                    .into_owned();
            }
        }
        if let Some(base) = dirs::cache_dir().or_else(dirs::config_dir) {
            return base
                .join("cael")
                .join("caelmark")
                .join("caelmark-single-instance.sock")
                .to_string_lossy()
                .into_owned();
        }
        let raw_user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_else(|_| "user".to_string());
        let sanitized: String = raw_user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let user = if sanitized.is_empty() {
            "user"
        } else {
            &sanitized
        };
        format!("/tmp/caelmark-{user}/caelmark-single-instance.sock")
    }

    pub fn try_forward_to_existing(socket_path: &str, path: Option<&Path>) -> bool {
        let sock = Path::new(socket_path);
        let Ok(sock_meta) = std::fs::symlink_metadata(sock) else {
            return false;
        };
        if sock_meta.file_type().is_symlink() {
            return false;
        }
        if let Some(uid) = current_euid() {
            if sock_meta.uid() != uid {
                return false;
            }
        }
        if let Some(parent) = sock.parent() {
            if !is_safe_socket_dir(parent) {
                return false;
            }
        }
        let Ok(mut stream) = UnixStream::connect(socket_path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let payload = encode_open_message(path);
        if stream.write_all(&payload).is_err() {
            return false;
        }
        let _ = stream.flush();
        true
    }

    pub fn start_listener<F>(socket_path: String, on_open: F)
    where
        F: Fn(Option<PathBuf>) + Send + 'static,
    {
        let _ = std::thread::Builder::new()
            .name("caelmark-single-instance".to_string())
            .spawn(move || {
                let path = PathBuf::from(&socket_path);
                if let Some(parent) = path.parent() {
                    if std::fs::symlink_metadata(parent).is_err()
                        && std::fs::create_dir_all(parent).is_err()
                    {
                        return;
                    }
                    // Verify parent is a real non-symlink directory owned by current euid
                    // BEFORE calling `chmod`, because `chmod(2)` follows symlinks.
                    let Ok(pre_meta) = std::fs::symlink_metadata(parent) else {
                        return;
                    };
                    if !pre_meta.file_type().is_dir() || pre_meta.file_type().is_symlink() {
                        return;
                    }
                    if let Some(uid) = current_euid() {
                        if pre_meta.uid() != uid {
                            return;
                        }
                    }
                    if (pre_meta.mode() & 0o077) != 0 {
                        let _ = std::fs::set_permissions(
                            parent,
                            std::fs::Permissions::from_mode(0o700),
                        );
                    }
                    if !is_safe_socket_dir(parent) {
                        return;
                    }
                }
                if std::fs::symlink_metadata(&path).is_ok() {
                    if UnixStream::connect(&path).is_ok() {
                        // Another active instance owns this socket.
                        return;
                    }
                    let _ = std::fs::remove_file(&path);
                }
                let Ok(listener) = UnixListener::bind(&path) else {
                    return;
                };
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));

                for stream_res in listener.incoming() {
                    let Ok(stream) = stream_res else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(1000)));
                    let mut buf = Vec::new();
                    let mut limited = stream.take((MAX_MESSAGE_BYTES + 1) as u64);
                    if limited.read_to_end(&mut buf).is_err() || buf.len() > MAX_MESSAGE_BYTES {
                        continue;
                    }
                    if let Some(path_opt) = decode_open_message(&buf) {
                        on_open(path_opt);
                    }
                }
            });
    }
}

pub use platform::{default_pipe_name, start_listener, try_forward_to_existing};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_decode_open_message_roundtrip() {
        let p = Path::new(r"C:\Docs\My Notes (v2) — café.md");
        let encoded = encode_open_message(Some(p));
        let decoded = decode_open_message(&encoded).unwrap();
        assert_eq!(decoded.as_deref(), Some(p));

        let empty_encoded = encode_open_message(None);
        let empty_decoded = decode_open_message(&empty_encoded).unwrap();
        assert_eq!(empty_decoded, None);

        assert!(decode_open_message(b"not json").is_none());
    }

    #[test]
    fn test_default_pipe_name_valid_format() {
        let name = default_pipe_name();
        #[cfg(target_os = "windows")]
        assert!(name.starts_with(r"\\.\pipe\CaelMark-SingleInstance-"));
        #[cfg(unix)]
        {
            assert!(name.contains("caelmark-single-instance"));
            assert!(name.ends_with(".sock"));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_owner_only_security_descriptor_is_valid() {
        use platform::OwnerSecurityAttributes;
        use windows::Win32::Security::{IsValidSecurityDescriptor, PSECURITY_DESCRIPTOR};

        let mut owner_sec =
            OwnerSecurityAttributes::create().expect("OwnerSecurityAttributes::create failed");
        let sa = owner_sec.as_security_attributes();
        assert!(!sa.lpSecurityDescriptor.is_null());
        let valid =
            unsafe { IsValidSecurityDescriptor(PSECURITY_DESCRIPTOR(sa.lpSecurityDescriptor)) };
        assert!(valid.as_bool(), "security descriptor must be valid");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_owner_only_pipe_listener_roundtrip() {
        use crate::util::to_wide_null;
        use platform::{HandleGuard, OwnerSecurityAttributes};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
            OPEN_EXISTING, PIPE_ACCESS_INBOUND,
        };
        use windows::Win32::System::Pipes::{
            CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
            PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        };

        let mut owner_sec =
            OwnerSecurityAttributes::create().expect("OwnerSecurityAttributes::create failed");
        let pipe = format!(
            r"\\.\pipe\CaelMark-Test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let wide = to_wide_null(&pipe);
        let sa = owner_sec.as_security_attributes();
        let probe = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                8192,
                0,
                Some(&sa),
            )
        };
        if probe.is_invalid() {
            let err = windows::core::Error::from_thread();
            if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                return;
            }
            panic!("CreateNamedPipeW failed unexpectedly: {err:?}");
        }
        let client_probe = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match client_probe {
            Ok(h) => drop(HandleGuard(h)),
            Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                drop(HandleGuard(probe));
                return;
            }
            Err(err) => {
                drop(HandleGuard(probe));
                panic!("CreateFileW probe failed unexpectedly: {err:?}");
            }
        }
        drop(HandleGuard(probe));

        let (tx, rx) = std::sync::mpsc::channel();
        start_listener(pipe.clone(), move |p| {
            let _ = tx.send(p);
        });

        let expected = PathBuf::from(r"C:\docs\pipe-test.md");
        let mut forwarded = false;
        for _ in 0..20 {
            if try_forward_to_existing(&pipe, Some(&expected)) {
                forwarded = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(forwarded, "failed to connect to owner-only named pipe");

        let received = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("listener did not receive message");
        assert_eq!(received.as_deref(), Some(expected.as_path()));
    }

    #[cfg(unix)]
    #[test]
    fn test_unix_socket_listener_roundtrip_and_stale_recovery() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let sock_path = dir.path().join("single-instance.sock");
        let sock_str = sock_path.to_string_lossy().into_owned();

        // Simulate a stale file left behind by a crashed process.
        std::fs::write(&sock_path, b"stale").unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        start_listener(sock_str.clone(), move |p| {
            let _ = tx.send(p);
        });

        let expected = PathBuf::from("/tmp/socket-test.md");
        let mut forwarded = false;
        for _ in 0..40 {
            if try_forward_to_existing(&sock_str, Some(&expected)) {
                forwarded = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(forwarded, "failed to connect to Unix domain socket");

        let mode = std::fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let received = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("listener did not receive message");
        assert_eq!(received.as_deref(), Some(expected.as_path()));
    }
}
