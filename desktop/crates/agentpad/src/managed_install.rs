#![cfg(windows)]

use std::path::{Path, PathBuf};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW, QueryDosDeviceW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetKeySecurity, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_SAM_FLAGS, REG_SZ,
    RRF_NOEXPAND, RRF_RT_REG_SZ, RRF_ZEROONFAILURE,
};

const REGISTRATION_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AgentsPads.Managed.Stable_is1";

struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub fn registered_directory() -> Result<PathBuf, String> {
    let key = registration_key(KEY_READ)?;
    parse_directory(&registration_text(&key, w!("InstallLocation"))?)
}

fn registration_key(access: REG_SAM_FLAGS) -> Result<RegistryKey, String> {
    let mut raw = HKEY::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(REGISTRATION_KEY),
            None,
            access | KEY_WOW64_64KEY,
            &mut raw,
        )
    }
    .ok()
    .map_err(|_| "找不到正式安装位置，请使用安装包安装或修复")?;
    let key = RegistryKey(raw);
    let flags = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut size = 0;
    let result = unsafe { RegGetKeySecurity(key.0, flags, None, &mut size) };
    if result != ERROR_INSUFFICIENT_BUFFER || size == 0 || size > 65_536 {
        return Err("无法验证安装位置记录的权限，请使用安装包修复".into());
    }
    let mut descriptor = vec![0u32; (size as usize).div_ceil(4)];
    unsafe {
        RegGetKeySecurity(
            key.0,
            flags,
            Some(PSECURITY_DESCRIPTOR(descriptor.as_mut_ptr().cast())),
            &mut size,
        )
    }
    .ok()
    .map_err(|_| "无法读取安装位置记录的权限")?;
    crate::managed_tasks::validate_registry_descriptor(PSECURITY_DESCRIPTOR(
        descriptor.as_mut_ptr().cast(),
    ))
    .map_err(|_| "安装位置记录的权限不安全，请使用安装包修复")?;

    Ok(key)
}

fn registration_text(key: &RegistryKey, name: PCWSTR) -> Result<String, String> {
    let mut buffer = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    unsafe {
        RegGetValueW(
            key.0,
            None,
            name,
            RRF_NOEXPAND | RRF_RT_REG_SZ | RRF_ZEROONFAILURE,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .map_err(|_| "安装位置记录无效，请使用安装包修复")?;
    let units = bytes as usize / 2;
    if !bytes.is_multiple_of(2) || units < 2 || units > buffer.len() || buffer[units - 1] != 0 {
        return Err("安装位置记录无效，请使用安装包修复".into());
    }
    String::from_utf16(&buffer[..units - 1]).map_err(|_| "安装登记内容编码无效".into())
}

fn updated_caption(name: &str, previous: &str, next: &str) -> Option<String> {
    let prefix = name.strip_suffix(previous)?;
    let suffix = prefix.strip_prefix("AgentsPads")?;
    (previous != next && matches!(suffix, " 版本 " | " version "))
        .then(|| format!("{prefix}{next}"))
}

/// 更新器只改“已安装的应用”中的显示信息。复用安装登记的权限检查，并在同一
/// 句柄上核对正式路径，不创建新键，不修改卸载命令、启动方式或安装位置。
pub(super) fn sync_display_version(executable: &Path, version: &str) -> Result<(), String> {
    let key = registration_key(KEY_READ | KEY_SET_VALUE)?;
    let dir = parse_directory(&registration_text(&key, w!("InstallLocation"))?)?;
    if dir.join("agentspads.exe") != executable {
        return Err("安装目录与已更新的程序不一致".into());
    }
    let current = registration_text(&key, w!("DisplayVersion"))?;
    if current == version {
        return Ok(());
    }
    let set = |name: PCWSTR, text: &str| {
        let data: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        unsafe { RegSetValueExW(key.0, name, None, REG_SZ, Some(&data)) }
            .ok()
            .map_err(|_| "未能同步 Windows 应用列表的显示版本".to_string())
    };
    // Inno Setup 默认把版本也写进名称。其他命名格式保持原样。
    if let Ok(name) = registration_text(&key, w!("DisplayName")) {
        if let Some(caption) = updated_caption(&name, &current, version) {
            set(w!("DisplayName"), &caption)?;
        }
    }
    set(w!("DisplayVersion"), version)
}

fn parse_directory(text: &str) -> Result<PathBuf, String> {
    let text = text.trim_end_matches('\\');
    let bytes = text.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
        || text.contains(['/', '"', '%', '\0', '\n', '\r'])
        || text.contains("$(")
        || text[2..].contains(':')
        || text[3..].split('\\').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || part.ends_with(['.', ' '])
                || part.contains(['<', '>', '|', '?', '*'])
                || reserved_component(part)
        })
    {
        return Err("安装路径必须是本地磁盘上的独立文件夹，请使用安装包修复".into());
    }
    Ok(PathBuf::from(text))
}

fn reserved_component(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

pub fn validate_parent_directories(directory: &Path) -> Result<(), String> {
    let volume = directory.ancestors().last().ok_or("安装磁盘无效")?;
    let wide = HSTRING::from(volume.as_os_str());
    if unsafe { GetDriveTypeW(&wide) } != 3 {
        return Err("安装磁盘不可用，请连接原本的本地磁盘后重试".into());
    }
    let letter = volume
        .to_str()
        .ok_or("安装磁盘无效")?
        .trim_end_matches('\\');
    let mut device = [0u16; 1024];
    let count = unsafe { QueryDosDeviceW(&HSTRING::from(letter), Some(&mut device)) };
    if count == 0 || count as usize > device.len() {
        return Err("无法验证安装磁盘的位置".into());
    }
    let length = device.iter().position(|v| *v == 0).unwrap_or(device.len());
    if !is_direct_volume(&String::from_utf16_lossy(&device[..length])) {
        return Err("安装位置不能使用替代盘符或映射目录，请选择本地磁盘".into());
    }
    let mut filesystem = [0u16; 32];
    unsafe { GetVolumeInformationW(&wide, None, None, None, None, Some(&mut filesystem)) }
        .map_err(|_| "无法读取安装磁盘")?;
    let length = filesystem
        .iter()
        .position(|v| *v == 0)
        .unwrap_or(filesystem.len());
    if !String::from_utf16_lossy(&filesystem[..length]).eq_ignore_ascii_case("NTFS") {
        return Err("正式程序需要安装在支持权限保护的 NTFS 磁盘".into());
    }
    for ancestor in directory.ancestors().skip(1) {
        crate::managed_tasks::validate_install_ancestor(ancestor, ancestor == volume)?;
    }
    Ok(())
}

fn is_direct_volume(device: &str) -> bool {
    device
        .strip_prefix(r"\Device\HarddiskVolume")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_apps_caption_only_replaces_the_installers_trailing_version() {
        for prefix in ["AgentsPads 版本 ", "AgentsPads version "] {
            assert_eq!(
                updated_caption(&format!("{prefix}0.2.8"), "0.2.8", "0.2.9"),
                Some(format!("{prefix}0.2.9"))
            );
            assert_eq!(
                updated_caption(&format!("{prefix}0.2.9"), "0.2.9", "0.2.8"),
                Some(format!("{prefix}0.2.8"))
            );
        }
        for name in [
            "AgentsPads",
            "自定义 版本 0.2.8",
            "AgentsPads 版本 0.2.8 定制",
            "AgentsPads 0.2.8",
            "AgentsPads 版本 0.2.6",
        ] {
            assert_eq!(updated_caption(name, "0.2.8", "0.2.9"), None);
        }
        assert_eq!(
            updated_caption("AgentsPads 版本 0.2.9", "0.2.9", "0.2.9"),
            None
        );
    }

    #[test]
    fn preserves_registered_non_system_and_unicode_locations() {
        for path in [
            r"F:\AgentsPads",
            r"E:\应用\AgentsPads",
            r"C:\Program Files\AgentsPads",
        ] {
            assert_eq!(
                parse_directory(&format!("{path}\\")).unwrap(),
                PathBuf::from(path)
            );
        }
    }

    #[test]
    fn rejects_ambiguous_redirected_or_expandable_locations() {
        for path in [
            r"F:\",
            r"F:AgentsPads",
            r"\AgentsPads",
            r"\\server\app",
            r"\\?\C:\app",
            r"C:\app\..\other",
            r"C:\app\.\other",
            r"C:\\app",
            r"C:\app.",
            r"C:\app ",
            r"C:\app:stream",
            r"C:\%TEMP%\app",
            r"C:\$(Arg0)\app",
            r"C:/app",
            r"C:\NUL\app",
            r"C:\con.txt\app",
            r"C:\COM1\app",
            "C:\\app\0suffix",
        ] {
            assert!(parse_directory(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn substituted_directories_cannot_receive_volume_root_permissions() {
        assert!(is_direct_volume(r"\Device\HarddiskVolume12"));
        for value in [
            r"\??\D:\user-directory",
            r"\Device\HarddiskVolume12\user-directory",
            r"\Device\Mup\server\share",
            r"\Device\HarddiskVolume",
            "",
        ] {
            assert!(!is_direct_volume(value), "{value}");
        }
    }
}
