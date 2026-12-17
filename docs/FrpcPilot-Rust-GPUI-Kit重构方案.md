# FrpcPilot Rust + GPUI-Kit 重构方案

重构在 `codex/rust-gpui-kit-refactor` 分支进行，以 FrpcPilot v1.6.0 为功能基线。阶段 2 已接通仪表盘、服务器、隧道、Frp 下载和主题设置。原生入口在 macOS Apple Silicon 上通过编译，后台测试使用隔离 SQLite 和本地模拟 frpc 验证建档、导入、生成配置、启停、日志和重启后读取。真实 frps 登录、桌面交互和其他平台仍待验收。

## 1. 重构范围

使用 GPUI + GPUI-Kit 1.0.0 接管桌面窗口、导航和页面，复用现有 Rust 业务逻辑。新版继续调用独立的 frpc 二进制，沿用 SQLite、配置生成和进程管理。开发期间并行保留 Tauri 入口，用来做行为对照、维护现有版本和验证回退。

| 功能 | 正式版验收基线 |
| --- | --- |
| 仪表盘 | 展示系统信息、资源占用和运行状态。选择 frpc 版本后可启动、停止，查看和清空最近 500 行界面日志。保留按日写盘的运行日志。 |
| 服务器 | 新增、编辑、删除、置顶和排序。同一时间最多启用一台。保留 TCP、WebSocket、KCP、QUIC 的连接与真实登录检测，以及版本选择、并发限制和结构化结果。 |
| 隧道 | 保留 TCP、UDP、HTTP、HTTPS、STCP、XTCP、SUDP、TCPMUX 八类代理及现有高级字段、启用和置顶规则。 |
| Frp 下载 | 保留官方版本列表与会话缓存、平台和架构筛选、镜像、进度、解压、导入和删除。支持沿用已下载版本。 |
| 桌面集成 | 保留托盘的显示、启动、停止和退出操作，保留关闭时询问、隐藏到托盘或退出，以及正式安装版的开机自启。 |
| 设置与更新 | 保留七种语言、主题跟随系统、背景与透明度设置、新手引导和关于页。正式切换前验证自动检查、手动检查、更新提示、忽略版本、签名安装及重启。 |

界面沿用现有导航和业务流程，优先采用系统标题栏及 GPUI-Kit 原生组件。背景图、遮罩及透明度继续可调，采用可读的半透明面板。功能范围以当前源码和变更日志为准。[变更日志](./CHANGELOG.md)

## 2. 技术结构

建议建立 Cargo workspace，共用一个 Rust 核心库，并增加一个 GPUI 桌面入口。现有 Tauri 目标作为过渡期调用方。先按下表划分职责，复用现有模型和查询逻辑，按调用边界逐步拆出 Tauri 依赖。

| 现有位置 | 迁移方式 |
| --- | --- |
| `models.rs`、`services/db.rs`、`services/config.rs` | 复用数据模型、SQLite 建表与兼容逻辑、TOML 生成。先用同一份测试数据比对新旧入口结果。 |
| `commands/server.rs`、`commands/tunnel.rs` | 把校验、事务和查询抽为可直接调用的 Rust 函数。Tauri 命令保留为薄封装，GPUI 在后台调用同一组函数。 |
| `services/runner.rs`、`services/server_probe.rs`、`commands/runner.rs` | 保留运行与检测生命周期。由核心返回状态和类型化事件，桌面入口负责订阅，过渡期由 Tauri 继续转发现有事件。 |
| `commands/frp.rs`、`services/background.rs`、`services/storage.rs` | 把下载解压、导入、偏好、目录和文件锁留在核心。窗口选择文件后将路径传入业务函数。把 Tauri 目录覆盖留在旧入口。 |
| `src/views/`、`src/stores/`、`src/i18n/` | 用 GPUI 重建侧栏、页面、表单和弹窗，直接调用 Rust 服务。评估复用现有七份语言 JSON 与键名，补齐插值、语言回退及组件文案。 |
| `src-tauri/src/lib.rs` 与 Tauri 插件 | 在新桌面入口处理窗口生命周期。按平台接入托盘、自启及更新，文件对话框和打开链接优先使用可验证的 Rust 桌面能力。 |

GPUI 实体持有当前页面、表单草稿等视图状态，应用级状态管理 frpc 运行快照、下载任务和偏好。SQLite、网络、解压和子进程操作交给后台执行。日志和进度合并后更新界面，退出事件触发一次状态重读。窗口隐藏后保留业务任务及托盘入口。所有退出路径统一收尾，先完成待写设置，再停止并回收运行与检测进程，最后释放数据目录锁。[现有后端入口](../src-tauri/src/lib.rs)

## 3. 数据兼容与回退

| 数据 | 建议处理 |
| --- | --- |
| `data/frpcpilot.db` | 首版保持当前表结构和字段语义，使用脱敏的 v1.6.0 数据副本验证服务器、隧道、置顶启用状态、鉴权字段和下载记录。 |
| `data/preferences.json` | 兼容现有字符串键值格式，保留未知键并通过原子替换写入。覆盖语言、主题、透明度、关闭策略、引导和忽略更新等设置。 |
| `data/backgrounds/`、`frp/versions/`、`logs/` | 继承现有文件布局、已导入二进制和历史日志。frp 记录中失效的绝对路径给出重新导入或下载入口。 |
| `run/frpc.toml`、`data/storage.lock` | 启动时仍按当前数据生成 TOML。两种桌面入口共用同一目录锁，重复打开时显示可操作的错误。 |

正式替换沿用按安装位置定位数据的规则：Windows 使用可执行文件所在目录，macOS 使用 `.app` 同级的 `FrpcPilot-data`，Linux AppImage 以实际文件位置为准。普通 Linux 安装仍需单独验证可写目录，现有 deb 落在系统目录时可能不可写，应在预览阶段决定如何处理该安装形式。切换前备份数据目录，保留上一个 Tauri 安装包。回退演练依次验证「旧版写入 → 新版打开并修改 → 旧版重新打开」。同一目录任一时刻由一个实例持有。回退失败时从备份恢复，并在恢复前保留新版数据副本。备份含认证信息，测试使用脱敏数据，避免在构建日志输出 token 或完整配置。兼容基线从采用安装目录存储的 v1.4.0 起，优先覆盖 v1.6.0，再逐版核对 v1.4.x 与 v1.5.x 的实际数据。[数据目录说明](./数据目录说明.md) · [存储实现](../src-tauri/src/services/storage.rs)

## 4. 迁移阶段

| 阶段 | 工作 | 通过条件 |
| --- | --- | --- |
| 0 · 技术验证 | 固定 GPUI-Kit 1.0.0，核对上游仓库、许可证、与 GPUI 的依赖兼容性、Rust 工具链及平台依赖。先在 macOS Apple Silicon 实现窗口与表单样例，同阶段在 Windows x64 和 Linux x64 检查基本构建与起窗。 | 三平台记录可复现的构建结果。检查中文和日文输入法、焦点、剪贴板、高 DPI、列表滚动、文件选择及关闭到托盘后恢复。记录 Linux X11 / Wayland 的实测范围和限制。 |
| 1 · 抽取 Rust 核心 | 将模型、SQL、校验、配置生成和进程服务从桌面入口解耦，旧 Tauri 入口调用抽取后的同一实现。 | 现有 Rust 测试及旧客户端关键流程通过。对相同输入生成等价的 TOML，保持已启用服务器互斥、隧道字段及日志语义。 |
| 2 · 跑通原生界面 | 搭建应用外壳，先实现「读取样本数据 → 编辑服务器与隧道 → 选择 frpc → 启停 → 查看日志」。再补齐检测、Frp 下载和设置。 | 使用样本数据库和测试 frps 走通主流程。页面切换期间后台任务持续工作，反复启停后状态和日志一致。 |
| 3 · 桌面功能与预览 | 补齐托盘、关闭策略、自启、多语言及视觉设置。产出独立的预览安装包和更新源，验证三平台安装、卸载及异常退出。 | 按下方测试矩阵验收。预览与稳定版独立安装和存储，旧版稳定更新源继续服务 Tauri 用户。 |
| 4 · 稳定版切换 | 保持现有产物覆盖目标，验证新安装、从旧版升级、签名及回退，确认后切换稳定更新。 | Windows x64 NSIS、macOS Apple Silicon DMG / App 和 Linux x64 deb / AppImage 的发布安排明确，稳定升级能保留数据。若安装方式或平台范围需调整，发布前单独确认。 |

### 阶段 3 预览包

GPUI-Kit 固定为 1.0.0，采用 GPUI Fast 后端。已在 Apple Silicon 验证 Rust nightly 2026-12-17。调试构建从仓库根目录启动。

```sh
rustup toolchain install nightly-2026-12-17 --profile minimal
cargo +nightly-2026-12-17 run --manifest-path src-tauri/Cargo.toml --locked -p frpcpilot-gpui
```

macOS release 构建生成独立的 `FrpcPilot GPUI Preview.app`。解压后可在 Finder 启动。预览包使用临时签名，安装版在 macOS 13 或更新版本通过「设置 → 常规」登记当前用户的登录项。预览版的 release 数据存放在用户数据目录下的 `FrpcPilot GPUI Preview`，macOS 对应 `~/Library/Application Support/FrpcPilot GPUI Preview`。调试版保留原有的 `FrpcPilot-dev/FrpcPilot-GPUI-preview` 路径。在「设置 → 关于」查看实际路径。

```sh
cargo +nightly-2026-12-17 build --manifest-path src-tauri/Cargo.toml --locked --release -p frpcpilot-gpui
src-tauri/gpui/packaging/macos.sh src-tauri/target/release/frpcpilot-gpui src-tauri/target/preview
```

- 在「设置 → 常规」切换语言和关闭策略。在托盘中选择显示窗口、启动、停止或退出。Linux 使用 X11 或 XWayland，关闭到托盘时仍可通过任务栏恢复。托盘依赖 GTK 3 和 AppIndicator 桌面支持。
- 在「设置 → 外观」测试主题、内置背景、自定义 PNG/JPEG/WebP 和透明度。重启后再检查偏好是否保留。后台诊断和 frpc 输出可保留原始语言。
- 手动运行「Build GPUI preview」可生成 macOS app ZIP、Windows ZIP 和 Linux tar.gz。Windows 与 Linux 包解压后运行。验证卸载时，先关闭自启并退出预览版，再移除解压出来的应用。用户数据目录可按需保留。 [预览构建工作流](../.github/workflows/gpui-preview.yml)
- 「设置 → 关于」检查 GitHub 的 `gpui-preview` 标签。发布预览时，在该标签创建预发行版本，标题使用 `FrpcPilot GPUI Preview <SemVer>` 并附上压缩包。发现新版本后，应用提供发布页链接，供手动下载和替换。稳定渠道继续使用它的 `latest.json` 和签名更新流程。 [稳定发布工作流](../.github/workflows/release.yml)

本地验证覆盖 Apple Silicon 构建、临时签名校验、图形会话启动和隔离 SQLite 初始化。Windows 和 Linux 的流水线及桌面交互、系统登录后自启、已发布预览源和真实 frps 连通仍待验收。

## 5. 验收与发布

- **数据**｜验证干净安装、旧数据和未知偏好键、数据库损坏、目录不可写、目录锁冲突以及含空格和非 ASCII 字符的路径。已有数据因读取失败无法载入时，提示原因并保留原文件。
- **配置与进程**｜跑通八类隧道的配置生成。验证正确和错误 token、不可达与超时，覆盖 TCP、WebSocket、KCP 和 QUIC 的服务器检测，检查退出后进程和临时文件清理。
- **下载与界面**｜验证版本缓存和刷新、镜像失败、下载中断与重试、损坏压缩包、导入删除和日志高频输出。核对七种语言、主题切换、长文案、输入法及键盘导航。
- **原生集成**｜在真实桌面会话核对托盘唤回、窗口关闭与退出、开机自启启停、程序移动后的自启路径和高 DPI。按同一操作记录新旧应用的启动耗时、空闲内存和高频日志下的界面响应，实测后确定性能目标。
- **安装与更新**｜现有流水线用 `v*` 标签生成安装产物、签名更新包和 `latest.json`。预览阶段先确认新包是否能被 v1.6.0 的 Tauri 更新器安装，核对包标识、平台产物格式、应用签名、更新签名、重启与数据读取。若旧更新器无法可靠安装，稳定过渡采用明确的手动安装指引，并继续提供旧版安装包。覆盖签名无效、更新中断、安装失败和回退。[当前发布工作流](../.github/workflows/release.yml)

## 6. 已确认的执行选择

1. **依赖版本**。GPUI-Kit 使用 1.0.0。技术验证时核对上游仓库、许可证和 GPUI 兼容性，并锁定实际依赖。
2. **平台顺序**。macOS Apple Silicon 先做交互样例，同阶段检查 Windows x64 和 Linux x64 的构建与窗口能力，正式版保留当前三平台目标。
3. **界面方案**。沿用现有工作流、明暗主题和背景设置，使用系统标题栏及半透明面板。
4. **发布方案**。先发独立预览版，完成兼容、安装与回退验证后，再切换稳定渠道。
5. **开发分支**。在 `codex/rust-gpui-kit-refactor` 上完成重构，与现有稳定分支保持隔离。
