# voidclient

**Anyinstaller Protocol (AIP) v1 官方客户端 / Official RinUI-based AIP v1 client**

`voidclient` 是 Anyinstaller 的安装界面进程。界面完全使用 [Rin-UI](https://github.com/RinLit-233-shiroko/Rin-UI) 的 `FluentWindowBase`、`ComboBox`、`SettingCard`、`TextField`、`Switch`、`Button` 和 `ProgressBar` 组件构建。

- 平台：Windows 10/11 x64
- 协议：AIP v1
- UI：PySide6 / Qt Quick / RinUI 0.5.0
- 许可证：MPL-2.0

## 流程

1. 选择界面语言：简体中文或 English。
2. 在同一安装界面中确认：
   - 安装路径；
   - 是否创建开始菜单文件夹；
   - 是否创建桌面快捷方式。
3. 点击“开始安装”后，界面切换到实时进度视图。
4. 后端通过 `installProgress` 消息发送阶段、百分比和可选字节进度。
5. 收到 `installFinished` 后显示成功或失败结果。
6. 用户点击“完成”后发送 `readyToExit`，stub 结束会话。

如果 backend 是旧版本、不发送 `installProgress`，界面会自动保持不确定进度，不影响安装。

## 构建

要求：

- Windows 10/11 x64
- Python 3.12
- `uv`
- 网络访问用于首次安装 PySide6、RinUI 和 PyInstaller

```powershell
.\build.ps1
```

输出：

```text
dist\client\
├─ client.exe
└─ assets\                 # Python / Qt / PySide6 / RinUI / QML 运行时
```

打包时：

1. 将 `dist\client\client.exe` 复制为 packager 构建目录的 `build\client.exe`。
2. 将 `dist\client\assets` 合并进 `build\assets`。

最终发布物仍然是单个 `foo.exe`：packager 会把这些运行时文件嵌入 AIP 包，stub 会把它们释放到会话根目录。`client.exe` 直接查找同级的 `assets`，不会在启动时向 `%TEMP%` 自解压，因此能在 AIP 的 30 秒连接限制内启动。根目录 `band.ico` 用于 PyInstaller 可执行文件图标；未配置应用图标时，packager 会注入统一的 Anyinstaller 默认图标。

## 开发运行

AIP 要求 client 由 stub 启动并传入管道名：

```text
client.exe --aip-pipe-name aip-<32-to-128-hex>-client
```

开发时需要先启动一个 AIP 兼容的 stub/pipe server。未指定管道名或管道名格式错误时，client 会显示错误并退出。

## 安全与兼容

- 使用 `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` 打开命名管道。
- 使用重叠 I/O 和 30 秒 I/O 超时；UI 线程不执行阻塞式管道操作。
- 配置文件和包内图标/背景只允许从当前会话包根目录读取，拒绝绝对路径、`..`、ADS、设备名和 reparse point。
- 未知消息和未知字段会被忽略。
- `installProgress` 是建议性消息，只有 `installFinished` 决定安装结果。
- UI 根据背景色亮度选择 Light/Dark 主题；图片背景使用主题适配遮罩。
- 不执行 shell、不启动 payload、不联网。

## 测试

首次运行测试前安装开发依赖：

```powershell
uv pip install --python .venv\Scripts\python.exe -r requirements-dev.txt
uv pip install --python .venv\Scripts\python.exe --no-deps "RinUI==0.5.0"
```

```powershell
.venv\Scripts\python.exe -m pytest -q
.venv\Scripts\python.exe -m ruff check voidclient tests client.py
.venv\Scripts\python.exe -m ruff format --check voidclient tests client.py
```

## 目录

| 路径 | 用途 |
| --- | --- |
| `voidclient/aip.py` | AIP 帧、消息序列化、进度解析 |
| `voidclient/config.py` | `config.toml` 和包内资源读取 |
| `voidclient/transport.py` | Windows 命名管道重叠 I/O |
| `voidclient/worker.py` | 后台读线程、进度和完成消息 |
| `voidclient/bridge.py` | QML 与 Python 状态桥 |
| `voidclient/main.py` | QApplication 启动入口 |
| `voidclient/qml/Main.qml` | RinUI 单窗口界面 |
| `tests/` | 协议、配置、命名管道和后台工作线程测试 |

## 打包说明

PyInstaller 使用 `--contents-directory assets`，因此 `client.exe` 只需要同级的 `assets` 目录。AIP packager 已原生支持 `assets\` 递归资源；stub 会先完成全部解压与哈希校验，再启动 client，所以 client 自身不再执行单文件自解压。

构建结束后 `tools/prune_runtime.ps1` 会裁剪未使用的 Qt 3D、Charts、Multimedia、WebEngine、VirtualKeyboard、Qt Labs、非中英文翻译和设计期元数据，只保留 RinUI 实际使用的 Qt Quick/Controls/Layouts/Effects/Shapes/Qt5Compat 运行时，并通过兼容层省略 Qt Widgets。当前机器上运行时从约 220 MiB / 3078 个文件降到约 97.3 MiB / 385 个文件。同一路径的热启动约 1–2 秒；AIP 每次使用新的私有会话目录，首次启动仍会受 Windows 安全软件扫描影响。安装路径的文件夹选择器使用 RinUI 自定义界面，避免旧式原生对话框在小尺寸和高 DPI 下模糊。
