# Auto Robot implementation contract

Windows x64, Tauri 2 + Vue 3. All JSON uses camelCase. Errors are plain descriptive strings. No HTTP server. This contract coordinates the initial implementation.

## Data

All persisted task, asset, profile, schedule, settings and run documents carry `schemaVersion:1`; drafts may omit it except tasks, and storage normalizes it on write. Nodes and edges use the enclosing task schema version. SQLite uses `user_version=1` and rejects newer schemas.

- `TaskDefinition`: `{schemaVersion:1,id,name,description,category,entryNodeId,nodes,edges,variables:{},limits:{maxDurationSecs:1800,maxSteps:10000,maxConsumables:0},calibration?:{width,height},updatedAt}`. category is `game`, `general`, or `subflow`.
- `NodeDefinition`: `{id,type,label,position:{x,y},params:{},breakpoint:false}`.
- Types: `screenshot`, `match`, `ocr`, `locate`, `click`, `longPress`, `swipe`, `key`, `text`, `launch`, `wait`, `setVariable`, `condition`, `loop`, `subflow`, `end`.
- `EdgeDefinition`: `{id,source,target,sourceHandle}`. Handles are `success`, `notFound`, `true`, `false`, `error`. Default success. Each source/handle has at most one edge. All graph cycles are forbidden; loop nodes invoke a separate subflow task. A missing success edge ends a task. A missing error edge pauses execution; device disconnection ends it.
- Node params: screenshot `{output:"screen"}`; match `{assetIds:[],threshold:0.85,roi?:Rect,scales:[1],output:"match",timeoutMinMs:10000,timeoutMaxMs:10000,pollIntervalMs:1000}`; ocr `{roi:Rect,output:"ocr",numeric:true,minConfidence:0.6}`; locate `{field:"text"|"resourceId"|"contentDesc",value,contains:false,output:"target"}`; click/longPress `{target:"match"|"target",x?,y?,durationMs:500,consumable:false}`; swipe `{x1,y1,x2,y2,durationMs:400}`; key `{code:"BACK"}`; text `{text}`; launch `{packageName}`; wait `{durationMs:1000}`; setVariable `{name,expression}`; condition `{expression}`; loop `{taskId,count:1,durationSecs:0,whileExpression?:string}`; subflow `{taskId}`; end `{message}`. Expression variables use dotted names such as `shield.number + archer.number > 0`, boolean `&&` / `||`, arithmetic and comparisons. No user code execution.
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

- Match timeout uses an inclusive integer millisecond range `timeoutMinMs` to `timeoutMaxMs` (0–300000). Each detection invocation samples once; polling does not resample. Equal bounds produce a fixed timeout. Legacy `timeoutMs` is used as the fallback for missing bounds. Screenshot and recognition work can finish after the selected timeout.
- Click `randomPoint` is a boolean option for image and control targets: true selects a random pixel inside the visible target bounds, false clicks the center. Missing values default to true for compatibility. Fixed-coordinate clicks and long presses ignore this option.
