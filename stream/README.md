# scrcpy video frame source

Software settings select `screenshot` (default) or `video`, with `streamFps` 1–60,
default 10. Video is H.264 at native size, 8 Mbps, audio/control disabled.

The helper measures original screen dimensions with one ADB screenshot at stream
startup. It reverses scrcpy's 8-pixel encoder size alignment when exporting PNGs,
so calibration, OCR regions and ADB input share the original screen coordinates.
A change in decoded video dimensions triggers a new measurement; incompatible
frames fall back to ADB instead of being stretched to an old calibration. This
adds a screenshot to startup, not to each video request. Runtime size errors show
both the current and calibrated dimensions.

- A node with `freshScreen:true` always uses `adb exec-out screencap -p`, regardless
  of software source. Existing post-action ADB screenshots remain enabled.
- A node with `freshScreen:false` uses the run's newest cached screenshot in screenshot
  mode, or requests the latest decoded video frame in video mode. The latter never
  returns the previous node's cached image instead of consulting the stream.
- Video mode allows match polling; each iteration obtains the current video frame.
  Screenshot cache mode still inspects only once. Parallel branches retain independent
  frame selection; they need not see exactly the same video frame.
- Action delays happen before frame selection. After an ADB action, forced capture or
  pause/recovery, a running stream is fenced to require a subsequent decoded frame.
  This avoids directly reusing the previously decoded frame, but is not proof that
  a game animation has settled: use a wait/match node when required.
- The first video request starts a per-device session. Decoding runs continuously and
  keeps one frame in memory. PNG conversion happens only on demand, with low compression.
  First-frame startup is bounded by 12 seconds; established requests wait at most 3 seconds.
  Frames older than 3 seconds, broken connections and decoder errors trigger ADB fallback.
  Failures cool down for 10 seconds before retrying startup. Source/fallback and age are logged.
- Run completion, settings changes and application exit release sessions. A helper with
  no requests exits after 30 seconds. Shutdown closes the video socket, stops the owned
  server process, removes only its own forwarding rule and unique device-side JAR.
- Preview auto-refresh follows the software source; the manual screenshot button and
  calibration command remain forced ADB captures. Preview refresh interval does not
  limit capture FPS. The screen inspector is not a full-rate video player.

Build: `powershell -File scripts/build-stream.ps1` (downloads pinned dependencies during
build, never at application runtime). The Windows packaging script includes this step.
Debug fallback uses `stream/dist/stream-worker/`; `AUTO_ROBOT_STREAM_PYTHON` may explicitly
select a Python interpreter with `stream/requirements.txt` installed.

Device-free checks: `.venv-stream/Scripts/python.exe stream/smoke.py` or the frozen
`stream-worker-x86_64-pc-windows-msvc.exe --self-check`. These use a loopback protocol
simulator and mock ADB commands: they do not access Android devices or run a task.
Real-device acceptance still needs FPS, OCR accuracy, orientation changes, reconnect,
temperature and cancellation checks on the user's phone.

## Video transport diagnostics

Debug builds write request IDs, stage timings, response sizes and worker stderr to
`%TEMP%\auto-robot-stream.log`. Set `AUTO_ROBOT_STREAM_LOG` to an existing-directory
file path to override it (also enables logging in release builds). Logs exclude PNG
payloads, rotate at 5 MiB, and retain at most one previous log. Python stage logs
require the updated helper or `AUTO_ROBOT_STREAM_PYTHON` source mode.

All ADB children use null stdin: the helper's stdin is reserved for JSON requests.
Inheriting it lets `adb shell` steal request bytes during repeated captures, causing
JSON errors or missing responses. A response without a request ID now fails promptly
instead of being silently ignored until the 13-second deadline.

The ignored Rust live check uses the production transport, requires an explicitly
selected connected device, and reads 20 frames at 500 ms intervals without phone input:

```powershell
$env:AUTO_ROBOT_STREAM_DEVICE = '192.168.1.100:37123' # current ADB connection address
cargo test --manifest-path src-tauri/Cargo.toml live_video_transport -- --ignored --nocapture
```

Set `AUTO_ROBOT_STREAM_PYTHON` to `.venv-stream\Scripts\python.exe` (absolute path)
to check source mode; leave it unset to check the frozen helper. Rebuild the helper
with `scripts/build-stream.ps1` after editing Python source before testing frozen mode.
