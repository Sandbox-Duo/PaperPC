# PaperPC

一款开源 Windows 桌面个性化应用，支持动态壁纸、小组件和插件。

[官方网站](https://sandbox-duo.github.io/PaperPC/) · [完整文档](https://sandbox-duo.github.io/PaperPC/docs/zh-CN/) · [发行版](https://github.com/Sandbox-Duo/PaperPC/releases) · [源代码](https://github.com/Sandbox-Duo/PaperPC)

**语言：** [Português (Portugal)](README.md) · [Português (Brasil)](README.pt-BR.md) · [English](README.en.md) · [简体中文](README.zh-CN.md)

## 功能

- 壁纸库支持 BMP/PNG/JPEG 图片、动画 GIF 和 Windows Media Foundation 编解码器支持的视频。
- 按显示器控制布局、FPS、质量、GPU、声音、音量和自有 WGSL 效果；支持放大预览 GIF 和视频。
- Notchtiva 插件和 WindowsNoBarHelper 小组件，默认禁用，需用户主动启用。
- 经过校验的声明式 Lua 配置，以及适用于现有扩展的自定义模板。
- 系统托盘、启动选项、需确认的更新，以及对设置和自定义内容的保留。
- 可选的 Discord Rich Presence，默认关闭，可在设置中关闭或启用；无需 Discord 服务器。
- 可选的 Wallpaper Engine 项目本地转换，需要外部安装 RePKG。

## 系统要求

- Windows 10/11 x64。
- Notchtiva 和 WindowsNoBarHelper 需要 WebView2 Runtime。
- 播放视频需要 Windows Media Foundation 编解码器。
- 构建需要 Rust stable 和 Cargo；只有运行 `builder.bat` 打包时才需要 Python 3.14。

## 安装或运行

从[发行版页面](https://github.com/Sandbox-Duo/PaperPC/releases)下载 `PaperPC-Setup.exe`。安装程序允许选择安装目录，并将偏好设置和自定义内容保存在 `%APPDATA%\PaperPC`；更新只替换程序文件，不会删除这些数据。

在 Windows 上构建并运行：

```powershell
cargo build --release -p paperpc
.\target\release\paperpc.exe
```

最小化到系统托盘启动：

```powershell
.\target\release\paperpc.exe ui --minimized
```

运行 `builder.bat` 可生成便携包、安装程序、校验和及发行说明。需要 Python 3.14。

## Lua 配置

Lua 文件返回一个包含 `schema_version = 1` 的表。应用前先校验：

```powershell
.\target\release\paperpc.exe config validate examples/minimal.lua
.\target\release\paperpc.exe config apply examples/minimal.lua
```

示例：[通用配置](examples/)和 [Notchtiva/WindowsNoBarHelper 模板](examples/lua-templates/)。Lua 只能修改明确支持的选项；不能创建插件或小组件，也不能控制应用的所有设置。将模板复制到对应扩展的自定义目录，再通过界面中的 **Lua** 选项启用。

## 命令行与测试

运行 `paperpc --help` 查看命令，包括 `config validate/apply/show/watch/doctor/tree`、`image preview`、`convert` 和 `render`。转换功能需要本地安装 RePKG。

```powershell
cargo fmt --all -- --check
cargo test --workspace
```

## 安全与支持

Lua 配置在受限虚拟机中校验，不提供 `io`、`os`、`package`、`debug` 和 `require` 等 API；这并不等同于进程或文件系统沙箱。应用不使用 DLL 注入、其他进程钩子或静默提权，也不会执行 Wallpaper Engine 的 DXBC 着色器和专有场景。

请参阅[四种语言的完整文档](https://sandbox-duo.github.io/PaperPC/docs/zh-CN/)，了解完整 schema、支持的选项、模板、命令行、安装、构建和故障排除。更改合并到 `main` 分支后，GitHub Pages 工作流会发布产品介绍页和文档。
