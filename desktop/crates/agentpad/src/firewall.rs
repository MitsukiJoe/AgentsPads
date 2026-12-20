//! 防火墙检查与窗口刷新分开，防止 Windows 策略服务拖慢关闭、更新或权限交接。
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::elevation;
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unmanaged,
    Ready,
    Missing,
    Disabled,
    Legacy,
    Block,
    Custom,
    Policy,
    Outside,
    Unknown,
}

impl State {
    pub fn notice(self) -> (&'static str, &'static str) {
        match self {
            Self::Missing | Self::Disabled => ("未启用专用网络规则", "允许同一专用局域网的手机连接此程序的 TCP 9618 端口。不会放行整个公用网络。"),
            Self::Legacy => ("发现旧版防火墙规则", "这条规则允许所有网络访问 TCP 9618。收窄后会用专用网络、本地子网规则替换它。使用热点或跨网段连接时可先保留。"),
            Self::Block => ("存在入站阻止规则", "请在 Windows 防火墙中检查该程序的 TCP 9618 阻止规则。应用会保留你的设置。"),
            Self::Custom => ("检测到自定义防火墙规则", "已保留现有规则。连接失败时，请在 Windows 防火墙中核对安装路径、TCP 9618 和手机地址。"),
            Self::Policy => ("系统策略限制了本地规则", "请检查 Windows 防火墙策略，或联系设备管理员。"),
            Self::Outside => ("此网络可能不在放行范围内", "使用公用热点、Tailscale 或跨网段连接时，可在高级防火墙中只为这台手机的 IP 添加此程序的 TCP 9618 入站规则。"),
            _ => ("无法确认防火墙设置", "请检查 Windows 防火墙服务后重试。当前规则未自动更改。"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Inspect,
    Install,
    Repair,
    Restrict,
    Remove,
}

fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 1024];
    let n = unsafe {
        windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buffer))
    } as usize;
    if n == 0 || n >= buffer.len() {
        return Err("无法定位 Windows 系统目录".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..n])))
}

// 调用系统自带的 NetSecurity。脚本随 EXE 编译，路径/IP 只作为数据传递。
// 不从安装目录或用户目录搜索脚本、模块，也不根据显示名批量删除。
fn run(program: &Path, action: Action, ip: &str) -> Result<State, String> {
    let system = system_directory()?;
    let ps = system.join(r"WindowsPowerShell\v1.0");
    let script = concat!(
        include_str!("firewall.ps1"),
        "\nInvoke-AgentsPadsFirewall $env:AGENTSPADS_FW_PROGRAM $env:AGENTSPADS_FW_MODE\n"
    );
    let mut child = Command::new(ps.join("powershell.exe"))
        .current_dir(&system)
        .env("PSModulePath", ps.join("Modules"))
        .env("AGENTSPADS_FW_PROGRAM", program)
        .env("AGENTSPADS_FW_MODE", format!("{action:?}"))
        .env("AGENTSPADS_FW_IP", ip)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动系统防火墙检查")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("检查防火墙超时，请重新检查实际规则".into());
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err("无法确认 Windows 防火墙规则，请检查系统策略或安全软件".into());
    }
    Ok(match String::from_utf8_lossy(&result.stdout).trim() {
        "ready" | "removed" => State::Ready,
        "missing" => State::Missing,
        "disabled" => State::Disabled,
        "legacy" => State::Legacy,
        "block" => State::Block,
        "custom" => State::Custom,
        "policy" => State::Policy,
        "outside" => State::Outside,
        _ => State::Unknown,
    })
}

pub fn apply(action: Action) -> Result<(), String> {
    if !elevation::is_elevated() || !elevation::installed() {
        return Err("请从安装位置授权更改防火墙".into());
    }
    let state = run(&elevation::validate_install()?, action, "")?;
    if state != State::Ready {
        return Err(state.notice().0.into());
    }
    Ok(())
}

type Outcome = (State, Option<String>);

#[derive(Default)]
pub struct Monitor {
    pub state: Option<State>,
    pub error: Option<String>,
    pending: Option<mpsc::Receiver<Outcome>>,
    refresh: bool,
    dismissed: bool,
}

impl Monitor {
    pub fn new() -> Self {
        let dismissed = Self::flag().is_some_and(|path| path.is_file());
        Self {
            dismissed,
            ..Default::default()
        }
    }

    fn flag() -> Option<PathBuf> {
        crate::identity::runtime_dir().map(|dir| dir.join("firewall-legacy-kept"))
    }

    pub fn keep_legacy(&mut self) {
        self.dismissed = true;
        if let Some(flag) = Self::flag() {
            let _ = std::fs::File::create_new(flag);
        }
    }

    pub fn check_again(&mut self) {
        self.dismissed = false;
        self.invalidate();
    }

    pub fn needs_attention(&self) -> bool {
        match self.state {
            None | Some(State::Ready | State::Unmanaged) => false,
            Some(State::Legacy) => !self.dismissed,
            _ => true,
        }
    }

    // 网卡连续变化合并成一次复查；不在一秒一次的进程交接监视器中执行系统查询。
    pub fn invalidate(&mut self) {
        self.refresh = true;
    }

    pub fn poll(&mut self, ctx: &egui::Context, visible: bool, ip: &str) {
        if let Some(rx) = &self.pending {
            let outcome = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => (State::Unknown, None),
                Ok(value) => value,
            };
            self.pending = None;
            self.state = Some(outcome.0);
            self.error = outcome.1;
        }
        if visible && (self.refresh || self.state.is_none()) {
            self.start(ctx, ip, Action::Inspect);
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(&mut self, ctx: &egui::Context, ip: &str, action: Action) {
        if self.pending.is_some() {
            return;
        }
        self.refresh = false;
        self.error = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        let ip = ip.to_owned();
        std::thread::spawn(move || {
            let error = match action {
                Action::Repair | Action::Restrict => elevation::repair_firewall(action).err(),
                _ => None,
            };
            let state = if elevation::installed() {
                elevation::validate_install()
                    .and_then(|exe| run(&exe, Action::Inspect, &ip))
                    .unwrap_or(State::Unknown)
            } else if std::env::current_exe().is_ok_and(|exe| {
                exe.file_name()
                    .is_some_and(|name| !name.eq_ignore_ascii_case("agentspads.exe"))
            }) {
                State::Unmanaged
            } else {
                // 安装位置或权限读取失败，不能显示为已允许。
                State::Unknown
            };
            let _ = tx.send((state, error));
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "read-only Windows NetSecurity integration check"]
    fn inspect_installed_firewall_without_writing() {
        let program = elevation::installed_executable().unwrap();
        let state = run(&program, Action::Inspect, "").unwrap();
        eprintln!("Firewall policy: {state:?}");
        assert_ne!(state, State::Unknown);
        assert_eq!(
            run(
                &program.with_file_name("nonexistent-verify-only.exe"),
                Action::Inspect,
                ""
            )
            .unwrap(),
            State::Missing
        );
    }
}
