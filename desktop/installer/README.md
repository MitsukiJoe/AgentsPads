# Windows 安装包

正式安装位置可在首次安装时选择。安装器优先选择可用、安全、至少有 256 MB 空间的非 C 盘本地 NTFS 固定磁盘，多个候选按盘符顺序选择，默认目录为 `X:\AgentsPads`；排除系统盘、移动设备、USB/SD/MMC/iSCSI 连接及无法确认连接类型的磁盘。没有合适候选时使用 `%ProgramFiles%\AgentsPads`。用户仍可修改目录；手动选择也必须通过本地固定磁盘及目录保护检查。

开始菜单和桌面统一使用「AgentsPads」入口，直接运行安装目录中的 `agentspads.exe`。应用记住最近一次成功切换的普通或管理员模式，下次从同一入口按所选模式启动。安装包不会保存第二份日常运行程序，也不会在安装结束时从高权限安装器自动启动应用。

更新、重装及手动降级沿用原位置，不重新挑盘。安装位置页会显示原位置并锁定；`/DIR` 也不能绕过检查另装一份。若要换盘，先卸载正式程序再安装到新位置，普通用户数据不会随卸载删除。不会自动迁移磁盘位置或修改整盘、已有父目录的权限。

首次安装默认勾选「开机自动启动」和「创建桌面快捷方式」。「管理员启动 — 启用操控所有窗口的能力」默认不勾选。全新安装先初始化普通模式，再应用选择。重装回填现有设置，只写入实际改变的选项。无法读取的设置保持原样。桌面同名快捷方式的目标或参数不匹配时会保留。

「启动时最小化到托盘」属于应用内的个人设置，随开机启动生效，默认勾选。安装器不重置此选择。手动打开快捷方式可唤回同一实例，更新与权限切换仍会显示窗口。

权限切换成功后，单一入口记住手动启动方式。切回普通权限会保留已有管理员授权，并可选择同时将登录任务改为普通权限，默认保留原登录权限。设置页显示实际登录权限。普通模式下更新或修改登录任务需要系统授权。管理员启动通常只需当前账户授权一次，不能借用另一账户的凭据。

## 构建

需要 Windows x64、Rust MSVC 工具链及 [Inno Setup 6.5 或更新版本](https://jrsoftware.org/isdl.php)。在仓库根目录执行：

```powershell
$env:AGENTPAD_VERSION = '1.2.3'
$env:AGENTPAD_BUILD_ID = (git rev-parse HEAD).Trim()
$env:AGENTPAD_CHANNEL = 'stable'
cargo build --manifest-path desktop/Cargo.toml -p agentpad --release --target x86_64-pc-windows-msvc
./desktop/installer/build-windows-installer.ps1 -Version $env:AGENTPAD_VERSION -Executable desktop/target/x86_64-pc-windows-msvc/release/agentpad.exe
```

可以用 `-Compiler` 指定 `ISCC.exe`，用 `-OutputDirectory` 指定产物目录。默认输出 `desktop/installer/dist/agentspads-windows-x64-setup.exe`。脚本会检查 EXE 产品名、资源版本与安装包版本一致，并把载荷的 SHA-256 固定在安装包内，在复制后再次检查。

发布流程先签署 EXE，再用这份 EXE 构建安装包，最后签署安装包。Release 同时保留两个文件：

- `agentspads-windows-x64-setup.exe`：提供给用户安装、手动升级和手动降级。
- `agentspads-windows-x64.exe`：同一次构建的内置更新载荷，不作为另一份日常运行入口。

签名沿用 `WINDOWS_CERTIFICATE_PFX_BASE64` 和 `WINDOWS_CERTIFICATE_PASSWORD`。未配置时产物明确保持未签名；不会宣称已取得 SmartScreen 信誉。CI 的编译器固定为 Inno Setup 6.7.4，下载后核对 SHA-256 和 Authenticode 签名。

## 安装和卸载的约定

唯一安装位置由 64 位 `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AgentsPads.Managed.Stable_is1` 下的 `InstallLocation` 登记。安装器在写入和验证正式文件后，将这个产品专属登记键设为管理员所有，关闭权限继承，仅 SYSTEM/Administrators 可写、普通用户可读；保护失败就报告安装未完成。运行入口、计划任务、更新和权限切换都读取该登记位置，不另存一份普通启动路径。

`managed-install.json` 固定内容为 `{"schema":1,"product":"AgentsPads","channel":"stable"}`。只支持正式渠道，不会覆盖其他渠道的安装记录。目录不能使用相对路径、网络盘、SUBST 盘、链接或目录联接。所选目录及关键程序文件不能允许普通程序修改；父目录必须不能被普通程序替换或重定向。安装器只用原子创建方式保护新建的本产品目录，不修订既有目录或整盘权限；不安全的候选会跳过或明确拒绝。因此某台机器的 D 盘不可用时，可能默认选择 F 盘或系统 Program Files。

安装目录不能使用已有的无关非空文件夹。即使选择另一个磁盘，也会检查旧版固定计划任务及原 Program Files 目录，防止绕过旧版清理留下两份活跃程序。

首次安装先运行 `agentspads.exe --configure-normal-launch`。初始化失败会保留待修复标记、提示原因并返回非零退出码。重装时 `QueryState` 只读查询手动启动方式和登录任务的权限，向导单独核对桌面快捷方式。用户未改动登录开关时，不会重建登录任务。

首次复制正式 EXE 前，安装器在受保护安装目录写入 `launch-mode-initialization.pending`。只有普通模式初始化成功且该标记删除成功后，才继续可选的管理员配置；写入或删除失败都会明确报错。安装中断或初始化失败后，修复安装看到标记会继续初始化，正式程序也会提示先修复安装，避免按旧偏好启动。已有完整安装不会新建标记或重设模式。

选择管理员启动时，安装器运行 `agentspads.exe --configure-admin-launch`。新建或变更登录任务时运行 `agentspads.exe --configure-autostart <admin|normal|off>`。主程序核对账户与桌面用户一致，注册成功后才保存管理员偏好。设置失败时保留程序，提示失败的选项并返回非零退出码。

首次安装通过 `--initialize-firewall` 尝试添加本程序的专用网络、本地子网 TCP 9618 规则。重装、启动、切换权限及内置更新保留现有规则。旧版宽范围规则需要用户在配对页明确选择后才收窄。卸载时会核对标识、归属、程序和作用范围，无法确认时保留。

安装器只创建统一的「AgentsPads」快捷方式。安装文件校验、位置登记和旧更新归档成功后，检查原开始菜单中的 `AgentsPads（管理员）.lnk`：只有它仍指向本安装的正式 EXE、参数仍为 `--launch-admin` 时才删除，不删除同名但已被用户改作其他用途的快捷方式。无法检查或删除时明确提示手动清理，不把它静默标作完成。

卸载器在用户确认卸载后、删除程序前运行 `agentspads.exe --unregister-admin-launch`，清理本产品的受管理任务。命令失败则中止卸载，保留程序供修复或重试。卸载不会递归删除目录，保留用户设置、配对密钥、安装器备份和其他用户文件。

清理任务成功后，已登记的主程序在持有维护锁和更新锁时，按文件名和 SHA-256 核对 `updates` 里的更新助手、回滚备份及已恢复事务的失败文件。下载中断且尚无事务记录时，只清理与当前主程序完全相同的 `update-worker.exe`。未完成恢复、记录损坏、路径或权限异常时保留相关文件，不强制删除占用中的文件。小型更新记录和锁文件会保留。

`managed-install.json` 会随保留数据目录留下，便于以后原址重装时识别本产品数据；它不是权威安装位置登记，也不是可运行副本。卸载移除 HKLM 安装登记及正式程序后，这个标记不会使旧目录继续获得管理员启动能力。

主程序持有 `Global\AgentsPads.Managed.Running`，维护操作持有 `Global\AgentsPads.Managed.Maintenance`；安装和卸载同时检查两者，并在实际修改文件前复查。发现运行中的主程序时要求用户从托盘退出；关闭窗口只会隐藏，不算退出。安装器和卸载器持有 `Global\AgentsPads.Managed.Install`，维护期间阻止主程序重新启动和新的更新操作。额外文件锁由 Windows Restart Manager 检测，安装器只请求正常关闭，不强制结束程序、不自动重启，也不会安排重启后替换主程序。文件替换失败或校验失败时必须处理安装器的错误提示，不能把它视为完成了版本切换。

## 失败恢复

覆盖正式程序前，安装器在 `agentspads.exe.installer-backup` 不存在时保留当时的文件，保存失败则停止。已有备份不会被后续重装覆盖，因此它可能早于最近一次安装。该文件不注册为入口。应用内更新的恢复副本单独保存在 `updates` 目录。

安装中断或新版本无法启动时：

1. 退出所有 AgentsPads 进程。
2. 在安装位置（安装器重装页面可查看）检查 `agentspads.exe.installer-backup` 是否存在。
3. 用管理员权限把当前 `agentspads.exe` 改名留存，再将恢复备份复制为同目录的 `agentspads.exe`；已有任务和快捷方式仍指向这个固定位置。
4. 从「AgentsPads」入口启动，检查「关于」中的版本及当前权限。也可以重新运行已知可用版本的安装包。

这份安装备份不会自动判断新版本是否已就绪；应用内更新使用自己的就绪确认及回滚流程。安装完成不等于已经通过首次启动验收。

安装包确认所选程序文件完整后，会把旧的 `updates\transaction.json` 改名为带时间的历史记录，保留恢复文件，避免旧更新事务覆盖用户刚选择的版本。归档失败会明确报告安装未完成。

内置更新下载及验证完成后，使用 Windows 文件替换接口保留原程序，再验证新实例的实际文件哈希、账户、会话、权限、窗口响应和监听状态。确认成功后才提交；失败则恢复原文件与运行权限。更新恢复不替换任务授权或配对密钥。如果系统中断造成正式文件缺失，或文件权限、恢复文件本身损坏，运行已知可用版本的安装包修复；不会假报自动恢复成功。

更新成功后，更新助手同步 Windows「已安装的应用」中的版本号和安装器生成的名称。旧版 0.2.8 发起的首次更新仍使用旧助手。管理员模式会核对本次更新结果并补写版本，普通模式不会额外请求授权。若应用列表仍显示旧值，可以在「关于」查看运行版本，或用同版本安装包覆盖安装。

## 旧开发版清理

没有自动迁移。发现 `run_as_admin.txt`、`ordinary-exe-path.bin` 或没有安装记录的现存 EXE 时，安装器停止并保留原状。旧开发版的拥有者可手动处理：

1. 从托盘退出旧程序。
2. 在任务计划程序中删除 `AgentsPads Elevated` 和 `AgentsPads Elevated Autostart`。
3. 若存在，删除 `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AgentsPads.bat`。
4. 将 `%ProgramFiles%\AgentsPads` 改名留作备份，然后运行新安装包。普通用户数据无需删除；新管理员身份需要重新扫码配对。

## 验收边界

编译和运行 `test-install-location.ps1`、`test-firewall.ps1` 不会安装程序或改写系统规则。请在隔离测试环境验收以下流程。

1. 首次安装按默认选项启动，确认普通权限、登录任务与桌面入口。覆盖安装应保留手动权限和登录权限的不同组合。
2. 从管理员窗口的「关于」页点「更新到」按钮。记录安装登记位置、运行路径、权限、版本与文件指纹。更新后核对同一路径的文件等于所选构建，回滚副本等于更新前文件，新程序就绪后更新记录才变为 `Committed`。
3. 退出重开、切换权限、重新登录均应启动相同构建。切回普通模式分别测试是否勾选同步登录权限。
4. 检查取消授权、下载中断、文件占用和新版本未就绪时的恢复。另测手动降级、不同账户与会话隔离、旧快捷方式、定制规则及卸载清理。

`test-install-location.ps1` 可在 Windows PowerShell 5.1 中运行，覆盖目录语法、安全描述符、候选盘选择、既有位置优先、禁止另装一份及升级状态回填解析。它不修改文件、任务或注册表；不能替代高权限实际安装、目录创建及登记保护后的启动验收。`validate-install-root.ps1` 的 `Select`/`Validate`/`QueryState` 为只读模式，`Prepare` 创建受保护目录，`ProtectRegistration` 只保护上述产品登记键。

简体中文语言文件来自 [Inno Setup 官方翻译](https://jrsoftware.org/files/istrans/)中 Zhenghan Yang 维护的翻译，保留原作者标识；对应许可见 [LICENSE-Inno-Setup.txt](languages/LICENSE-Inno-Setup.txt)。
