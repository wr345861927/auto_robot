# AGENTS.md

## 1. 适用范围与工作边界

- 本规范适用于 Auto Robot 整个仓库。遵守用户当前任务和明确约束，同时检查目标目录下适用的 `AGENTS.md`。
- 开始前确认工作区、分支和 `git status --short`。除用户明确指定的其他绝对路径外，只在当前工作区查找、新增和修改文件。
- 修改前阅读目标文件、相邻实现、调用方及相关配置。文档与实现不一致时，核对当前源码和实际行为，指出影响。
- 只改任务所需内容，保留已有的未提交改动。禁止用 `git checkout --`、`git reset --hard`、`git clean` 等命令覆盖或清除用户工作。
- Windows 命令使用 PowerShell 7。工具支持时显式设置 `shell: "pwsh"`，仅在 `pwsh` 不可用时回退到 `powershell.exe`。使用 PowerShell 语法、完整命令名和 Windows 路径格式。
- 代码、脚本和文档示例使用项目相对路径。通过 `PATH`、环境变量、配置或系统 API 定位工具和资源，不新增本机盘符、用户名或工具安装路径。
- 临时文件、分析草稿和手工下载的中间文件放在根目录 `.temp/`。检测或下载 GitHub 资源时，在原始 URL 前加 `https://gh-proxy.org/`，保留原有校验。
- 信息足够时直接完成任务。确需澄清时一次只问一个问题，并说明原因。

## 2. 技术基线与常用命令

Auto Robot 是面向 Windows 10/11 x64 的本地 Android 自动化桌面应用。前端使用 Vue 3、TypeScript、Vite、Pinia、Element Plus 和 Vue Flow。原生层使用 Tauri 2、Rust 和 SQLite。图像识别与视频流由独立的 Python 工作进程提供，安装包随附运行所需资源。

- 使用 Node.js 22.12+ 和 npm，保留 `package-lock.json`。Rust 使用 MSVC 稳定工具链、Visual Studio C++ Build Tools 和 Windows SDK，保留 `src-tauri/Cargo.lock`。
- 构建工作进程使用 Python 3.11。视觉和视频流分别使用 `.venv/`、`.venv-stream/`，依赖按各自的清单和准备脚本管理。
- 从仓库根目录按需执行以下命令。先检查依赖和已生成的资源，避免无关的重新安装、下载或打包。

| 目的 | PowerShell 命令 | 说明 |
| --- | --- | --- |
| 安装前端依赖 | `npm ci` | 按锁文件重新安装依赖 |
| 前端类型检查 | `npm run typecheck` | 执行 `vue-tsc --noEmit` |
| 前端构建 | `npm run build` | 先检查类型，再由 Vite 输出到 `dist/` |
| Rust 检查 | `cargo check --manifest-path .\src-tauri\Cargo.toml` | Tauri 构建脚本需要相应的外部程序和资源 |
| 浏览器预览 | `npm run dev` | 仅启动 Vite，无法验证原生能力 |
| 桌面开发 | `.\scripts\dev.ps1` | 准备所需资源并启动 Tauri，已安装 npm 依赖时可加 `-SkipInstall` |
| 构建视觉进程 | `.\scripts\build-vision.ps1 -Prepare` | 准备依赖和离线模型，再生成可执行文件与配套资源 |
| 构建视频流进程 | `.\scripts\build-stream.ps1` | 准备 scrcpy 服务端、打包并执行无设备自检 |
| Windows 打包 | `.\scripts\build-windows.ps1` | 构建 NSIS 安装包，复制到 `artifacts/` 并输出 SHA-256 |

## 3. 目录职责与调用边界

| 路径 | 职责 |
| --- | --- |
| `src/main.ts`、`src/App.vue`、`src/views/`、`src/components/` | 应用入口、页面、节点属性和通用界面组件 |
| `src/store.ts`、`src/types.ts` | Pinia 状态、IPC 封装、事件订阅、数据类型和节点元数据 |
| `src/calibration.ts`、`src/matching.ts`、`src/parallel.ts` | 校准与分享检查、匹配选项、并行图与变量提示 |
| `src/components/verification/` | 素材自动验证会话、画面、复核与保存 |
| `src-tauri/src/lib.rs`、`src-tauri/src/commands.rs` | 应用生命周期、托盘、命令注册和 IPC 入口 |
| `src-tauri/src/core.rs`、`src-tauri/src/adb.rs` | 共享状态、设备互斥、取屏、手动操作和 ADB 调用 |
| `src-tauri/src/runtime.rs`、`src-tauri/src/parallel.rs`、`src-tauri/src/schedule.rs` | 任务执行、分支协调和本地计划 |
| `src-tauri/src/validation.rs`、`src-tauri/src/expression.rs` | 任务图、依赖、参数与分享校验，表达式求值 |
| `src-tauri/src/adaptation.rs`、`src-tauri/src/matching.rs`、`src-tauri/src/verification.rs` | 坐标适配、匹配配置及历史、验证证据和校准事务 |
| `src-tauri/src/storage.rs`、`src-tauri/src/archive.rs` | SQLite 持久化、任务包导入导出 |
| `src-tauri/src/vision.rs`、`src-tauri/src/stream.rs` | 视觉进程池、视频流会话与通信 |
| `vision/`、`stream/` | 模板匹配、OCR、视频解码和自动验证的 Python 实现及冒烟脚本 |
| `scripts/`、`src-tauri/tauri.conf.json` | 环境准备、开发、资源映射、打包和安装验证 |

## 4. 编码风格

- 使用空格缩进，每级 4 个空格。对使用大括号的语言，左大括号与对应语句同行，右大括号单独占一行。
- `if`、`else`、`for`、`while`、`do` 等控制语句必须使用语言支持的完整块结构。即使只有一条语句也不省略大括号。Python 使用缩进块。
- 条件与执行语句分行，`return`、`throw`、`break`、`continue` 等单独成行。一行只表达一个主要动作。
- 单个自有源文件不超过 3000 行，Vue 单文件组件按模板、脚本和样式合计。接近上限时按职责拆分，避免无关重构或全库格式化。
- TypeScript 保持严格检查，使用单引号、行尾分号和 `import type`。新增公共接口明确参数与返回类型，不用 `any`、`@ts-ignore` 或关闭检查掩盖类型错误。
- Rust、Python 函数与变量使用 snake_case，TypeScript 函数与变量使用 camelCase。类型和 Vue 组件使用 PascalCase，常量使用 UPPER_SNAKE_CASE。
- 注释和用户提示优先使用中文。说明约束、原因和失败后的处理方式。异步任务处理超时、取消和资源释放，保留主要错误信息。

## 5. 代码复用与重复实现

- 新增或修改功能前，先用 `rg` 在 `src/`、`src-tauri/src/`、`vision/`、`stream/`、`scripts/` 中搜索相关方法名、关键语句和调用方。新增私有方法也要先查重。
- 相同逻辑出现 2 次及以上时优先复用或抽取公共方法。出现 3 次及以上相似实现且可能继续扩展时，评估用参数、配置或策略表达差异，避免复制整段实现后只改文案或判断。
- 前端优先复用 `src/store.ts` 的 `ipc`、`attempt` 和已有领域模块。Rust 优先复用 `util.rs` 的错误与进程工具、`Core` 的设备协调、`Store` 的读写方法和 `validation.rs` 的依赖检查。
- 视觉识别和视频流验证共用 `vision/template_matching.py`、`vision/scale_search.py` 等实现。修改共享算法时检查两条调用链及各自的打包依赖。
- 抽取前确认错误语义、坐标系、锁范围、事务和取消行为一致。保留前端即时提示与原生层最终校验，不能为了去重删除任一必要检查。

## 6. 前端、IPC 与应用生命周期

- 页面通过 `src/store.ts` 的 `ipc<T>()` 调用 Tauri 命令。浏览器预览可编辑草稿，原生能力不可用时明确提示，不伪造设备、识别结果或运行记录。
- 新增或变更命令时，同步核对前端类型和调用参数、`commands.rs` 处理函数、`lib.rs` 的 `generate_handler!` 注册及相关文档。命令名沿用 snake_case，前端参数和业务 JSON 字段沿用 camelCase。
- Rust 命令沿用 `util::Result<T>` 和可读的字符串错误。耗时的同步操作复用 `commands.rs` 的 `blocking`，不要阻塞界面。保持现有 Tauri 权限和内容安全策略。
- 运行状态和日志分别通过 `run-updated`、`run-log` 事件同步。新增订阅或定时器时处理重复注册、页面卸载和退出清理。
- 关闭主窗口隐藏到托盘，保留任务和调度。托盘退出时走 `Core::shutdown`，停止任务、验证会话和工作进程。保留单实例与 `Ctrl+Alt+F12` 停止全部任务的行为。

## 7. 任务图、设备与调度

- 新增节点时检查 `src/types.ts` 的 `NodeType`、`nodeMeta`、`handlesFor`，以及 `src/views/EditorView.vue`、`src/components/NodeProperties.vue`、Rust 校验、执行与任务包依赖收集。旧任务缺少新字段时提供兼容行为。
- 普通连线不能成环。循环通过有次数或时长上限的子流程执行。图片未命中走 `notFound`，条件走 `true` 或 `false`，未处理错误暂停，设备断连使任务失败。表达式使用现有求值器。
- 入队时冻结任务、子流程、素材和根任务的 `capturePolicy`。同一设备一次执行一个任务，不同设备可并行。按设备序列号协调 I/O，保留设备独占子流程的边界。
- 并行开始与汇合必须配对，支持 2–4 个分支，不允许嵌套。各分支独立维护变量，共享时长、步数和耗材上限。成功汇合时仅将无冲突的写入提升到主流程，失败时不合并部分结果。
- `pausing` 仍在等待安全停点。同设备的手动操作须通过 `Core` 的锁和状态检查，确认已暂停且未在单步或恢复。恢复后重新检查画面，不复用过期坐标，不盲目重发已发出的点击。
- 本地计划按电脑本地时间调度，应用运行期间生效，错过不补跑。同一计划已有排队或运行实例时跳过重复触发。

## 8. 取屏、识别与素材验证

- 截图、识别区域、匹配框和设备输入使用设备原始像素。界面缩放只影响显示。跨设备适配复用原有布局、锚点和内容区换算，避免二次缩放。
- `freshScreen` 默认为 `true`，强制 ADB 截图。为 `false` 时按取屏策略读取截图缓存或最新视频帧。视频异常按现有流程回退 ADB 并记录原因，按设备和会话归属释放资源。
- 普通工作进程请求按 JSON Lines 通信，保留 `requestId` 关联。标准输出仅写协议内容，诊断写入标准错误。视觉协议的 `protocolVersion` 与匹配算法的 `matchingVersion` 分别维护。
- OCR 仅使用本地模型。工作进程保留原始文本、置信度和识别明细，Rust 负责数字解析及默认值。默认值只处理识别结果不可信或解析失败，不能掩盖设备、取屏或引擎错误。
- 素材自动验证按轮次隔离截图证据与素材快照。仅保存已完成轮次中符合唯一性和复核要求的所选结果。写入时在事务内重新核对素材记录和图片指纹，跳过已变更或已校准的素材。

## 9. 本地数据与任务包

- 默认数据目录由 Tauri 的 `app_data_dir()` 解析，可用 `AUTO_ROBOT_DATA_DIR` 指定隔离目录。数据库为 `auto-robot.sqlite3`，保留 WAL、事务和版本检查。清理历史时保护正在使用的快照和素材。
- 分清 SQLite 的 `user_version`、本地文档的 `schemaVersion` 和任务包清单版本。当前数据库与本地业务文档版本均为 1，新导出任务包为 3，导入兼容 1、2、3。
- 导出前校验根任务及全部依赖，包含子流程、素材、锚点和取屏策略。导出副本移除本机路径及 `importedAt`、`matchHistory`、`profileRevision` 等本地字段。
- 导入时保留 ZIP 路径、重复项、文件数量、大小和图片解码检查。重新分配本地 ID 并重映射引用，保留可信的来源校准与内容区，失败时清理暂存内容。导入不改全局设置，也不自动运行任务。

## 10. 构建与发布

- 修改源码、配置和构建脚本，不直接编辑 `dist/`、`src-tauri/target/`、`src-tauri/binaries/`、`artifacts/`、依赖目录或生成的工作进程资源。
- 变更工作进程时检查对应的 `worker.spec`、构建脚本、`src-tauri/tauri.conf.json` 的 `externalBin` 和 `resources`。可执行文件须与配套运行库、模型及服务端资源一起交付，安装后可离线运行。
- 更新版本时核对 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 和锁文件。调整第三方依赖或资源时核对固定版本、校验值、`scripts/collect-notices.mjs`、`THIRD_PARTY_NOTICES.md` 与许可证。

## 11. 文档与交付检查

- 新文档统一保存到仓库根目录下的 `docs/YYYYMMDD/主题名称.扩展名`。日期取生成当天的北京时间（Asia/Shanghai），先创建缺失目录。同一主题使用相同前缀，可追加 `-开发方案`、`-开发验收` 等后缀。仓库规范文件和用户指定位置的文件按指定位置保存。
- 接口、配置、取屏或任务包行为变化时，按需同步 `README.md`、`docs/CONTRACT.md`、`docs/跨设备任务包.md`、`vision/README.md` 和 `stream/README.md`。
- 纯文档修改只核对内容、路径、命令和差异，无需构建或启动应用。代码完成后无需新增单元测试。前端变更执行类型检查或构建，Rust 变更执行对应的 Cargo 检查。
- 真实设备输入和任务执行须在用户授权的设备与任务范围内进行。无设备验证不能证明真机操作、实际识别准确率或安装后的完整流程已通过。
- 交付前检查 `git status --short` 和差异，包括新增文件。确认没有重复实现、无关改动、用户数据、截图、配对码或临时文件。说明改动、复用或抽取的实现、实际验证结果及未验证项。
