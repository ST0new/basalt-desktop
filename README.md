# Basalt Desktop

Basalt Desktop 是一个 Windows 桌面启动器，用于启动和管理本地 Basalt 服务，并将启动就绪后的 `http://127.0.0.1:8080/` 控制台直接嵌入窗口。

项目使用 Rust 编写，界面基于 `tao` 与 `wry`（系统 WebView2）。

此项目提供快捷启动、参数配置和 Basalt 程序文件的检查 / 手动更新，不负责首次安装 Basalt，也不下载模型。

仓库地址：<https://github.com/ST0new/basalt-desktop>

![Basalt Desktop 内嵌 8080 控制台](docs/screenshot-console-embedded.png)

也可以查看[启动与配置界面](docs/screenshot-launcher.png)。

![系统性能监控页](docs/screenshot-monitor.png)

![Basalt 引擎更新](docs/screenshot-update.png)

## 功能

- 读取 `basalt-gui.ini` 配置，默认服务端口 `8080`
- 选择 Basalt 目录，扫描 `models/*.basalt` 并自动选择模型
- 启动、停止本地 Basalt 服务；已有 Basalt 在运行时直接复用
- 轮询 `/health`，显示模型加载进度
- 服务就绪后在窗口内嵌 8080 控制台
- 实时监控 CPU、内存、NVIDIA GPU 与磁盘状态
- 把 `--spec`、`--kv-resident`、`--ram-reserve-mib`、`--vram-reserve-mib` 从附加参数解析为独立数字控件
- 手动检查 Basalt 官方 Release 并更新 Windows x64 程序，保留 `models`，支持 SHA-256 校验与失败回滚
- 运行 `doctor` 预检，查看启动器事件和服务输出
- 复制启动命令、在浏览器打开控制台、打开日志
- 关闭窗口不会停止后台服务

## 性能监控

顶部“监控”页每约 1 秒刷新一次，显示 CPU 使用率与型号、逻辑核心数、物理内存占用、系统运行时间、Basalt 所在磁盘的空间，以及每张 NVIDIA GPU 的利用率、显存、温度、功耗和风扇转速，并保留最近约 72 次采样的趋势曲线。

CPU、内存、磁盘与运行时间来自 Windows 系统 API；GPU 指标通过 `nvidia-smi` 获取，仅支持 NVIDIA GPU。也可以运行 `.\BasaltSimpleLauncher.exe --telemetry` 打印一次当前遥测 JSON 用于排查问题。

## 更多引擎参数

“附加参数”中的以下引擎选项会被自动识别并迁移到独立数字控件，也可以直接在控件中填写（留空表示不追加，只接受非负整数）：

| 控件 | 追加的参数 |
| --- | --- |
| 推测长度 | `--spec N` |
| KV 常驻单元 | `--kv-resident N` |
| 显存保留 MiB | `--vram-reserve-mib N` |
| 内存保留 MiB | `--ram-reserve-mib N` |

迁移兼容 `--flag value` 与 `--flag=value` 两种写法；同一 flag 出现多次时以最后一个有效值为准，并从 `Extra` 中移除，避免重复追加。已填写的独立字段优先。`--drafter`、`--ple-io`、`--vision`、`--fit-max-tokens` 等其他参数仍原样写入“附加参数”。四个独立字段会自动合并到 `serve` 和 `doctor` 命令末尾。

## 手动更新 Basalt

在“启动器”页底部的“Basalt 引擎更新”卡片点击“检查更新”。启动器会读取当前 `bin\basalt.exe --version`，并查询 [jesdga95/basalt](https://github.com/jesdga95/basalt) 的最新官方 Release。有新版时，先停止 Basalt 服务，再点击“更新到 vX.Y.Z”并确认。

更新会替换官方包中的程序文件（`bin`、`data`、`docs`、`serve`、`tools`、`pyproject.toml`、`uv.lock` 与文档），并运行 `uv sync --frozen` 原地更新现有的 `.venv`；`models` 目录和用户自建文件保持不变。`bin` 中额外放入的 `.dll`（例如 CUDA 13 的 cuBLAS DLL 或 FFmpeg 的共享运行库）也会跨更新保留；如果新版本自带同名 DLL，则使用新版本的文件。

- 压缩包从 GitHub 官方 Release 下载，按 Release 公布的 SHA-256 校验；下载使用 Windows 自带的 `curl.exe`，解压使用 `tar.exe`
- 更新前会备份旧的程序文件和 `.venv`；下载、解压、替换、`uv sync` 或版本核验任一步失败，会自动回滚到原版本
- 检查/更新期间会锁定服务操作，更新完成前无法关闭窗口
- 需要访问 GitHub 与 PyPI；如果网络不能直连，可在卡片的“更新代理（可选）”中填写代理，例如 `socks5h://127.0.0.1:10808` 或 `http://127.0.0.1:7890`。该值保存为 `UpdateProxy`

命令行可以执行同一套流程（仍需先停止服务）：

```powershell
.\BasaltSimpleLauncher.exe --update-basalt
```

更新包与 uv 缓存优先放在 `%LOCALAPPDATA%\BasaltDesktop\updates`；如果该目录不可写，会回退到启动器 exe 同目录的 `updates\`。仅支持 Windows x64 官方发行包；如果安装目录是手动编译的源码树，请勿用它覆盖。

## 环境要求

- Windows 10 1903+ 或 Windows 11（x64）
- Microsoft Edge WebView2 Runtime
- 更新 Basalt：Windows 自带的 `curl.exe`、`tar.exe`，以及 PATH 中的 `uv`
- 构建：Rust 1.77+、MSVC 生成工具
- 一个可用的 Basalt 安装与 `.basalt` 模型（本仓库不包含 Basalt 本体或模型）

## 快速开始

不想自行编译的话，可以从 [Releases](https://github.com/ST0new/basalt-desktop/releases/latest) 下载 `BasaltSimpleLauncher.exe`。

### 获取源码

```powershell
git clone https://github.com/ST0new/basalt-desktop.git
cd basalt-desktop
```

### 本地打包

需要先安装 Rust 1.77+ 和 MSVC 生成工具（Visual Studio 2022 的“使用 C++ 的桌面开发”）。打包前请先关闭正在运行的 `BasaltSimpleLauncher.exe`，否则覆盖 exe 会失败。

推荐使用构建脚本。它会执行 `cargo build --release`，并把产物复制到项目根目录：

```powershell
.\build.ps1
```

依赖已有本地缓存时，可以完全离线构建：

```powershell
.\build.ps1 -Offline
```

产物是项目根目录的 `BasaltSimpleLauncher.exe`，Cargo 的原始产物位于 `target\release\basalt-desktop.exe`。

也可以手动构建和复制：

```powershell
cargo build --release
Copy-Item .\target\release\basalt-desktop.exe .\BasaltSimpleLauncher.exe -Force
```

需要分发压缩包时，可把 exe、说明文档和配置示例打成一个 zip：

```powershell
Compress-Archive -Path .\BasaltSimpleLauncher.exe, .\README.md, .\LICENSE, .\basalt-gui.example.ini -DestinationPath .\basalt-desktop-windows-x64.zip -Force
```

分发包只应包含生成的可执行文件和文档，不要带上本机的 `basalt-gui.ini`、`basalt-gui-server.log` 或 `target\`。

### 使用

1. 启动构建生成的 `BasaltSimpleLauncher.exe`
2. 在“启动器”页选择 Basalt 安装目录和模型
3. 点击“启动服务”；服务就绪后，控制台会自动显示在“控制台”页
4. 要结束后台服务，点击“停止服务”

配置会保存在 exe 同目录的 `basalt-gui.ini`。

## 配置

`basalt-gui.ini` 与 exe 放在同一目录，使用 `Key=Value` 格式。可以复制 [basalt-gui.example.ini](basalt-gui.example.ini) 后修改，也可以直接在启动器界面中选择目录和模型：

| 配置项 | 说明 |
| --- | --- |
| `Root` | Basalt 安装目录，目录下应有 `bin\basalt.exe` 和 `models\` |
| `Model` | `.basalt` 模型路径；留空时自动选择 `models` 下的首个模型 |
| `Context` | 最大上下文，默认 `32768` |
| `Kv` | KV 精度，默认 `int8` |
| `Extra` | 追加给 `serve` / `doctor` 的参数 |
| `Spec` | 可选，对应 `--spec N` |
| `KvResident` | 可选，对应 `--kv-resident N` |
| `VramReserveMib` | 可选，对应 `--vram-reserve-mib N` |
| `RamReserveMib` | 可选，对应 `--ram-reserve-mib N` |
| `Port` | 服务和内嵌控制台的端口，默认 `8080` |
| `UpdateProxy` | 检查/下载 Basalt 更新时使用的代理；留空则直连。例如 `socks5h://127.0.0.1:10808` |

## 工作方式

Rust 负责进程管理、`/health` 检查、日志读取和界面数据，WebView2 通过 `wry` 承载。应用只在 `127.0.0.1` 上提供内嵌的本地壳页面，服务就绪后用 iframe 加载 `http://127.0.0.1:<Port>/`。不需要反向代理，也不修改 Basalt 本体。

## 灵感来源

灵感来自 [Autoramurp/basalt-control-panel](https://github.com/Autoramurp/basalt-control-panel)。感谢原作者和贡献者。

原项目同样采用 MIT License，版权声明为 `Copyright (c) 2026 Basalt 控制台 contributors`，许可原文见 [上游 LICENSE](https://github.com/Autoramurp/basalt-control-panel/blob/main/LICENSE)。

## 许可 / License

本项目采用 MIT License：

```text
MIT License

Copyright (c) 2026 ST0new

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

完整许可文本也保存在 [LICENSE](LICENSE)。

## 注意事项

- 内嵌控制台依赖 Basalt 页面的 CSP 允许来自回环地址的嵌入；如果不允许，可使用“在浏览器打开”。
- 关闭窗口不会停止服务，需要停止时请点击“停止服务”。
- 服务日志写在 exe 同目录的 `basalt-gui-server.log`，引擎日志位于 `%USERPROFILE%\.cache\basalt`。
- WebView2 数据保存在 `%LOCALAPPDATA%\BasaltDesktop\WebView2`。
