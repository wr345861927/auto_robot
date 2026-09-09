# Auto Robot implementation contract

Windows x64, Tauri 2 + Vue 3. All JSON uses camelCase. Errors are plain descriptive strings. No HTTP server. This contract coordinates the initial implementation.

## Data

All persisted task, asset, profile, schedule, settings and run documents carry `schemaVersion:1`; drafts may omit it except tasks, and storage normalizes it on write. Nodes and edges use the enclosing task schema version. SQLite uses `user_version=1` and rejects newer schemas.

- `TaskDefinition`: `{schemaVersion:1,id,name,description,category,entryNodeId,nodes,edges,variables:{},limits:{maxDurationSecs:1800,maxSteps:10000,maxConsumables:0},calibration?:{width,height},updatedAt}`. category is `game`, `general`, or `subflow`.
- `NodeDefinition`: `{id,type,label,position:{x,y},params:{},breakpoint:false}`.
- Types: `screenshot`, `match`, `ocr`, `locate`, `click`, `longPress`, `swipe`, `key`, `text`, `launch`, `wait`, `setVariable`, `condition`, `loop`, `subflow`, `end`.
- `EdgeDefinition`: `{id,source,target,sourceHandle}`. Handles are `success`, `notFound`, `true`, `false`, `error`. Default success. Each source/handle has at most one edge. All graph cycles are forbidden; loop nodes invoke a separate subflow task. A missing success edge ends a task. A missing error edge pauses execution; device disconnection ends it.
- Node params: screenshot `{output:"screen"}`; match `{assetIds:[],threshold:0.85,roi?:Rect,scales:[1],output:"match",timeoutMs:10000,pollIntervalMs:1000}`; ocr `{roi:Rect,output:"ocr",numeric:true,minConfidence:0.6,defaultValue?:string}`; locate `{field:"text"|"resourceId"|"contentDesc",value,contains:false,output:"target"}`; click/longPress `{target:"match"|"target",x?,y?,durationMs:500,consumable:false}`; swipe `{x1,y1,x2,y2,durationMs:400}`; key `{code:"BACK"}`; text `{text}`; launch `{packageName}`; wait `{durationMs:1000}`; setVariable `{name,expression}`; condition `{expression}`; loop `{taskId,count:1,durationSecs:0,whileExpression?:string}`; subflow `{taskId}`; end `{message}`. Expression variables use dotted names such as `shield.number + archer.number > 0`, boolean `&&` / `||`, arithmetic and comparisons. No user code execution.
- `AssetDefinition`: `{id,name,path,width,height,calibrated:false,referenceWidth?:number,referenceHeight?:number,verifiedAt?:string,createdAt}`. Imported old assets remain uncalibrated; cropped assets carry dimensions but require a successful inspect verification.
- `DeviceInfo`: `{serial,state,model,androidVersion?,width?,height?}`. `DeviceProfile`: `{serial,name,calibration?:{width,height}}`.
- `ScheduleDefinition`: `{id,name,taskId,deviceSerial,enabled,kind:"daily"|"weekly"|"interval",time:"09:00",weekdays:[1,2,3,4,5],intervalMinutes:60,nextRunAt?:string,lastRunAt?:string}`. Weekdays Monday=1, Sunday=7; use PC local timezone.
- `Settings`: `{adbPath:"",previewIntervalMs:1000,retentionDays:7,visionWorkers:2}`.
- `RunRecord`: `{id,taskId,taskName,deviceSerial,status,startedAt,finishedAt?,currentNodeId?,error?,steps:0}`. Status `queued`, `running`, `paused`, `completed`, `failed`, `stopped`, `interrupted`.
- `LogEntry`: `{id,runId,at,level,nodeId?,message,data?}`.
- `Frame`: `{id,serial,path,dataUrl,width,height,capturedAt}`. `Rect`: `{x,y,width,height}` in original screenshot pixels.

## Tauri commands (argument object)

The end node also accepts `status: "failed"` to terminate the entire run with its message; absent status means a normal end.

- `bootstrap {}` -> `{tasks,assets,profiles,schedules,runs,settings,dataDir,visionReady}`
- `list_devices {}` -> DeviceInfo[]; `connect_device {address}`; `pair_device {address,code}`; `disconnect_device {serial}`
- `capture_screen {serial}` -> Frame; `get_ui_tree {serial}` -> flat nodes `{text,resourceId,contentDesc,bounds:Rect,className}`[]
- `manual_action {serial,action}` -> void; action has node type and corresponding params flattened.
- `save_task {task}` -> TaskDefinition; `delete_task {id}`; `validate_task {task}` -> string[]
- `save_profile {profile}`; `save_settings {settings}`
- `crop_asset {frameId,name,rect}` -> AssetDefinition; `import_asset {path}` -> AssetDefinition; `asset_image {id}` -> data URL string; `delete_asset {id}`
- `inspect_frame {frameId,kind,params}` -> vision result; kind `match` or `ocr`; successful image match marks assets verified for frame dimensions.
- `save_schedule {schedule}`; `delete_schedule {id}`
- `start_run {taskId,serial,stepMode:false}` -> run ID; `control_run {runId,action}` (`pause`,`resume`,`step`,`stop`); `stop_all {}`
- `list_runs {}` -> RunRecord[]; `get_run_logs {runId}` -> LogEntry[]
- `export_task {taskId,path}`; `import_task {path}` -> imported TaskDefinition[]; `cleanup_history {}`; `open_data_dir {}`

Events: `run-updated` (RunRecord), `run-log` (LogEntry). Poll devices and refresh bootstrap as needed. No mock data in desktop mode; browser-only UI may display a clear native-unavailable notice and permit editing unsaved drafts.

## Vision stdio worker

Requests: `{protocolVersion:1,requestId,operation, ...params}` JSONL. Response `{protocolVersion:1,requestId,ok,result?,error?}`. stdout protocol only; stderr diagnostics. Operations `hello`, `match_templates`, `ocr`, `shutdown`. Rust passes `imagePath`, and matching `templates:[{id,path}]`, `threshold`, optional `roi`, `scales`; OCR accepts optional `roi`, `minConfidence`. Match result `{found,assetId?,score,bounds?}`. OCR result `{text,confidence,items:[{text,confidence,bounds}],...}`. Numeric parsing is Rust responsibility. Worker uses ONLY supplied local models under its bundled models directory; no downloads. Development env `AUTO_ROBOT_VISION_PYTHON` + source `vision/worker.py`; release resolves bundled worker. Two workers maximum by default.

## Resource layout

Root owns `resources/presets/tasks.json`, `resources/presets/assets.json`, and `resources/presets/images/`. Assets paths in manifest are relative to the presets directory. Rust seeds these into app-data on first launch and uses managed absolute paths afterwards. `resources/adb/` contains bundled Windows platform tools. `resources/vision/` contains frozen support files/models. Executable `src-tauri/binaries/vision-worker-x86_64-pc-windows-msvc.exe`. Root build scripts prepare resources; Tauri bundles them preserving directory layout.

- Match timeout is a fixed `timeoutMs` (0–300000 milliseconds, default 10000). Legacy range parameters fall back to `timeoutMaxMs` when `timeoutMs` is absent; no random match timeout remains. Recognition completion may exceed the timeout.
- Click `randomPoint` is a boolean option for image and control targets: true selects a random pixel inside the visible target bounds, false clicks the center. Missing values default to true for compatibility. Fixed-coordinate clicks and long presses ignore this option.

OCR defaultValue: a nonblank string replaces unrecognized/low-confidence text or invalid numeric recognition and routes to success. Numeric mode requires a parseable default. Effective output fields text, number, numericValid and found reflect the fallback; usedDefault indicates substitution, while rawText, confidence and items preserve recognition evidence. Blank/missing defaults preserve existing behavior; device, screenshot and worker errors do not use the fallback.


## Structured parallel execution

- `parallel` params: `{joinId,output:"parallelResult",branches:[{id,name},...]}` (2–4 branches). Every branch id is a dynamic source handle with one edge. `join` params: `{parallelId}`; join exposes `success` and `error`. Pairs and branch ownership must be valid; no cross-branch edges, outside entries, missing successful paths, early end nodes or nested parallel (including transitive subflow calls). Conditions must connect both true and false paths to the join.
- Each branch receives independent variables and locator metadata. On join, values written by each branch appear under `output.branchName`; inherited, untouched variables are not re-exported (avoids recursively copying prior parallel results in loops). On successful join, uniquely named writes are also copied into parent variables, replacing old values and locator provenance; downstream expressions can use `archer.number` directly. Writes shared by multiple branches, or named the same as the group output, stay namespaced with a warning and leave the parent value unchanged. Failed groups never promote partial results. Names are expression identifiers. Successful locator provenance is carried into the parent so a dotted result target can be re-detected before clicking. Every group invocation replaces its result object.
- All branches succeed before join-success executes once. A branch-local error edge can recover. Otherwise, when join-error is wired, siblings are cancelled and drained before join-error executes; successful partial results and `output.error` remain available. Without join-error, the entire run pauses in place: finished branches remain finished, and active subflow call stacks are retained for recovery. Explicit failed-end, stop, disconnect and global limits terminate as documented; global failures cannot be caught by join-error.
- `subflow.exclusive:true` holds logical device ownership through all nested calls and releases it on return, cancellation or unwind. Such a subflow cannot invoke parallel. Automatic screenshots and UI reads also respect ownership. Re-detection and sending a device action hold the same logical ownership. Individual physical commands still use the device I/O mutex. Separate non-exclusive actions can interleave; use exclusive subflows for page-level sequences. Existing vision worker limits continue to apply.
- All branches share the root deadline, atomic step counter and consumable budget. Pause requests invalidate recognition in every context via a revision number. `pausing` means some branches have not reached a safe point; manual actions are allowed only once the run is `paused`. Pending recognition may be cancelled; a wait interrupted by a pause restarts that node's wait on recovery. Root wall-clock limits include pauses, consistent with existing execution.
- `control_run` also accepts `action:"step:<branchId>"`; plain `step` selects main. Only a paused branch may be stepped. If another branch holds exclusive ownership, step is rejected with instructions to step that owner or resume the run. In-flight device actions are never replayed automatically after pause/cancellation.
- Runs add `currentNodeIds:string[]` and `activities:[{id,name,taskId,nodeId,status}]`. Branch status: pending/running/waitingDevice/paused/joining/completed/failed/cancelled. Serial `currentNodeId` remains available. Run status adds `pausing`; scheduling, startup recovery, cleanup and manual control treat it as active. Logs add `data.branchId`, `data.branchName`, `data.taskId`.
- Parallel structure stays within existing nodes/edges and schemaVersion 1. Snapshot and ZIP serialization preserve pair ids, branch handles, output names and exclusive options. Existing serial tasks retain their graph semantics.
- Explicit device-free integration diagnostic: set `AUTO_ROBOT_DATA_DIR` to a diagnostics directory, then execute `auto-robot.exe --parallel-check --report <report.json>`. It creates a unique child directory, exercises interpreter/concurrency/ZIP boundaries and never queries or controls an Android device. It does not launch the normal desktop UI.

- Click, longPress and swipe accept optional `delayMinMs` / `delayMaxMs`. Both absent, null or blank means no added delay. Otherwise both bounds must be integer milliseconds with 0 <= min <= max <= 3600000. Each action invocation samples once from the inclusive range and waits before acquiring device ownership and obtaining a screenshot according to freshScreen or re-detecting the target. Equal bounds mean fixed delay. The wait supports pause, stop, cancellation and root limits; recovery after an interrupted wait restarts the action and samples again. Existing enclosing exclusive subflows retain their ownership. Long-press and swipe durationMs still describe the gesture duration.

- Every node accepts optional boolean `params.freshScreen` (default true for new and legacy nodes). It controls existing screen acquisition points; pure logic nodes do not acquire extra screenshots. With true, existing fresh-screen and post-action capture behavior is preserved. With false, screenshot/match/OCR/action targeting use the latest available frame from this run; actions skip post-action capture. Click and longPress use their own flag, not the preceding locator node flag. Match reuse performs one inspection and returns success/notFound without polling a stale frame; locate still queries the live UI tree.
- Frame cache is shared by the run and its parallel branches/subflows, never across runs/devices. A missing file, empty cache or changed pause/resume revision triggers fresh capture with calibration checks. Cache access and fallback capture respect reentrant device ownership. Cached frames are intentionally retained after actions in reuse mode; users must enable freshScreen on the next screen-dependent node when they require the changed page. Logs identify cache reuse, automatic fallback capture and skipped post-action capture.

- Parallel entry honors `freshScreen` before launching any branch: true (including omitted legacy values) captures one new frame into the run cache; false skips entry capture. Branch nodes retain their own flags, so reuse-mode OCR/match nodes can consume this shared frame. Entry capture failure does not launch branches and uses the existing join error path; interruption during preparation retries preparation after resume. Nonvisual parallel diagnostics explicitly disable entry capture.

## Screen source selection

- App settings add `screenSource: "screenshot" | "video"` (default screenshot) and integer `streamFps: 1..60` (default 10). Missing legacy fields are supplied on bootstrap. Settings changes stop existing sessions; the next video request uses new configuration.
- These rules supersede prior cache-only freshScreen descriptions: `freshScreen:true` always means ADB screencap, including post-action capture. `freshScreen:false` obtains the run cache in screenshot mode, but the current decoded frame on every request in video mode. Video never reuses the previous node cache as its selected source. Empty screenshot cache and unavailable video fall back to ADB.
- Video mode supports match polling using the latest stream frame; screenshot cache mode checks only once. Parallel entry honors forced ADB capture; video branches select their own latest frames. Pure logic nodes have no extra frame reads.
- Sessions are per-device, video-only, use pinned scrcpy 3.3.4/H.264, original dimensions and configured max FPS. PyAV decoding holds one current frame; PNG conversion happens on demand. Decode/connection failure, no usable frame, cancellation, settings changes, idle timeout and run completion are handled by the stream manager. Commands and video transport use independent channels. Frame dimensions still pass existing calibration checks.
- Logs identify adb/cache/video source, sequence, local decode time, age and fallback reason. `capturedAt` for video is host decode time, not an assertion of device capture time. A frame-sequence fence after actions and pause/resume requests a subsequent decoded frame; it does not certify that UI animation has settled.
- `capture_screen` accepts optional `fresh` (default true); automatic preview passes false to follow software source, manual capture and calibration remain true. Preview refresh frequency is separate from stream capture FPS.
- Video preview passes `videoOnly: true` to display the latest decoded stream frame without ADB screenshot fallback. Stream errors stop automatic refresh and are shown to the user; explicit manual capture still uses ADB. Runtime nodes retain their existing fallback behavior.
