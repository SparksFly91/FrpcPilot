# FrpcPilot v2

FrpcPilot 是基于 Rust 和 GPUI Kit 的 frpc 桌面客户端，可管理服务器、隧道和 frpc 版本，并在仪表盘启动、停止和查看运行日志。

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

安装位置和 Linux 桌面启动器的用法见 [数据目录说明](docs/数据目录说明.md)。

Tauri 版的使用说明见 [master 分支](https://github.com/SparksFly91/FrpcPilot/tree/master)。
