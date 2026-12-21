# FrpcPilot v2

FrpcPilot 是基于 Rust 和 GPUI Kit 的 frpc 桌面客户端，可管理服务器、隧道和 frpc 版本，并在仪表盘启动、停止和查看运行日志。

## 下载与启动

当前 GPUI 正式版为 [v2.0.1](https://github.com/SparksFly91/FrpcPilot/releases/tag/v2.0.1)。从发行页下载与你的系统匹配的安装包。

| 平台 | 安装包 | 启动方式 |
| --- | --- | --- |
| Windows x64 | `FrpcPilot-windows-x64.zip` | 将 ZIP 完整解压到当前用户可写的目录，例如 `D:\software\FrpcPilot`，打开 `frpcpilot.exe`。 |
| macOS Apple Silicon | `FrpcPilot-macos-arm64.dmg` | 打开 DMG，从 Finder 将 `FrpcPilot.app` 拖到可写的应用程序目录，例如 `~/Applications`，再从目标目录打开。 |
| Linux x64 | `FrpcPilot-linux-x64.tar.gz` | 解压到当前用户可写的目录，进入解压目录后运行 `./frpcpilot`。需要桌面菜单入口时，在同一目录运行 `bash install-linux-launcher.sh`。 |

Windows 和 Linux 将数据保存在可执行文件所在目录，macOS 将数据保存在 `FrpcPilot.app` 同级的 `FrpcPilot-data`。升级前先退出并备份数据，再在原位置替换程序。详细路径见 [数据目录说明](docs/数据目录说明.md)。

## 首次使用

1. 在「Frp 下载」中下载或导入当前平台的 `frpc`。
2. 在「服务器」中添加已有的 frps 服务器，保存后可点击「测试」验证连接，再启用要使用的服务器。
3. 在「隧道列表」中添加并启用需要的隧道。
4. 返回「仪表盘」，选择 frpc 版本并启动，在同一页查看运行状态和日志。

## 检查更新

点击标题栏或「设置 → 关于」里的「检查更新」。首次进入「关于」时也会静默检查。应用会查找 GitHub Releases 中带有当前平台安装包的较新 GPUI 正式版，并在提示中提供对应的发行页链接，供你手动下载安装。

可用 [GPUI v2.0.0 分支构建](https://github.com/SparksFly91/FrpcPilot/actions/runs/50724266037#artifacts) 验证联网更新。打开「检查更新」后，应用应提示有新版本，点击发行页按钮可打开 v2.0.1 的下载页。用 v2.0.1 再检查一次，可验证「已是最新版本」提示。

本地可执行 `cargo test --locked -p frpcpilot-platform updater::tests` 验证版本比较、三个平台的安装包匹配，以及草稿、预发行和旧版的过滤。

## 本地构建

安装 [Rustup](https://rustup.rs/) 和 [GPUI Kit 的平台构建依赖](https://gpui-kit.com/docs/installation/)。仓库的 `rust-toolchain.toml` 固定了 Rust 工具链。

```sh
cargo run --locked
cargo test --locked --workspace
cargo build --locked --release
```

`crates/frpcpilot-core` 包含业务逻辑与数据存储，`crates/frpcpilot-platform` 负责系统集成，`crates/frpcpilot-ui` 实现 GPUI 界面。

## GitHub Actions

推送到 `codex/gpui-kit-v2` 或向该分支提交 PR 会运行 [Build FrpcPilot GPUI](.github/workflows/build-gpui.yml)。构建完成后，可从运行页面的 **Artifacts** 下载 macOS Apple Silicon DMG、Windows x64 便携 ZIP 和 Linux x64 压缩包。

发布时，在 [更新日志](docs/CHANGELOG.md) 添加与 `Cargo.toml` 版本一致的 `## vX.Y.Z（日期）` 小节，再推送对应标签。三个平台均构建成功后，工作流会使用该小节作为发行说明，并将安装包上传到 [GitHub Releases](https://github.com/SparksFly91/FrpcPilot/releases)。Tauri v1 的自动更新仍使用现有的 `Latest` 发行版。

Tauri 版的使用说明见 [master 分支](https://github.com/SparksFly91/FrpcPilot/tree/master)。
