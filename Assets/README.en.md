# PaperPC

An open-source Windows desktop customization app for animated wallpapers, widgets and plugins.

[Website](https://sandbox-duo.github.io/PaperPC/) · [Full documentation](https://sandbox-duo.github.io/PaperPC/en/) · [Releases](https://github.com/Sandbox-Duo/PaperPC/releases) · [Source code](https://github.com/Sandbox-Duo/PaperPC)

**Languages:** [Português (Portugal)](../README.md) · [Português (Brasil)](README.pt-BR.md) · [English](README.en.md) · [简体中文](README.zh-CN.md)

## Features

- Wallpaper library for BMP/PNG/JPEG images, animated GIFs and video supported by installed Windows Media Foundation codecs.
- Per-display controls for placement, FPS, quality, GPU, sound, volume and original WGSL effects; enlarged GIF and video preview.
- Notchtiva plugin and WindowsNoBarHelper widget, both disabled until explicitly enabled.
- Validated declarative Lua configuration and customization templates for supported extensions.
- Mod creation on the Mods page with a template and syntax adapted from `windhawk-vscode` (`mod-creator/`), accepting both `PaperPC_*` and `Wh_*` names; importing never activates automatically.
- System tray, startup preferences, confirmation-based updates, and preservation of settings/customizations.
- Optional Discord Rich Presence, off by default and controlled in settings; no Discord server is required.
- Optional local conversion of Wallpaper Engine projects using an external RePKG installation.

## Requirements

- Windows 10/11 x64.
- WebView2 Runtime for Notchtiva and WindowsNoBarHelper.
- Windows Media Foundation codecs for video.
- Rust stable and Cargo to build; Python 3.14 is only needed for `builder.bat`.

## Install or run

Download `PaperPC-Setup.exe` from the [releases page](https://github.com/Sandbox-Duo/PaperPC/releases). The Setup lets you choose an installation folder and keeps preferences and customizations in `%APPDATA%\PaperPC`; updates replace binaries without removing that data.

Build and run on Windows:

```powershell
cargo build --release -p paperpc
.\target\release\paperpc.exe
```

Start minimized to the system tray:

```powershell
.\target\release\paperpc.exe ui --minimized
```

Run `builder.bat` to create portable packages, the Setup, checksums and release notes. Python 3.14 is required.

## Lua configuration

Lua files return a table with `schema_version = 1`. Validate before applying:

```powershell
.\target\release\paperpc.exe config validate examples/minimal.lua
.\target\release\paperpc.exe config apply examples/minimal.lua
```

Examples: [general configurations](../examples/) and [Notchtiva/WindowsNoBarHelper templates](../examples/lua-templates/). Lua changes only explicitly supported options; it does not create plugins or widgets or control every application setting. Copy a template into the extension's customization folder and equip it using the **Lua** option in the UI.

## CLI and tests

`paperpc --help` lists available commands, including `config validate/apply/show/watch/doctor/tree`, `image preview`, `convert` and `render`. Conversion requires a local RePKG installation.

```powershell
cargo fmt --all -- --check
cargo test --workspace
```

## Security and support

Lua configuration is validated in a constrained VM without APIs such as `io`, `os`, `package`, `debug` and `require`; this is not a process or filesystem sandbox. The app does not use DLL injection, hooks into other processes or silent elevation. Wallpaper Engine DXBC shaders and proprietary scenes are not executed.

See the [four-language documentation](https://sandbox-duo.github.io/PaperPC/en/) for the full schema, supported options, templates, CLI, installation, builds and troubleshooting. The website and documentation are deployed by the GitHub Pages workflow when changes reach the `main` branch.
