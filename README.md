<div align="center">

# FrpcPilot

**frp 可视化桌面客户端 —— 告别手写 `frpc.toml`**

下载 frpc、配置服务器、编排隧道、一键启动并实时查看日志，全部在同一个窗口里完成。

[![Release](https://img.shields.io/badge/Release-v2.2.0-6366f1?style=flat-square)](https://github.com/SparksFly91/FrpcPilot/releases/tag/v2.2.0)
[![License](https://img.shields.io/badge/License-Apache%202.0-6366f1?style=flat-square)](./LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-6366f1?style=flat-square)](#-下载安装)
[![GPUI Kit](https://img.shields.io/badge/GPUI%20Kit-1.0-6366f1?style=flat-square)](https://gpui-kit.com/)
[![Rust](https://img.shields.io/badge/Rust-2024-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-6366f1?style=flat-square)](https://github.com/SparksFly91/FrpcPilot/pulls)

</div>

> 📘 第一次搭建内网穿透？从搭建公网 frps 到配置第一条隧道，见 [《Frp 内网穿透搭建指南》](docs/Frp搭建内网穿透指南.md)。

***

## 🏷️ 关于「FrpcPilot」这个名字

> **FrpcPilot = Frpc + Pilot**（领航员）

- **Frpc** 取自 [frp](https://github.com/fatedier/frp) 的客户端组件 `frpc`。
- **Pilot** 意为飞行员或领航员。FrpcPilot 把配置文件和命令行里的常用操作收进同一个图形界面。

***

## 📖 项目简介

**FrpcPilot v2** 是基于 **Rust + GPUI Kit** 的原生桌面客户端，支持 Windows x64、macOS Apple Silicon 和 Linux x64。它将 frp 版本管理、服务器鉴权、隧道配置和运行监控集中在一起，使用 SQLite 在本地保存业务数据。

***

## 🖼️ 界面预览

以下为 **GPUI v2.0.3** 在 Windows 上的界面，使用演示数据。

| 仪表盘 | 服务器 |
| --- | --- |
| ![GPUI v2.0.3 仪表盘](docs/snipastes/gpui-v2.0.3/dashboard.webp) | ![GPUI v2.0.3 服务器](docs/snipastes/gpui-v2.0.3/servers.webp) |

| 隧道列表 | Frp 下载 |
| --- | --- |
| ![GPUI v2.0.3 隧道列表](docs/snipastes/gpui-v2.0.3/tunnels.webp) | ![GPUI v2.0.3 Frp 下载](docs/snipastes/gpui-v2.0.3/downloads.webp) |

| 设置 · 常规 | 设置 · 外观 |
| --- | --- |
| ![GPUI v2.0.3 常规设置](docs/snipastes/gpui-v2.0.3/settings-general.webp) | ![GPUI v2.0.3 外观设置](docs/snipastes/gpui-v2.0.3/settings-appearance.webp) |

<p align="center">
  <img src="docs/snipastes/gpui-v2.0.3/about.webp" alt="GPUI v2.0.3 关于页面" width="49%" />
</p>

<details>
<summary>查看 Tauri v1 历史界面</summary>

| 仪表盘 | 服务器 |
| --- | --- |
| ![Tauri v1 仪表盘](docs/snipastes/仪表盘.webp) | ![Tauri v1 服务器](docs/snipastes/服务器.webp) |

| 隧道列表 | Frp 下载 |
| --- | --- |
| ![Tauri v1 隧道列表](docs/snipastes/隧道列表.webp) | ![Tauri v1 Frp 下载](docs/snipastes/frpc下载.webp) |

| 设置 · 常规 | 设置 · 外观 |
| --- | --- |
| ![Tauri v1 常规设置](docs/snipastes/设置·常规.webp) | ![Tauri v1 外观设置](docs/snipastes/设置.webp) |

<p align="center">
  <img src="docs/snipastes/关于.webp" alt="Tauri v1 关于页面" width="49%" />
</p>

</details>

***

## ✨ 功能特性

- **📊 仪表盘与侧栏**　查看服务器与隧道数量、系统信息和资源占用。选择 frpc 版本后可一键启动或停止，实时日志显示连接信息与脱敏诊断摘要，支持清空。
- **🖥️ 服务器管理**　配置 frps 地址、端口、鉴权 Token、传输协议与 TLS，支持连接测试、置顶和启用切换。同一时间启用一台服务器。
- **🔀 隧道管理**　配置 TCP、UDP、HTTP、HTTPS 等代理，按类型设置本地服务、远程端口或域名。逐条显示配置启用状态与注册结果，可查看相关日志和访问地址。运行中修改配置后，可「重启以应用」。
- **📄 配置导入与导出**　在「服务器」页导入 `frpc.toml`，新增的服务器和隧道默认停用，可在各自页面启用。导出包含当前启用的服务器和隧道，并以 frpc 可读取的明文格式保存 Token 和隧道密钥。导入支持界面可编辑的配置字段，日志设置由应用管理。
- **📦 Frp 下载管理**　在线下载并解压 frp，也可导入本地已有的 `frpc` 或 `frps`。
- **🗂️ 窗口与外观**　支持系统托盘、关闭行为设置、明暗主题与图片背景。标题栏提供语言、主题、检查更新和 GitHub 四个快捷入口。
- **🌐 界面语言**　支持简体中文、繁體中文、English、日本語、Deutsch、Français 和 Español。
- **🔐 本地数据**　从 v2.0.3 起，SQLite 中的服务器 Token 加密保存，应用管理的 frp 文件使用相对路径。首次启动新版会迁移已有记录。[数据目录说明](docs/数据目录说明.md)

***

## 📥 下载安装

当前 GPUI 正式版为 **[v2.2.0](https://github.com/SparksFly91/FrpcPilot/releases/tag/v2.2.0)**。下载与你的系统匹配的安装包。

| 平台 | 安装包 | 启动方式 |
| --- | --- | --- |
| Windows x64 | `FrpcPilot-windows-x64.zip` | 完整解压到当前用户可写的目录，例如 `D:\software\FrpcPilot`，打开 `frpcpilot.exe`。 |
| macOS Apple Silicon | `FrpcPilot-macos-arm64.dmg` | 打开 DMG，将 `FrpcPilot.app` 拖到可写的应用程序目录，例如 `~/Applications`，再从目标目录打开。 |
| Linux x64 | `FrpcPilot-linux-x64.tar.gz` | 解压到当前用户可写的目录，进入解压目录后运行 `./frpcpilot`。如需桌面菜单入口，在同一目录运行 `bash install-linux-launcher.sh`。 |

Windows 和 Linux 的数据随可执行文件所在目录保存，macOS 的数据位于 `FrpcPilot.app` 同级的 `FrpcPilot-data`。手动升级前，请先退出应用并备份数据，再在原位置替换程序。[数据目录说明](docs/数据目录说明.md)

### 🚀 首次使用

1. 在「Frp 下载」中下载或导入当前平台的 `frpc`。
2. 在「服务器」中添加已有的 frps 服务器。保存后点击「测试」验证连接，再启用要使用的服务器。
3. 在「隧道列表」中添加并启用需要的隧道。
4. 返回「仪表盘」，选择 frpc 版本并一键启动。实时日志会记录连接信息、诊断摘要和本地 TCP 测试结果。
5. 在「隧道列表」查看每条隧道的注册状态。失败时可打开「相关日志」。若有「待应用」的配置，点击「重启以应用」。

### 🔄 检查更新

采用签名清单的版本会在启动时检查更新，也可从标题栏或「设置 → 关于」手动检查。应用使用内置公钥验证清单签名，再在后台下载当前平台的安装包并核对清单中的 SHA-256。校验通过后，点击「重启并更新」即可原地替换程序。更新需要安装目录的写权限，重启时会停止正在运行的 frpc。

已安装 v2.1.0 或更早 GPUI 版本的用户，可以从发行页手动升级到 v2.2.0，接入签名更新渠道。自行打包的 AppImage 也可通过发行页手动安装。[发行历史](https://github.com/SparksFly91/FrpcPilot/releases)

***

## 🧱 技术栈

| 分类 | 选型 |
| --- | --- |
| 桌面界面 | Rust、GPUI Kit、GPUI Component |
| 数据与运行 | SQLite、SQLx、Tokio |
| 网络与下载 | reqwest、GitHub Releases |
| 国际化 | rust-i18n |

***

## 🛠️ 开发指南

### 环境要求与本地构建

先安装 Rustup 和当前平台的 GPUI Kit 构建依赖。Rust 工具链版本由 `rust-toolchain.toml` 固定。[Rustup](https://rustup.rs/) · [GPUI Kit 安装文档](https://gpui-kit.com/docs/installation/)

```sh
git clone https://github.com/SparksFly91/FrpcPilot.git
cd FrpcPilot
cargo run --locked
cargo test --locked --workspace
cargo build --locked --release
```

只验证更新检查时，可运行 `cargo test --locked -p frpcpilot-platform updater::tests`，覆盖签名验证、版本比较和平台安装包匹配。

### 📁 项目结构

```text
FrpcPilot/
├── src/                         # 桌面应用入口
├── crates/
│   ├── frpcpilot-core/          # 业务逻辑、SQLite、frpc 进程管理
│   ├── frpcpilot-platform/      # 系统集成与应用更新
│   └── frpcpilot-ui/            # GPUI 页面、主题和交互
├── assets/                      # 图标和内置背景
├── locales/                     # 应用语言包
├── scripts/                     # 本地化源文件和平台打包脚本
├── docs/                        # 更新日志和使用指南
└── .github/workflows/            # 三平台构建与发布
```

### 📦 三平台构建与发布

推送到 `master` 会触发 Windows x64、macOS Apple Silicon 和 Linux x64 构建。构建产物可在对应 Actions 运行页面的 **Artifacts** 下载。[Build FrpcPilot GPUI](.github/workflows/build-gpui.yml)

推送 `v*` 标签时，工作流会在三个平台全部构建成功后自动发布。发布前，请在更新日志中添加与 `Cargo.toml` 版本一致的 `## vX.Y.Z（日期）` 小节。工作流会提取该小节作为发行说明，并上传安装包。[更新日志](docs/CHANGELOG.md) · [GitHub Releases](https://github.com/SparksFly91/FrpcPilot/releases)

发布工作流会将 GPUI v2 的签名清单推送到独立的 `gpui-updates` 分支。首次发布前需配置 Ed25519 签名密钥和公钥。Tauri v1 沿用原有的 `Latest` 发行渠道。[签名更新配置](docs/签名更新配置.md)

***

## 🗺️ 路线图

- [x] 系统托盘与关闭到托盘
- [x] 主题跟随系统与自定义窗口背景
- [x] frps 服务器集中管理与连接测试
- [x] 三平台应用内更新
- [x] frpc 配置文件的导入、导出与校验

***

## 🤝 参与贡献

欢迎提交 Issue 和 Pull Request。提交前请运行 `cargo test --locked --workspace`，修改界面文案时同步检查相关语言包。反馈问题时，建议附上操作系统、应用版本与复现步骤。[Issues](https://github.com/SparksFly91/FrpcPilot/issues) · [Pull Requests](https://github.com/SparksFly91/FrpcPilot/pulls)

## 📚 参考链接

- [frp 官方仓库](https://github.com/fatedier/frp)
- [GPUI Kit 文档](https://gpui-kit.com/)
- [Tauri v1 历史 README](https://github.com/SparksFly91/FrpcPilot/blob/298739e00eb42e2a8a14ce032bded2ddedbd516e/README.md)

## 📄 License

本项目基于 [Apache License 2.0](./LICENSE) 开源。
