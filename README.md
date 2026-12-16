# Auto Robot

面向 Windows 10/11 x64 的本地 Android 自动化桌面工具。通过节点流程图配置截图识别、点击、OCR、控件查找、判断、循环与子流程。无需 Java、Python 或业务服务器；ADB 和离线识别引擎随安装包提供。

## 开源协议

Copyright (C) 2026 Auto Robot contributors

Auto Robot 的原创代码采用 [GNU 通用公共许可证第 3 版](LICENSE)（`GPL-3.0-only`）。分发修改版时，须按 GPL 第 3 版授权并注明修改及日期。分发可执行文件时，须按协议第 6 条向接收者提供该版本的完整对应源码或其获取方式。

第三方组件、模型和素材各自适用其原有许可，详见[第三方声明](THIRD_PARTY_NOTICES.md)。

## 使用

1. 安装 `artifacts` 中的 Windows 安装包并启动 Auto Robot。
2. 在手机开发者选项中开启 USB 调试，连接电脑，在手机上接受调试授权；也可以使用模拟器或无线调试配对。
3. 在“设备工作台”刷新设备、获取截图。截图坐标始终对应手机原始像素。
4. 进入“素材库”，从当前截图框选按钮并进行匹配验证；手动导入的素材需按实际设备校准，任务包内已校准的素材可直接沿用。
5. 在“任务库”新建任务或导入任务包，打开流程编辑器。为图像识别节点选择素材，为 OCR 节点框选区域，按需修改循环次数、判断公式、等待时间和耗材上限。含 OCR 或固定坐标的任务还需要在根任务的“任务设置 → 屏幕校准”中记录设备分辨率，子流程应在同一分辨率下校准。
6. 选择设备，先单步检查，再运行整个任务。右侧参数面板可打开子流程编辑其图片与 OCR 区域。
7. 在任务库设置本地计划。关闭窗口会进入托盘；从托盘明确退出才停止任务与定时器。

首次启动时任务库和素材库为空，请自行创建或导入。升级后会一次性清理旧版本的内置任务、子流程、素材及关联计划；自行创建、复制或导入的独立内容保留。

跨设备分享时，制作方在 A 手机完成素材验证，并为固定点、滑动及识别区域明确选择布局或图片锚点。新版任务包携带素材来源内容区和运行取屏配置，B 电脑导入后无需重新校准或修改全局取屏设置；支持同方向手机的分辨率、长宽比和黑边变化。横屏可按高度缩放并选择左右停靠，图片支持横纵不同倍率。完整流程见 [跨设备任务包](docs/跨设备任务包.md)。新导出包为版本 3，接收方需使用新版完整安装包。

### 在列表中一次读取多个数值

1. 在设备上打开目标页面，让至少两行完整可见。表格应有一列唯一的行名和一列或多列数值。
2. 在“流程编辑器 → 感知”添加“智能识别”，点击“自动识别当前屏幕”。如果发现多张表格，先选表，再把鼠标移到数值上核对截图中的位置。“查看 JSON”展示整表原文。
3. 点击所需的单元格，为每个字段设置变量名和读取类型。单个百分比按显示值读取，`-0.11%` 得到 `-0.11`。对 `25.1%/34.41%` 这类内容，可选“原文”“左值”或“右值”，分别得到完整文本、`25.1` 或 `34.41`。
4. 点击“应用配置”，连接“成功”“未找到”“异常”出口并保存任务。若变量名为 `value1`，条件表达式可用 `value1.number > 0`，原文保留在 `value1.text`。默认整表变量为 `table`，`table.data` 按行名保存各数值列的原文数组。
5. “另存为模板”可在本机其他任务复用字段配置。“识别模板”中可以应用或删除模板。任务包自带已经应用的配置，接收方无需先导入模板。

运行时按行名和数值列序号定位，行可换序，数值列的含义和顺序需要保持一致。若行名重复、多张表格符合条件、某个绑定缺失或数字格式不符，本次整组绑定失效并走“未找到”，不会保留上一轮的数值。设备、取屏或引擎错误走“异常”。已有的普通文字识别节点保留原有区域设置。

### 执行规则

- 一台设备一次执行一个任务，不同设备可以并行；任务内部可配置并行分支，运行时冻结任务及素材版本。
- 自动任务运行期间须先暂停，才能手动操作同一设备。恢复后会重新检查屏幕，避免使用之前识别的坐标。
- 图片未命中走 `notFound` 分支，条件判断走 `true`/`false` 分支；未处理错误暂停，断连使任务失败。
- 已经发出的点击不盲目重试。OCR 可填写“默认值”：未识别到可信文字或无法解析数字时，使用默认值并走成功分支；留空保持原有失败处理。开启数字解析时默认值须为有效数字（可填 0）。识别文本尾部的箭头等非数字符号会自动去除，支持千位分隔符（如 `-4,560 ↓` 得 `-4560`），分组不合法（如 `1,56`）仍视为无法解析。设备、截图或识别引擎异常仍按错误处理。
- 循环必须有次数或时长上限；洗炼和道具使用等节点可标记为耗材操作。
- 本地计划只在应用运行（含托盘）时生效，错过不补跑，同一计划的重复排队/运行会跳过。
- 控件树依赖 Android 应用是否暴露控件；游戏画布通常需要图片/OCR。文本输入仅支持 ADB 可可靠输入的基础英文、数字和符号。

## 开发与构建

需要 Node.js 22.12+、npm、Rust MSVC 稳定工具链、Visual Studio C++ Build Tools 和 Windows SDK。首次构建视觉进程需要 Python 3.11。安装后的最终用户不需要这些开发工具。

### 安装 Windows 原生构建环境

以下记录 2026-09-07 本机安装时使用的命令，在**管理员 PowerShell** 中按顺序执行，等待每个安装器完成。已安装完成的机器无需重复执行。Node.js、npm 和 Python 不属于本次安装范围。

| 工具 | 本次安装版本 | 目录 |
| --- | --- | --- |
| Rust MSVC stable | 1.98.1 | `D:\dev\rustup` |
| Cargo / rustup 命令目录 | Cargo 1.98.1 | `D:\dev\cargo\bin` |
| Visual Studio Build Tools 2022 | 17.14.39 | `D:\dev\VSBuildTools2022` |
| Windows SDK | 10.0.26100.9169 | `C:\Program Files (x86)\Windows Kits\10` |

Rust 的 `stable` 和 Build Tools 下载地址会随官方发布更新，上表是本次安装结果，不代表后续安装锁定这些版本。SDK 使用 [微软官方 SDK 下载页](https://learn.microsoft.com/en-us/windows/apps/windows-sdk/downloads)提供的 10.0.26100.9169 安装器。

**1. 下载官方安装器**

```powershell
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force D:\dev\toolchain-installers | Out-Null
Invoke-WebRequest 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' -OutFile D:\dev\toolchain-installers\rustup-init.exe
Invoke-WebRequest 'https://aka.ms/vs/17/release/vs_BuildTools.exe' -OutFile D:\dev\toolchain-installers\vs_BuildTools.exe
Invoke-WebRequest 'https://go.microsoft.com/fwlink/?linkid=2376216' -OutFile D:\dev\toolchain-installers\winsdksetup.exe
```

**2. 安装 Rust MSVC 稳定工具链到 D 盘**

此处跳过 rustup 的 MSVC 前置检查，因为下一步会单独安装 Build Tools 和 SDK。

```powershell
$env:CARGO_HOME = 'D:\dev\cargo'
$env:RUSTUP_HOME = 'D:\dev\rustup'
$env:RUSTUP_INIT_SKIP_MSVC_CHECK = '1'
& D:\dev\toolchain-installers\rustup-init.exe -y --default-host x86_64-pc-windows-msvc --default-toolchain stable --profile default --no-modify-path
if ($LASTEXITCODE -ne 0) { throw "Rust installer failed: $LASTEXITCODE" }
Remove-Item Env:RUSTUP_INIT_SKIP_MSVC_CHECK

# 保存到当前用户的环境变量，同时更新本次 PowerShell 会话。
[Environment]::SetEnvironmentVariable('CARGO_HOME', $env:CARGO_HOME, 'User')
[Environment]::SetEnvironmentVariable('RUSTUP_HOME', $env:RUSTUP_HOME, 'User')
$taskUserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($taskUserPath -split ';') -notcontains 'D:\dev\cargo\bin') {
    [Environment]::SetEnvironmentVariable('Path', ('D:\dev\cargo\bin;' + $taskUserPath), 'User')
}
$env:PATH = 'D:\dev\cargo\bin;' + $env:PATH
```

**3. 安装 Visual Studio C++ Build Tools**

独立安装到 `D:\dev\VSBuildTools2022`，保留已有 Visual Studio Community。Visual Studio 安装器、缓存及部分共享组件仍使用系统或既有共享目录。

```powershell
$taskVsProcess = Start-Process -FilePath D:\dev\toolchain-installers\vs_BuildTools.exe -ArgumentList '--quiet --wait --norestart --installPath D:\dev\VSBuildTools2022 --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64' -WindowStyle Hidden -Wait -PassThru
if ($taskVsProcess.ExitCode -notin @(0, 3010)) { throw "Build Tools installer failed: $($taskVsProcess.ExitCode)" }
Write-Output "Build Tools installer exit code: $($taskVsProcess.ExitCode)"
```

**4. 安装 Windows SDK**

本机已有 `C:\Program Files (x86)\Windows Kits\10` 共享目录。安装器拒绝通过 `/installpath D:\dev\WindowsKits\10` 改变目录，返回错误码 `1001`，因此本次经确认沿用现有 C 盘目录。以下命令省略 `/installpath`，安装 x64/x86 C++ 开发组件与签名工具。

```powershell
$taskSdkProcess = Start-Process -FilePath D:\dev\toolchain-installers\winsdksetup.exe -ArgumentList '/quiet /norestart /ceip off /features OptionId.DesktopCPPx64 OptionId.DesktopCPPx86 OptionId.SigningTools /log D:\dev\toolchain-installers\windows-sdk-install.log' -WindowStyle Hidden -Wait -PassThru
if ($taskSdkProcess.ExitCode -notin @(0, 3010)) { throw "Windows SDK installer failed: $($taskSdkProcess.ExitCode)" }
Write-Output "Windows SDK installer exit code: $($taskSdkProcess.ExitCode)"
```

两个安装器本次均返回 `0`；如果返回 `3010`，按提示重启 Windows 后再验证。安装完成后重新打开 PowerShell；使用 IDE 内置终端时先重启 IDE，以加载新环境变量。

**5. 验证环境**

```powershell
cargo --version
rustc --version
rustup show active-toolchain
cargo metadata --no-deps --format-version 1 --manifest-path .\src-tauri\Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }

# 最小编译和链接验证，只生成可执行文件，不运行。
New-Item -ItemType Directory -Force D:\dev\toolchain-installers\verification | Out-Null
Set-Content -LiteralPath D:\dev\toolchain-installers\verification\rust-msvc-check.rs -Value 'fn main() { println!("Rust MSVC toolchain ready"); }' -Encoding utf8
rustc D:\dev\toolchain-installers\verification\rust-msvc-check.rs --crate-name rust_msvc_check -o D:\dev\toolchain-installers\verification\rust-msvc-check.exe
if ($LASTEXITCODE -ne 0) { throw 'Rust MSVC compile/link verification failed' }
```

本次已通过项目 `cargo metadata` 和最小 Rust MSVC 编译、链接验证；这些检查不代表完整应用构建或运行验收。

### 启动与打包

```powershell
# 指向现代 Node；PATH 中的版本足够新时可省略
$env:AUTO_ROBOT_NODE = 'C:\path\to\node.exe'

# 首次准备视觉依赖和模型，然后启动完整桌面应用
.\scripts\prepare-vision.ps1
.\scripts\dev.ps1

# npm 依赖已安装时，可跳过重复安装
.\scripts\dev.ps1 -SkipInstall

# 构建离线 Windows 安装包；产物复制到 artifacts
.\scripts\build-windows.ps1

# 已准备依赖和视觉二进制时
.\scripts\build-windows.ps1 -SkipInstall -SkipVision

# 对已安装程序执行独立目录诊断，不发送手机操作
.\scripts\verify-installed.ps1 -Executable 'C:\Program Files\Auto Robot\auto-robot.exe'
```

视觉脚本支持的具体参数见 `vision/README.md`。如果本机 ADB 版本与项目固定版本不同，保留内置版本并在应用设置中选择自定义路径。

仅开发浏览器界面可使用 `npm run dev`。浏览器模式明确显示原生能力不可用，不会伪造设备或执行记录；ADB、数据库、运行和计划需要 Tauri 桌面进程。

## 项目组成

- `src/`：Vue 界面、节点编辑器、截图框选和 IPC 调用。
- `src-tauri/`：Rust ADB、SQLite、执行器、调度器、任务包、托盘。
- `vision/`：离线图像匹配/OCR JSON Lines worker 及模型清单。
- `scripts/`：开发、依赖准备和 Windows 打包。
- `docs/CONTRACT.md`：配置、命令和识别协议。
- `docs/ACCEPTANCE.md`：实际验证结果及需要真机验收的项目。

### 应用数据目录

在「设置 → 存储与历史」查看或打开当前目录。点击「更改目录」选择一个空文件夹，或点击「恢复默认目录」将最新数据迁回默认位置。两种操作都需要确认，都会自动迁移数据库、素材、截图和运行快照。数据库中包括任务、设置、计划、OCR 模板和日志。无需重启客户端。

迁移前请结束运行、暂停和排队中的任务，关闭素材验证窗口，并为目标目录预留足够空间。迁移期间暂停触发计划任务。完成复制和校验后客户端才会切换目录并清理原文件。取消或迁移失败时继续使用原目录。目标位置有同名数据时不会覆盖。

默认位置由系统提供。设置了 `AUTO_ROBOT_DATA_DIR` 时，该目录作为独立环境的默认位置。「恢复默认目录」会迁回这里。自定义位置记录在对应默认目录的 `data-location.json`，请保留此文件。如果自定义位置所在的磁盘不可用，请重新连接后再启动。

### 任务包和验证

在「素材库 → 自动验证 → 录屏视频」中选择本地 MP4、MOV、M4V、3GP、MKV、WebM 或 AVI 文件。无需连接设备。确认首帧、分辨率和验证范围后，点击「开始验证」。每轮读取一个视频，可在结果页换另一段录屏补采遗漏项。复核时能看到每项的来源文件、命中时间和视频坐标，点击「保存校准」才更新素材库。

建议使用未裁剪、无窗口边框、方向固定的全屏录制。验证使用按旋转信息转正后的视频像素。录屏与设备分辨率不同时，视频上的坐标不能直接当作设备点击坐标。应用只在本机读取视频画面，不上传或修改源文件。保存或放弃后清理临时复核图。

素材库的「验证当前页」和「自动验证」在「智能适配」下会学习同目录的常用倍率。同一分辨率和内容区中，至少 3 张不同图片可靠命中且倍率集中时，后续素材会优先尝试该倍率，再按需搜索其他倍率。复核页会标出「同目录学习倍率」。设备验证保存校准后，可靠结果可供同一设备下次验证使用。录屏视频仅在本轮内学习倍率。

连续采集和录屏视频验证都会跳过重复画面。倒计时或局部动画变化时，优先在变化区域查找，发现候选仍会检查整屏是否有多个相似位置。验证窗口显示跳过的重复帧数、局部检查帧数和学习倍率命中数。细微变化可能被当作视频噪声，遗漏时可在对应页面使用「验证当前页」补采。

任务 ZIP 包包含引用的子流程、图片和锚点，并保留制作方的素材校准与适配规则。接收设备运行时自动重新定位；包内未校准的素材仍需补充验证。导入不会自动运行。清理历史保留当前运行所需数据和素材。

不编写单元测试；交付验证使用类型检查、构建、真实桌面 IPC 冒烟、识别进程与最终安装包验证。未连接真实设备时，不能宣称已验证手机操作或游戏 OCR 准确率。

安装诊断会使用中文数据目录和只含 Windows 系统目录的 PATH，检查包内运行库、SQLite、ZIP 和真实 WebView IPC。`--self-check` 与 `--ipc-check` 仅用于显式诊断，必须另设 `AUTO_ROBOT_DATA_DIR`；运行前退出已有 Auto Robot 实例。诊断不会启动任务或触发设备输入。


## 并行分支

从节点栏添加“并行开始”，会自动创建配对的“并行汇合”和两条连线。在右侧增加或移除分支（2–4 条），将每条分支连接到自己的节点链，最后回到配对汇合；空分支可以直接连接汇合。复制或删除并行开始/汇合时，会一起处理配对节点及内部节点；移除分支会移除其内部节点，均可撤销。

所有分支完成后，汇合的成功出口只执行一次。各分支执行期间变量独立，汇合成功后，名称不冲突的结果会同步到主流程，可直接读取 `archer.number`、`shield.number`，并覆盖主流程中的旧同名值。同名结果由多个分支写入时不自动覆盖主流程，而是保留分支路径并记录提示。原有分支路径仍兼容，例如结果变量为 `parallelResult`、分支名为 `资源`，可在汇合后读取 `parallelResult.资源.ocr.number`。需要连续切换页面并执行操作时，将操作放入子流程并勾选“独占设备执行”；普通分支的单个设备操作可能交错。

并行汇合的异常出口用于处理未被分支内部处理的错误；连接后会取消其他分支，等待它们退出再执行异常路径。未连接时，整个任务暂停并保留各分支进度，已完成分支不会在恢复时重跑。“暂停中”表示仍在等待安全停点，只有“已暂停”后才能手动操作。单步时在日志栏选择分支；如果其他分支持有设备独占权限，需要先单步该分支或继续任务。

当前支持全部完成汇合，不支持嵌套并行、任意成功即汇合或一个任务内跨设备分支。最大时长、执行步数和耗材额度由所有分支共用。任务总时长包含暂停时间；等待节点被暂停打断后，恢复时重新等待该节点配置的时长。

## 截图与视频流

在“设置 → 设备连接 → 取屏方式”选择“截图”或“视频流”。默认截图；视频流可输入 1–60 FPS，默认 10 FPS。保存后生效。

节点“ADB 重新截图”始终执行 ADB 截图；“使用当前画面”在截图模式读取最新缓存，在视频流模式读取最新视频帧。并行 OCR 在视频流模式分别选帧，不保证同一帧。视频流首次取屏需启动，异常会回退 ADB 并输出原因；任务结束后释放编码器。既有节点默认仍为 ADB 重新截图，要使用视频流需将相关节点切换为“使用当前画面”。

开发环境先执行 `scripts/build-stream.ps1` 准备内置 scrcpy 服务端和解码器；Windows 打包脚本已包含此步骤。协议、生命周期与无设备验证说明见 `stream/README.md`。

## 跨设备任务包

支持素材独立缩放、顶部/居中/底部定位、图片锚点区域与动作适配，以及可选纯黑条检测。制作方配置后随任务包分享，接收者无需重复取点。旧任务的整屏比例定位需要制作方按实际布局检查。详见 [跨设备任务包](docs/跨设备任务包.md)。
