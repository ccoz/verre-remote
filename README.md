# Verre Remote (Native CPUI Cross-Platform Client)

Lightweight, zero-WebView cross-platform desktop client dedicated to controlling remote **Verre** hosts on **Windows, macOS, and Linux**, built in pure Rust with **[CPUI](https://cpui.io)** (`cpui` 0.4).

专用于连接远程 **Verre** 主机的跨平台原生桌面客户端（Windows / macOS / Linux），基于纯 Rust + CPUI 打造，内置 **简体中文 / English** 双语界面（跟随系统语言，可在设置中即时切换）。无需本地 Agent 运行时，不内嵌 WebView / Node / Electron。

## Features

- **Multi-host remote control / 多主机管理**：支持同时配对与切换多台远程 Verre 主机，兼容 **Tailscale Serve (HTTPS)**、自建 **HTTPS 反向代理**与 **局域网 / 私网 VPN 明文 HTTP**（支持直接粘贴 `#pair=` 链接、超时 `proposedSession` 幂等恢复）。
- **Bilingual UI (Fluent i18n) / 中英文界面**：原生接入 CPUI Fluent 国际化（`en-US` / `zh-CN`），支持跟随系统语言或在「设置 → 界面语言」实时切换。
- **Progressive-disclosure conversation canvas / 渐进式披露对话界面**：
  - 流式 Markdown、代码块一键复制、折叠思考过程与工具调用（含终端输出、内联 Unified Diff、可点击文件位置与关联子会话）。
  - 高亮交互式 **审批（Permission）** 与 **多选/问答（Questions）** 卡片。
  - 跨 Agent 固定顺序能力槽（`model -> thinking -> mode -> other`）、`@` 文件与技能补全、未声明 `/command` 提醒、剪贴板图片粘贴、中途引导/排队/打断以及 `clientMessageId` 发送状态恢复。
- **On-demand Inspector Drawer / 按需检查侧栏**：只读 Git 状态与彩色 Unified Diff、项目文件预览（UTF-8 / PNG / JPEG / WebP / PDF 下载）、Raw Wire Log（`threads.raw`）。
- **Desktop Integration / 桌面原生集成**：系统通知（`cpui-notify`，点击直达会话）、单实例链接转发（`cpui-desktop`）、可选系统托盘常驻、`app.presence` 可见性同步，以及快捷键（`Cmd/Ctrl+N` 新建对话、`Cmd/Ctrl+,` 设置、`Cmd/Ctrl+R` 刷新、`Cmd/Ctrl+Enter` 发送）。

## Architecture

- `crates/verre-proto`: Wire contract shared with Verre (`PROTOCOL_VERSION = 1`).
- `crates/verre-client`: Pure-Rust remote client SDK (`reqwest` + `tokio-tungstenite` + `rustls` + `flate2` gzip frame decoding, 25s heartbeat, exponential backoff reconnect, `seq` timeline state machine with 32 ms `text_delta` coalescing).
- `apps/desktop`: Native CPUI application (`verre-remote`), bridging a background Tokio runtime directly into CPUI via `Ui::waker()`.

## Building & Testing

Requires Rust **1.89+**.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --bin verre-remote
```

## Packaging (`.dmg` / `.msi` / `.deb`)

### Native packaging scripts (recommended, also used in CI)

- **macOS (`.app` + `.dmg`)**:
  ```sh
  cargo build --release --bin verre-remote
  ./packaging/scripts/package-macos.sh 0.0.1 arm64
  # Output: dist/Verre-Remote-0.0.1-macos-arm64.dmg
  ```
- **Windows (`.msi` via WiX v4 + portable `.zip`)**:
  ```powershell
  cargo build --release --bin verre-remote
  .\packaging\scripts\package-windows.ps1 -Version 0.0.1 -Arch x64
  # Output: dist\Verre-Remote-0.0.1-windows-x64.msi
  ```
- **Linux (`.deb` + `.tar.gz`)**:
  ```sh
  cargo build --release --bin verre-remote
  ./packaging/scripts/package-linux.sh 0.0.1 amd64
  # Output: dist/verre-remote_0.0.1_amd64.deb
  ```

### Alternative: `cargo-packager`

A ready-to-use `Packager.toml` is included at the repository root:

```sh
cargo install cargo-packager --locked
cargo packager --release
```

## Storage

Paired host credentials and UI preferences are stored locally at:
- Linux: `~/.config/verre-remote/config.json` (`0600`)
- macOS: `~/Library/Application Support/verre-remote/config.json` (`0600`)
- Windows: `%APPDATA%\verre-remote\config.json`

Override the folder with `VERRE_REMOTE_HOME`.
