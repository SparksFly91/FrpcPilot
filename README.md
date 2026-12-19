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

推送到 `codex/gpui-kit-v2` 或向该分支提交 PR 会运行 [Build FrpcPilot GPUI](.github/workflows/build-gpui.yml)。构建完成后，可从运行页面的 **Artifacts** 下载 macOS Apple Silicon 应用包、Windows x64 便携 ZIP 和 Linux x64 压缩包。

安装位置和 Linux 桌面启动器的用法见 [数据目录说明](docs/数据目录说明.md)。

Tauri 版的使用说明见 [master 分支](https://github.com/SparksFly91/FrpcPilot/tree/master)。
