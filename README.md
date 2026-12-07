# voidclient

**Anyinstaller Protocol (AIP) v1 官方客户端 · Rust + Rune**

`voidclient` 现在是使用 [Rune](https://github.com/anomalyco/rune) 和 Rust 完全重写的原生安装界面进程。界面、布局、动画、文字与绘制均由 Rune 自绘，不再依赖 Python、Qt、QML 或 PyInstaller。

- 平台：Windows 10/11 x64
- 协议：AIP v1
- UI：Rune（固定 `dev` revision）
- 语言：简体中文 / English
- 许可证：MPL-2.0

## 功能

1. 自动按系统语言选择简体中文或 English。
2. 在同一窗口内完成：
   - 安装语言选择；
   - 读取 `appId` / `version` / `versionCode`，显示全新安装、升级、重装或降级状态；
   - 安装路径编辑与内置目录选择器；
   - 开始菜单文件夹开关；
   - 桌面快捷方式开关。
3. 可发送 `queryInstallState` 并展示 `installState` 返回的已安装版本和目标版本。
4. 点击“开始安装/升级”后切换到实时进度页。
5. 接收 `installProgress`，显示阶段、百分比和可选字节进度。
6. 接收带 `operation` 的 `installFinished` 后显示安装、升级、重装或降级结果。
7. 点击“完成”后发送 `readyToExit`，等待写入成功后退出。
8. 后台不可用、连接断开或协议错误时显示可收尾的致命错误页。

## 构建

要求：

- Windows 10/11 x64
- Rust stable（MSVC toolchain）
- Visual Studio C++ Build Tools
- Git 与网络访问（首次构建下载 Rune 和 crates）

```powershell
.\build.ps1
```

输出：

```text
dist\client\client.exe
```

Rune 将字体、着色器和运行时资源编译进可执行文件，因此新客户端是单文件产物，不需要 `assets\` 目录。旧版 PySide6 构建留下的 `dist\client\assets` 不会被新客户端读取，打包前可以忽略或手动清理。

## 开发运行

`config.toml` 从当前工作目录读取。仓库内的 `dev/config.toml` 仅用于开发和无头截图：

```powershell
$env:VOIDCLIENT_PACKAGE_ROOT = (Resolve-Path .\dev).Path
cargo run -- --aip-pipe-name aip-0123456789abcdef0123456789abcdef-client
```

仅查看 UI 时可以跳过管道连接：

```powershell
$env:VOIDCLIENT_PREVIEW = "1"
$env:VOIDCLIENT_PACKAGE_ROOT = (Resolve-Path .\dev).Path
cargo run -- --aip-pipe-name aip-0123456789abcdef0123456789abcdef-client
```

正式运行时必须由 stub 传入：

```text
client.exe --aip-pipe-name aip-<32-to-128-hex>-client
```

## 无头验收

Rune 的 debug 构建支持确定性无头渲染：

```powershell
$env:VOIDCLIENT_PACKAGE_ROOT = (Resolve-Path .\dev).Path
$pipe = "aip-0123456789abcdef0123456789abcdef-client"

foreach ($scene in "language", "setup", "upgrade", "installing", "success", "failure", "fatal", "picker") {
    cargo run -- --aip-pipe-name $pipe --snap "target/shots/$scene.png" --scene $scene
}
```

## 测试

```powershell
cargo fmt --all -- --check
cargo test
cargo check
```

测试覆盖：

- AIP 分帧、拆分读取、消息校验与序列化；
- 配置解析、环境变量展开与资源路径安全；
- 目录列表和父目录计算；
- 真实 Windows 命名管道端到端往返；
- 进度格式化、语言选择、设置开关与目录选择器交互；
- `queryInstallState` / `installState` 解析和升级场景渲染。

## 目录

| 路径 | 用途 |
| --- | --- |
| `src/aip.rs` | AIP v1 帧缓冲、TOML 消息解析与发送序列化 |
| `src/config.rs` | `config.toml`、环境变量和包内资源安全解析 |
| `src/transport.rs` | Windows 命名管道连接与同步 I/O |
| `src/worker.rs` | 后台管道线程、进度、完成和 `readyToExit` |
| `src/folders.rs` | 安装路径规范化与目录浏览 |
| `src/ui.rs` | Rune 状态机、全部页面、动画和目录选择器 |
| `src/main.rs` | 启动、Rune 窗口配置、主题与致命错误对话框 |
| `dev/config.toml` | 本地开发和截图用示例配置 |

## 安全与兼容

- 命名管道只接受 `aip-<32-to-128-hex>-client`。
- 使用 `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` 打开管道。
- 启动时设置 `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`，避免从会话目录加载 DLL。
- 管道使用 overlapped I/O，并对读写设置 30 秒超时。
- `VOIDCLIENT_PACKAGE_ROOT`、截图和 preview 环境变量只在 debug 构建中生效。
- 管道读取在后台线程执行，UI 线程不阻塞。
- 帧大小限制为 1 MiB；拒绝 BOM、NUL、非法 UTF-8 和非法 TOML。
- `installProgress` 是建议性消息；`installFinished` 决定最终结果。
- 配置和包内图片只允许从当前会话包根目录读取，拒绝绝对路径、`..`、ADS、设备名和 reparse point。
- 不执行 shell、不启动 payload、不联网。

## Rune 版本

Rune 仍处于 pre-release。`Cargo.toml` 固定到：

```text
f93467ec2b85322bff24caf0b2c71321538c8eca
```

升级 Rune 时，`rune` 依赖和全部 `[patch.crates-io]` 必须使用同一个仓库、同一个 revision，并使用 `--locked` 重新构建。

## 旧版源码

仓库中仍保留原有 Python/PySide6 源码用于对照，但它们不参与构建、不会被复制到 `dist/client`，也不属于新客户端运行时。新实现以 `Cargo.toml`、`src/` 和 `build.ps1` 为准。
