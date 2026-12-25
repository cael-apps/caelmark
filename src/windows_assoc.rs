use crate::protocol::is_unc_path_str;
use crate::util::strip_verbatim_str;
use std::path::Path;

pub const PROG_ID: &str = "CaelMark.Markdown";
pub const EXTENSIONS: [&str; 4] = [".md", ".markdown", ".mdown", ".mkd"];

#[cfg(target_os = "windows")]
mod platform {
    use super::{EXTENSIONS, PROG_ID};
    use crate::util::{strip_verbatim_str, to_wide_null};
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use std::sync::Mutex;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, ERROR_FILE_NOT_FOUND, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_CAPTION_COLOR,
        DWMWA_COLOR_DEFAULT, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DWM_SYSTEMBACKDROP_TYPE,
    };
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, InvalidateRect, HGDIOBJ};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
        REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        SHChangeNotify, ShellExecuteW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SetClassLongPtrW, GCLP_HBRBACKGROUND, SW_SHOWNORMAL,
    };

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn reg_create(subkey: &str) -> Result<RegKey, String> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), &mut hkey) };
        if status.is_ok() {
            Ok(RegKey(hkey))
        } else {
            Err(format!("RegCreateKeyW({subkey}) failed: {:?}", status))
        }
    }

    fn reg_open_read(subkey: &str) -> Option<RegKey> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if status.is_ok() {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn reg_open_write(subkey: &str) -> Option<RegKey> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                Some(0),
                KEY_WRITE,
                &mut hkey,
            )
        };
        if status.is_ok() {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn reg_set_sz(key: &RegKey, value_name: Option<&str>, data: &str) -> Result<(), String> {
        let name_wide = value_name.map(to_wide_null);
        let name_ptr = match &name_wide {
            Some(w) => PCWSTR(w.as_ptr()),
            None => PCWSTR::null(),
        };
        let data_wide = to_wide_null(data);
        let bytes = unsafe {
            std::slice::from_raw_parts(data_wide.as_ptr() as *const u8, data_wide.len() * 2)
        };
        let status = unsafe { RegSetValueExW(key.0, name_ptr, Some(0), REG_SZ, Some(bytes)) };
        if status.is_ok() {
            Ok(())
        } else {
            Err(format!("RegSetValueExW failed: {:?}", status))
        }
    }

    fn reg_get_sz(key: &RegKey, value_name: Option<&str>) -> Option<String> {
        let name_wide = value_name.map(to_wide_null);
        let name_ptr = match &name_wide {
            Some(w) => PCWSTR(w.as_ptr()),
            None => PCWSTR::null(),
        };
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if !status.is_ok() || kind != REG_SZ || size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if !status.is_ok() {
            return None;
        }
        let u16_slice =
            unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2) };
        let end = u16_slice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_slice.len());
        Some(String::from_utf16_lossy(&u16_slice[..end]))
    }

    fn reg_has_value(key: &RegKey, value_name: &str) -> bool {
        let name_wide = to_wide_null(value_name);
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name_wide.as_ptr()),
                None,
                None,
                None,
                Some(&mut size),
            )
        };
        status.is_ok()
    }

    fn reg_delete_tree(subkey: &str) -> Result<(), String> {
        let wide = to_wide_null(subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
        if status.is_ok() || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteTreeW({subkey}) failed: {:?}", status))
        }
    }

    fn reg_delete_value(subkey: &str, value_name: &str) {
        if let Some(key) = reg_open_write(subkey) {
            let wide = to_wide_null(value_name);
            let _ = unsafe { RegDeleteValueW(key.0, PCWSTR(wide.as_ptr())) };
        }
    }

    fn exe_file_name(exe_path: &Path) -> String {
        exe_path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("caelmark.exe")
            .to_string()
    }

    pub trait RegistryBackend {
        fn set_sz(
            &mut self,
            subkey: &str,
            value_name: Option<&str>,
            data: &str,
        ) -> Result<(), String>;
        fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String>;
        fn has_value(&self, subkey: &str, value_name: &str) -> bool;
        fn delete_tree(&mut self, subkey: &str) -> Result<(), String>;
        fn delete_value(&mut self, subkey: &str, value_name: &str);
    }

    struct HkcuRegistry;

    impl RegistryBackend for HkcuRegistry {
        fn set_sz(
            &mut self,
            subkey: &str,
            value_name: Option<&str>,
            data: &str,
        ) -> Result<(), String> {
            let key = reg_create(subkey)?;
            reg_set_sz(&key, value_name, data)
        }

        fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String> {
            let key = reg_open_read(subkey)?;
            reg_get_sz(&key, value_name)
        }

        fn has_value(&self, subkey: &str, value_name: &str) -> bool {
            reg_open_read(subkey).is_some_and(|key| reg_has_value(&key, value_name))
        }

        fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
            reg_delete_tree(subkey)
        }

        fn delete_value(&mut self, subkey: &str, value_name: &str) {
            reg_delete_value(subkey, value_name);
        }
    }

    pub fn register_with_backend<R: RegistryBackend>(
        reg: &mut R,
        base_subkey: &str,
        exe_path: &Path,
    ) -> Result<(), String> {
        let exe_str = strip_verbatim_str(exe_path);
        let exe_name = exe_file_name(exe_path);
        let command = format!("\"{exe_str}\" \"%1\"");
        let icon = format!("\"{exe_str}\",0");

        let prog_root = format!(r"{base_subkey}\{PROG_ID}");
        reg.set_sz(&prog_root, None, "Markdown Document")?;
        reg.set_sz(&prog_root, Some("FriendlyTypeName"), "Markdown Document")?;
        reg.set_sz(&format!(r"{prog_root}\DefaultIcon"), None, &icon)?;
        reg.set_sz(&format!(r"{prog_root}\shell\open\command"), None, &command)?;

        let app_root = format!(r"{base_subkey}\Applications\{exe_name}");
        reg.set_sz(&app_root, Some("FriendlyAppName"), "CaelMark")?;
        reg.set_sz(&format!(r"{app_root}\shell\open\command"), None, &command)?;

        let sup_types = format!(r"{app_root}\SupportedTypes");
        for ext in EXTENSIONS {
            reg.set_sz(&sup_types, Some(ext), "")?;
            reg.set_sz(
                &format!(r"{base_subkey}\{ext}\OpenWithProgids"),
                Some(PROG_ID),
                "",
            )?;
        }

        Ok(())
    }

    pub fn unregister_with_backend<R: RegistryBackend>(
        reg: &mut R,
        base_subkey: &str,
    ) -> Result<(), String> {
        reg.delete_tree(&format!(r"{base_subkey}\{PROG_ID}"))?;
        let exe_name = std::env::current_exe()
            .map(|p| exe_file_name(&p))
            .unwrap_or_else(|_| "caelmark.exe".to_string());
        reg.delete_tree(&format!(r"{base_subkey}\Applications\{exe_name}"))?;
        reg.delete_tree(&format!(r"{base_subkey}\Applications\caelmark.exe"))?;
        for ext in EXTENSIONS {
            reg.delete_value(&format!(r"{base_subkey}\{ext}\OpenWithProgids"), PROG_ID);
        }
        Ok(())
    }

    pub fn is_registered_with_backend<R: RegistryBackend>(
        reg: &R,
        base_subkey: &str,
        exe_path: &Path,
    ) -> bool {
        let exe_str = strip_verbatim_str(exe_path);
        let expected_cmd = format!("\"{exe_str}\" \"%1\"");

        let Some(actual_cmd) = reg.get_sz(
            &format!(r"{base_subkey}\{PROG_ID}\shell\open\command"),
            None,
        ) else {
            return false;
        };
        if !actual_cmd.eq_ignore_ascii_case(&expected_cmd) {
            return false;
        }
        reg.has_value(&format!(r"{base_subkey}\.md\OpenWithProgids"), PROG_ID)
    }

    pub fn register_with_prefix(base_subkey: &str, exe_path: &Path) -> Result<(), String> {
        register_with_backend(&mut HkcuRegistry, base_subkey, exe_path)
    }

    pub fn unregister_with_prefix(base_subkey: &str) -> Result<(), String> {
        unregister_with_backend(&mut HkcuRegistry, base_subkey)
    }

    pub fn is_registered_with_prefix(base_subkey: &str, exe_path: &Path) -> bool {
        is_registered_with_backend(&HkcuRegistry, base_subkey, exe_path)
    }

    pub fn register() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        register_with_prefix(r"Software\Classes", &exe)?;
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn unregister() -> Result<(), String> {
        unregister_with_prefix(r"Software\Classes")?;
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn is_registered() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        is_registered_with_prefix(r"Software\Classes", &exe)
    }

    pub(super) fn shell_execute_open(target: &str) -> Result<(), String> {
        let wide = to_wide_null(target);
        let hinst = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if (hinst.0 as isize) <= 32 {
            Err(format!(
                "ShellExecuteW failed with code {}",
                hinst.0 as isize
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn reveal_in_explorer_os(clean: &str, _path: &Path) -> Result<(), String> {
        if clean.contains('"') {
            return Err("Invalid path for Explorer reveal".to_string());
        }
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{clean}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn open_default_apps_settings() -> Result<(), String> {
        shell_execute_open("ms-settings:defaultapps")
    }

    pub fn is_system_dark_mode() -> bool {
        let Some(key) =
            reg_open_read(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        else {
            return false;
        };
        let mut kind = REG_VALUE_TYPE::default();
        let mut value = 1u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                w!("AppsUseLightTheme"),
                None,
                Some(&mut kind),
                Some(&mut value as *mut u32 as *mut u8),
                Some(&mut size),
            )
        };
        status.is_ok() && kind == REG_DWORD && value == 0
    }

    pub fn set_titlebar_dark_mode(hwnd: isize, dark: bool) {
        if hwnd == 0 {
            return;
        }
        let val: i32 = if dark { 1 } else { 0 };
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        unsafe {
            let res = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &val as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            if res.is_err() {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(19),
                    &val as *const i32 as *const _,
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }

    pub fn set_mica_backdrop(hwnd: isize, enabled: bool) {
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let backdrop: DWM_SYSTEMBACKDROP_TYPE = if enabled {
            DWMSBT_MAINWINDOW
        } else {
            DWMSBT_NONE
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const DWM_SYSTEMBACKDROP_TYPE as *const _,
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            );
        }
    }

    pub fn set_titlebar_colors(hwnd: isize, caption_bgr: Option<u32>, text_bgr: Option<u32>) {
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let cap = caption_bgr.unwrap_or(DWMWA_COLOR_DEFAULT);
        let txt = text_bgr.unwrap_or(DWMWA_COLOR_DEFAULT);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                &cap as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                &txt as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    static CUSTOM_BG_BRUSH: Mutex<isize> = Mutex::new(0);

    pub fn set_window_background_brush(hwnd: isize, r: u8, g: u8, b: u8) {
        if hwnd == 0 {
            return;
        }
        let hwnd_win = HWND(hwnd as *mut std::ffi::c_void);
        let colorref = COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32));
        let Ok(mut prev_guard) = CUSTOM_BG_BRUSH.lock() else {
            return;
        };
        unsafe {
            let brush = CreateSolidBrush(colorref);
            if !brush.is_invalid() {
                SetClassLongPtrW(hwnd_win, GCLP_HBRBACKGROUND, brush.0 as isize);
                let _ = InvalidateRect(Some(hwnd_win), None, true);
                if *prev_guard != 0 {
                    let _ = DeleteObject(HGDIOBJ(*prev_guard as *mut std::ffi::c_void));
                }
                *prev_guard = brush.0 as isize;
            }
        }
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn desktop_entry_path_in(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("applications").join("caelmark.desktop")
}

#[cfg(any(not(target_os = "windows"), test))]
fn format_desktop_entry(exe_path: &Path) -> String {
    let raw = strip_verbatim_str(exe_path);
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
        .replace('%', "%%");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=CaelMark\n\
         Comment=Fast, single-binary offline Markdown viewer and editor\n\
         Exec=\"{escaped}\" %f\n\
         Terminal=false\n\
         Categories=Utility;TextEditor;Viewer;\n\
         MimeType=text/markdown;text/x-markdown;\n\
         StartupNotify=true\n"
    )
}

#[cfg(any(not(target_os = "windows"), test))]
fn register_desktop_entry_in(
    data_dir: &Path,
    exe_path: &Path,
) -> Result<std::path::PathBuf, String> {
    let desktop_path = desktop_entry_path_in(data_dir);
    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = format_desktop_entry(exe_path);
    std::fs::write(&desktop_path, content).map_err(|e| e.to_string())?;
    Ok(desktop_path)
}

#[cfg(any(not(target_os = "windows"), test))]
fn unregister_desktop_entry_in(data_dir: &Path) -> Result<std::path::PathBuf, String> {
    let desktop_path = desktop_entry_path_in(data_dir);
    match std::fs::remove_file(&desktop_path) {
        Ok(()) => Ok(desktop_path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(desktop_path),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn is_desktop_entry_registered_in(data_dir: &Path) -> bool {
    desktop_entry_path_in(data_dir).is_file()
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{
        is_desktop_entry_registered_in, register_desktop_entry_in, unregister_desktop_entry_in,
    };
    use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
    use std::path::Path;
    use std::process::Command;

    const FILE_URI_ENCODE_SET: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'"')
        .add(b'\'')
        .add(b'#')
        .add(b'%')
        .add(b'<')
        .add(b'>')
        .add(b'?')
        .add(b'`')
        .add(b'{')
        .add(b'}')
        .add(b'\\');

    fn spawn_xdg_open(target: &str) -> Result<(), String> {
        let mut cmd = Command::new("xdg-open");
        crate::util::scrub_child_env(&mut cmd);
        cmd.arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub(super) fn shell_execute_open(target: &str) -> Result<(), String> {
        spawn_xdg_open(target)
    }

    pub(super) fn reveal_in_explorer_os(clean: &str, path: &Path) -> Result<(), String> {
        let encoded = utf8_percent_encode(clean, FILE_URI_ENCODE_SET).to_string();
        let file_uri = if encoded.starts_with('/') {
            format!("file://{encoded}")
        } else {
            format!("file:///{encoded}")
        };
        let fallback_dir = path.parent().unwrap_or(path).to_string_lossy().into_owned();
        // Run `gdbus` on a detached background thread so a slow D-Bus file manager never stalls
        // the UI thread for up to 25 seconds.
        let _ = std::thread::Builder::new()
            .name("caelmark-reveal-file".to_string())
            .spawn(move || {
                let mut gdbus = Command::new("gdbus");
                crate::util::scrub_child_env(&mut gdbus);
                let ok = gdbus
                    .args([
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.FileManager1",
                        "--object-path",
                        "/org/freedesktop/FileManager1",
                        "--method",
                        "org.freedesktop.FileManager1.ShowItems",
                        &format!("['{file_uri}']"),
                        "",
                    ])
                    .output()
                    .is_ok_and(|o| o.status.success());
                if !ok {
                    let _ = spawn_xdg_open(&fallback_dir);
                }
            });
        Ok(())
    }

    pub fn register() -> Result<(), String> {
        let data_dir = dirs::data_local_dir()
            .ok_or_else(|| "Unable to locate XDG data directory".to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let desktop_path = register_desktop_entry_in(&data_dir, &exe)?;
        if let Some(apps_dir) = desktop_path.parent() {
            let _ = Command::new("update-desktop-database")
                .arg(apps_dir)
                .output();
        }
        let _ = Command::new("xdg-mime")
            .args([
                "default",
                "caelmark.desktop",
                "text/markdown",
                "text/x-markdown",
            ])
            .output();
        Ok(())
    }

    pub fn unregister() -> Result<(), String> {
        let data_dir = dirs::data_local_dir()
            .ok_or_else(|| "Unable to locate XDG data directory".to_string())?;
        let desktop_path = unregister_desktop_entry_in(&data_dir)?;
        if let Some(apps_dir) = desktop_path.parent() {
            let _ = Command::new("update-desktop-database")
                .arg(apps_dir)
                .output();
        }
        Ok(())
    }

    pub fn is_registered() -> bool {
        let Some(data_dir) = dirs::data_local_dir() else {
            return false;
        };
        is_desktop_entry_registered_in(&data_dir)
    }

    pub fn open_default_apps_settings() -> Result<(), String> {
        Ok(())
    }

    pub fn is_system_dark_mode() -> bool {
        if let Ok(output) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
                if text.contains("prefer-dark") {
                    return true;
                }
                if text.contains("prefer-light") || text.contains("default") {
                    return false;
                }
            }
        }
        if let Ok(output) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
                if text.contains("dark") {
                    return true;
                }
            }
        }
        std::env::var("GTK_THEME")
            .map(|v| v.to_ascii_lowercase().contains("dark"))
            .unwrap_or(false)
    }

    pub fn set_titlebar_dark_mode(_hwnd: isize, _dark: bool) {}

    pub fn set_mica_backdrop(_hwnd: isize, _enabled: bool) {}

    pub fn set_titlebar_colors(_hwnd: isize, _caption_bgr: Option<u32>, _text_bgr: Option<u32>) {}

    pub fn set_window_background_brush(_hwnd: isize, _r: u8, _g: u8, _b: u8) {}
}

pub use platform::{
    is_registered, is_system_dark_mode, open_default_apps_settings, register, set_mica_backdrop,
    set_titlebar_colors, set_titlebar_dark_mode, set_window_background_brush, unregister,
};

pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_control()) || crate::util::contains_bidi_control(trimmed) {
        return Err("Refused external URL with control or BiDi characters".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return Err("Refused unsafe external URL".to_string());
    }
    platform::shell_execute_open(trimmed)
}

pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = strip_verbatim_str(path);
    if is_unc_path_str(&clean) || crate::util::symlink_targets_unc(path) || !path.exists() {
        return Err("Invalid path for file reveal".to_string());
    }
    platform::reveal_in_explorer_os(&clean, path)
}

pub fn open_folder(path: &Path) -> Result<(), String> {
    let clean = strip_verbatim_str(path);
    if is_unc_path_str(&clean) || crate::util::symlink_targets_unc(path) || !path.is_dir() {
        return Err("Invalid directory path".to_string());
    }
    platform::shell_execute_open(&clean)
}

#[cfg(unix)]
fn is_safe_unix_local_open_file(path: &Path) -> bool {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if crate::util::is_symlink_or_reparse_path(path, &meta) || !meta.file_type().is_file() {
        return false;
    }
    // Never launch executable files (e.g., `mode & 0o111 != 0` preserved by Git) via xdg-open.
    if (meta.permissions().mode() & 0o111) != 0 {
        return false;
    }
    // Sniff the first 512 bytes of every local file before launching via xdg-open so active
    // MIME headers (`.desktop`, shebangs, HTML/SVG/XML) disguised under `.ini`, `.txt`, `.json`,
    // `.cfg`, or user-allowed extensions are never magic-sniffed into execution.
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 512];
    let n = f.read(&mut head).unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..n])
        .trim_start_matches('\u{FEFF}')
        .trim_start()
        .to_ascii_lowercase();
    let raw_text = text;
    let text = strip_leading_html_comments(&raw_text);
    !(text.starts_with("#!")
        || text.starts_with("[desktop entry]")
        || text.starts_with("<!doctype html")
        || text.starts_with("<html")
        || text.starts_with("<script")
        || text.starts_with("<svg")
        || text.starts_with("<?xml"))
}

#[cfg(unix)]
fn strip_leading_html_comments(input: &str) -> &str {
    let mut s = input.trim_start();
    while let Some(after_open) = s.strip_prefix("<!--") {
        let Some(end_idx) = after_open.find("-->") else {
            // Unclosed leading comment inside the 512-byte sniff window: treat as suspicious HTML/XML.
            return "<svg";
        };
        s = after_open[end_idx + 3..].trim_start();
    }
    s
}

pub fn open_local_file_with_policy(
    path: &Path,
    open_safe_local_files: bool,
    allowed_exts: &[String],
) -> Result<(), String> {
    let clean = strip_verbatim_str(path);
    if is_unc_path_str(&clean)
        || crate::util::symlink_targets_unc(path)
        || !path.is_file()
        || !crate::protocol::is_extension_allowed(path, open_safe_local_files, allowed_exts)
    {
        return Err("Refused unsafe or missing local file".to_string());
    }
    #[cfg(unix)]
    if !is_safe_unix_local_open_file(path) {
        return Err("Refused executable or active-content local file".to_string());
    }
    platform::shell_execute_open(&clean)
}

pub fn open_local_file(path: &Path) -> Result<(), String> {
    let defaults = crate::protocol::default_allowed_extensions();
    open_local_file_with_policy(path, true, &defaults)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "windows")]
    use platform::{
        is_registered_with_backend, register_with_backend, unregister_with_backend, RegistryBackend,
    };
    #[cfg(target_os = "windows")]
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[cfg(target_os = "windows")]
    #[derive(Default)]
    struct InMemoryRegistry {
        keys: BTreeMap<String, BTreeMap<String, String>>,
    }

    #[cfg(target_os = "windows")]
    impl InMemoryRegistry {
        fn norm_key(k: &str) -> String {
            k.to_ascii_lowercase()
        }
        fn norm_val(v: Option<&str>) -> String {
            v.unwrap_or("").to_ascii_lowercase()
        }
    }

    #[cfg(target_os = "windows")]
    impl RegistryBackend for InMemoryRegistry {
        fn set_sz(
            &mut self,
            subkey: &str,
            value_name: Option<&str>,
            data: &str,
        ) -> Result<(), String> {
            self.keys
                .entry(Self::norm_key(subkey))
                .or_default()
                .insert(Self::norm_val(value_name), data.to_string());
            Ok(())
        }

        fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String> {
            self.keys
                .get(&Self::norm_key(subkey))
                .and_then(|vals| vals.get(&Self::norm_val(value_name)))
                .cloned()
        }

        fn has_value(&self, subkey: &str, value_name: &str) -> bool {
            self.get_sz(subkey, Some(value_name)).is_some()
        }

        fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
            let prefix = Self::norm_key(subkey);
            let child_prefix = format!(r"{prefix}\");
            self.keys
                .retain(|k, _| k != &prefix && !k.starts_with(&child_prefix));
            Ok(())
        }

        fn delete_value(&mut self, subkey: &str, value_name: &str) {
            if let Some(vals) = self.keys.get_mut(&Self::norm_key(subkey)) {
                vals.remove(&Self::norm_val(Some(value_name)));
            }
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_hkcu_association_roundtrip_under_isolated_test_key() {
        let mut reg = InMemoryRegistry::default();
        let test_key = r"Software\Classes";
        let fake_exe = PathBuf::from(r"C:\Apps\CaelMark\caelmark.exe");

        assert!(!is_registered_with_backend(&reg, test_key, &fake_exe));

        register_with_backend(&mut reg, test_key, &fake_exe).unwrap();
        assert!(is_registered_with_backend(&reg, test_key, &fake_exe));
        for ext in EXTENSIONS {
            assert!(reg.has_value(&format!(r"{test_key}\{ext}\OpenWithProgids"), PROG_ID));
            assert!(reg.has_value(
                &format!(r"{test_key}\Applications\caelmark.exe\SupportedTypes"),
                ext
            ));
        }

        // Wrong exe path should report false
        assert!(!is_registered_with_backend(
            &reg,
            test_key,
            Path::new(r"C:\Other\caelmark.exe")
        ));

        unregister_with_backend(&mut reg, test_key).unwrap();
        assert!(!is_registered_with_backend(&reg, test_key, &fake_exe));
        for ext in EXTENSIONS {
            assert!(!reg.has_value(&format!(r"{test_key}\{ext}\OpenWithProgids"), PROG_ID));
        }
    }

    #[test]
    fn test_desktop_entry_registration_roundtrip() {
        let dir = tempfile::TempDir::new().unwrap();
        let exe = PathBuf::from("/opt/caelmark/bin/caelmark");
        assert!(!is_desktop_entry_registered_in(dir.path()));

        let created = register_desktop_entry_in(dir.path(), &exe).unwrap();
        assert!(is_desktop_entry_registered_in(dir.path()));
        let text = std::fs::read_to_string(&created).unwrap();
        assert!(text.contains("Name=CaelMark"));
        assert!(text.contains("Exec=\"/opt/caelmark/bin/caelmark\" %f"));
        assert!(text.contains("MimeType=text/markdown;text/x-markdown;"));

        unregister_desktop_entry_in(dir.path()).unwrap();
        assert!(!is_desktop_entry_registered_in(dir.path()));
    }

    #[test]
    fn test_open_external_url_rejects_unsafe_schemes() {
        assert!(open_external_url("javascript:alert(1)").is_err());
        assert!(open_external_url("file:///C:/Windows/win.ini").is_err());
        assert!(open_external_url("cmd.exe").is_err());
        assert!(open_external_url(r"\\server\share\x").is_err());
    }

    #[test]
    fn test_is_system_dark_mode_does_not_panic() {
        let _ = is_system_dark_mode();
    }

    #[test]
    fn test_open_local_file_rejects_unsafe_extensions() {
        let dir = tempfile::TempDir::new().unwrap();
        let bat = dir.path().join("setup.bat");
        let ps1 = dir.path().join("script.ps1");
        let txt = dir.path().join("readme.txt");
        std::fs::write(&bat, "echo hi").unwrap();
        std::fs::write(&ps1, "Write-Host hi").unwrap();
        std::fs::write(&txt, "hello").unwrap();

        assert!(open_local_file(&bat).is_err());
        assert!(open_local_file(&ps1).is_err());
        assert!(open_local_file(Path::new(r"\\server\share\notes.txt")).is_err());
        assert!(open_local_file(&dir.path().join("missing.txt")).is_err());

        let forced_bad = vec!["bat".to_string(), "txt".to_string()];
        assert!(open_local_file_with_policy(&bat, true, &forced_bad).is_err());
        assert!(open_local_file_with_policy(&txt, false, &forced_bad).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn test_unix_sniff_strips_leading_html_comments() {
        assert_eq!(
            strip_leading_html_comments("<!-- innocuous --><svg xmlns='x'>"),
            "<svg xmlns='x'>"
        );
        assert_eq!(
            strip_leading_html_comments("<!-- a -->\n<!-- b --><html>"),
            "<html>"
        );
        assert_eq!(strip_leading_html_comments("<!-- unclosed"), "<svg");
        assert_eq!(
            strip_leading_html_comments("plain text note"),
            "plain text note"
        );

        let dir = tempfile::TempDir::new().unwrap();
        let disguised = dir.path().join("note.txt");
        std::fs::write(&disguised, b"<!-- comment --><svg></svg>").unwrap();
        assert!(!is_safe_unix_local_open_file(&disguised));
    }
}
