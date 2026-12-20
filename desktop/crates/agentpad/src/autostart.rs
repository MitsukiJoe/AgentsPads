use std::path::{Path, PathBuf};

#[cfg(not(windows))]
const PREFERENCE_FILE: &str = "autostart.txt";

/// 同步用户 Startup 项。提权进程不碰用户目录，直接返回。
/// 管理员模式下开机启动由计划任务的登录触发负责，Startup 里的旧项要撤掉，免得重复启动。
#[cfg(not(windows))]
pub fn apply() {
    if !available() || this_process_elevated() {
        return;
    }
    let want = !admin_mode() && read_preference(&preference_path());
    if sync_system(want).is_err() {
        crate::logutil::write("autostart apply failed");
    }
}

#[cfg(windows)]
pub fn apply() {}

#[cfg(all(windows, test))]
#[test]
fn login_permissions_are_independent_and_read_errors_are_not_off() {
    assert_eq!(State::from_query(Ok(None)), State::Off);
    assert_eq!(State::from_query(Ok(Some(false))), State::Normal);
    assert_eq!(State::from_query(Ok(Some(true))), State::Admin);
    assert_eq!(
        State::from_query(Err("任务读取失败".into())),
        State::Unknown
    );
    assert!(State::Admin.offer_normal_login(false));
    assert!(!State::Admin.offer_normal_login(true));
    for state in [
        State::Unavailable,
        State::Unknown,
        State::Off,
        State::Normal,
    ] {
        assert!(!state.offer_normal_login(false));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unavailable,
    Off,
    Normal,
    #[cfg(windows)]
    Admin,
    #[cfg(windows)]
    Unknown,
}

impl State {
    pub fn enabled(self) -> bool {
        match self {
            Self::Normal => true,
            #[cfg(windows)]
            Self::Admin => true,
            _ => false,
        }
    }

    #[cfg(windows)]
    fn from_query(mode: Result<Option<bool>, String>) -> Self {
        match mode {
            Ok(None) => Self::Off,
            Ok(Some(false)) => Self::Normal,
            Ok(Some(true)) => Self::Admin,
            Err(_) => Self::Unknown,
        }
    }

    #[cfg(windows)]
    pub fn offer_normal_login(self, target_admin: bool) -> bool {
        !target_admin && self == Self::Admin
    }

    pub fn description(self) -> &'static str {
        #[cfg(windows)]
        match self {
            Self::Off => "开启后，登录时将使用当前权限启动",
            Self::Normal => "登录时以普通权限启动",
            Self::Admin => "登录时以管理员权限启动",
            Self::Unknown => "无法读取登录启动权限",
            Self::Unavailable => "仅安装版支持开机启动",
        }
        #[cfg(not(windows))]
        {
            "登录系统时自动启动 AgentsPads"
        }
    }
}

fn tray_path() -> PathBuf {
    // 手动权限和登录权限可以不同，这个选择始终跟随当前登录用户。
    crate::identity::fixed_user_data_dir().join("start-in-tray.txt")
}

fn read_tray_at(path: &Path) -> bool {
    // 只有第一次使用才默认收起。文件损坏、被重定向或读不到时显示主窗口。
    match std::fs::symlink_metadata(path) {
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
        Ok(meta) if !meta.is_file() || meta.len() > 5 => return false,
        _ => {}
    }
    #[cfg(windows)]
    {
        crate::elevation::read_small(path, 5).as_deref() == Some(b"true")
    }
    #[cfg(not(windows))]
    {
        std::fs::read(path).is_ok_and(|bytes| bytes == b"true")
    }
}

fn save_tray_at(path: &Path, enabled: bool) -> std::io::Result<()> {
    let value = if enabled { "true" } else { "false" };
    #[cfg(windows)]
    {
        crate::launch_mode::save_bytes(path, value.as_bytes())
    }
    #[cfg(not(windows))]
    {
        sync_entry(path, value, true)
    }
}

pub fn tray_preference() -> bool {
    read_tray_at(&tray_path())
}

pub fn set_tray_preference(enabled: bool) -> Result<(), String> {
    if !state().enabled() {
        return Err("请先开启开机启动".into());
    }
    #[cfg(windows)]
    {
        crate::elevation::remember_tray_preference(enabled)
    }
    #[cfg(not(windows))]
    {
        save_tray_at(&tray_path(), enabled).map_err(|_| "未能保存启动时的窗口设置".to_owned())
    }
}

#[cfg(windows)]
pub(crate) fn write_tray_preference(enabled: bool) -> Result<(), String> {
    let path = tray_path();
    crate::elevation::validate_preference_path(&path)?;
    save_tray_at(&path, enabled).map_err(|_| "未能保存启动时的窗口设置".to_owned())
}

#[cfg(windows)]
fn is_login(mode: State, args: &[&str], admin_login: impl FnOnce() -> bool) -> bool {
    match (mode, args) {
        (State::Normal, ["--login-startup"]) => true,
        // 已授权的两种管理员启动都用 --elevated。仅登录任务的实际进程可以隐藏。
        (State::Admin, ["--elevated"]) => admin_login(),
        _ => false,
    }
}

pub fn login_launch() -> bool {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [arg] = args.as_slice() else { return false };
    #[cfg(windows)]
    {
        matches!(arg.as_str(), "--login-startup" | "--elevated")
            && is_login(state(), &[arg], crate::managed_tasks::current_admin_login)
    }
    #[cfg(not(windows))]
    {
        arg == "--login-startup" && state().enabled()
    }
}

pub fn hide_on_login(login: bool, preference: bool, tray_available: bool) -> bool {
    login && preference && tray_available
}

pub fn state() -> State {
    if !available() {
        return State::Unavailable;
    }
    #[cfg(windows)]
    {
        State::from_query(crate::managed_tasks::login_startup_mode())
    }
    #[cfg(not(windows))]
    {
        if read_preference(&preference_path()) {
            State::Normal
        } else {
            State::Off
        }
    }
}

pub fn set_enabled(enabled: bool) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        crate::elevation::set_login_autostart(enabled).map_err(std::io::Error::other)
    }
    #[cfg(not(windows))]
    {
        if !available() {
            return Err(std::io::Error::other("autostart requires the packaged app"));
        }
        sync_system(enabled)?;
        let path = preference_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, enabled.to_string())
    }
}

#[cfg(not(windows))]
fn this_process_elevated() -> bool {
    crate::elevation::is_elevated()
}

#[cfg(not(windows))]
fn admin_mode() -> bool {
    false
}

/// 偏好留在普通用户目录。提权进程只读这个布尔值，写入被 `edits_allowed` 拒绝。
#[cfg(not(windows))]
fn preference_path() -> PathBuf {
    let dir = if this_process_elevated() {
        crate::identity::fixed_user_data_dir()
    } else {
        crate::identity::data_dir()
    };
    dir.join(PREFERENCE_FILE)
}

pub fn available() -> bool {
    #[cfg(windows)]
    {
        crate::elevation::installed()
    }
    #[cfg(not(windows))]
    {
        running_from_app_bundle()
    }
}

#[cfg(any(not(windows), test))]
fn read_preference(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 8 {
        return false;
    }
    std::fs::read_to_string(path).is_ok_and(|value| value.trim() == "true")
}

#[cfg(any(not(windows), test))]
fn sync_entry(path: &Path, contents: &str, enabled: bool) -> std::io::Result<()> {
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, contents)
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(not(windows))]
fn sync_system(enabled: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    {
        let app = app_bundle_for_exe(&exe).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "autostart requires the packaged app",
            )
        })?;
        let path = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
            .join("Library/LaunchAgents/app.agentspads.plist");
        sync_entry(&path, &macos_plist(&app), enabled)
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA").ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA is unavailable")
        })?;
        let path = PathBuf::from(appdata)
            .join("Microsoft/Windows/Start Menu/Programs/Startup/AgentsPads.bat");
        sync_entry(&path, &windows_startup_bat(&exe), enabled)
    }
}

#[cfg(any(not(windows), test))]
pub(crate) fn app_bundle_for_exe(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_path_buf)
}

pub(crate) fn running_from_app_bundle() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::env::current_exe()
            .ok()
            .and_then(|exe| app_bundle_for_exe(&exe))
            .is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(any(not(windows), test))]
fn macos_plist(app: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>app.agentspads</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/bin/open</string>
    <string>-g</string>
    <string>{}</string>
    <string>--args</string>
    <string>--login-startup</string>
  </array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
        app.to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "agentpad-autostart-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ))
    }

    #[test]
    fn preference_defaults_off() {
        let path = temp_path("preference");
        assert!(!read_preference(&path));
        std::fs::write(&path, "true").unwrap();
        assert!(read_preference(&path));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn tray_preference_defaults_on_and_round_trips_without_touching_autostart() {
        let dir = temp_path("tray");
        let file = dir.join("start-in-tray.txt");
        let enabled = dir.join("autostart.txt");
        assert!(read_tray_at(&file));
        save_tray_at(&file, false).unwrap();
        assert!(!read_tray_at(&file));
        assert!(!enabled.exists());
        std::fs::write(&enabled, "true").unwrap();
        save_tray_at(&file, true).unwrap();
        assert!(read_tray_at(&file));
        assert!(read_preference(&enabled));
        std::fs::write(&file, "invalid").unwrap();
        assert!(!read_tray_at(&file));
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_file(&enabled).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn tray_only_hides_a_login_launch_when_both_options_and_tray_are_available() {
        for startup in [true, false] {
            for tray in [true, false] {
                for icon in [true, false] {
                    assert_eq!(hide_on_login(startup, tray, icon), startup && tray && icon);
                }
            }
        }
        assert!(State::Normal.enabled());
        assert!(!State::Off.enabled());
        assert!(!State::Unavailable.enabled());
    }

    #[cfg(windows)]
    #[test]
    fn tray_respects_legacy_admin_login_without_hiding_manual_launch_or_handoff() {
        let check = |mode, args: &[&str], matched| is_login(mode, args, || matched);
        for mode in [
            State::Admin,
            State::Normal,
            State::Off,
            State::Unknown,
            State::Unavailable,
        ] {
            for args in [
                &[][..],
                &["--launch-admin"],
                &["--ready-challenge", "nonce"],
                &["--ready-challenge", "nonce", "--elevated"],
                &["--elevated", "--ready-challenge", "nonce"],
                &["--login-startup", "extra"],
            ] {
                assert!(!check(mode, args, true));
            }
            assert!(!check(mode, &["--elevated"], false));
            assert_eq!(check(mode, &["--elevated"], true), mode == State::Admin);
            assert_eq!(
                check(mode, &["--login-startup"], true),
                mode == State::Normal
            );
        }
        assert!(!is_login(State::Admin, &[], || panic!(
            "manual launch must not query running tasks"
        )));
    }

    #[test]
    fn entry_file_follows_toggle() {
        let path = temp_path("entry");
        sync_entry(&path, "startup", true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "startup");
        sync_entry(&path, "startup", false).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn finds_macos_app_bundle_from_executable() {
        let exe = std::path::Path::new("/Applications/AgentsPads.app/Contents/MacOS/agentpad");
        assert_eq!(
            app_bundle_for_exe(exe),
            Some(std::path::PathBuf::from("/Applications/AgentsPads.app")),
        );
        assert_eq!(
            app_bundle_for_exe(std::path::Path::new("/tmp/agentpad")),
            None,
        );
    }

    #[test]
    fn macos_plist_opens_app_bundle() {
        let body = macos_plist(std::path::Path::new("/Applications/AgentsPads.app"));
        assert!(body.contains("<string>/usr/bin/open</string>"));
        assert!(body.contains("<string>-g</string>"));
        assert!(body.contains("<string>/Applications/AgentsPads.app</string>"));
        assert!(body.contains("<string>--args</string>"));
        assert!(body.contains("<string>--login-startup</string>"));
        let escaped = macos_plist(Path::new("/A & B/<test>.app"));
        assert!(escaped.contains("<string>/A &amp; B/&lt;test&gt;.app</string>"));
    }
}
