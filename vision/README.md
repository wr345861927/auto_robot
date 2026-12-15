# Offline vision worker

This is a local child process, not an HTTP service. Rust sends UTF-8 JSON lines on stdin; stdout contains exactly one protocol response per request. Diagnostics go to stderr. Python 3.11 is required only on the build machine.

## Build

From the repository root, run `powershell -ExecutionPolicy Bypass -File scripts/prepare-vision.ps1`, then `powershell -ExecutionPolicy Bypass -File scripts/build-vision.ps1`. Dependencies and the official RapidOCR wheel are downloaded only in preparation. The wheel supplies PP-OCRv6 small detection/recognition and PP-OCRv4 direction classification models. The preparation script copies those exact models and extracts their embedded recognition dictionary to `resources/vision/models`, with a SHA-256 manifest.

On another build machine, pass `-PythonPath 'C:\path\to\python.exe'` to `prepare-vision.ps1` to select Python 3.11. For an installed worker check, run the project Python with `vision/smoke.py --executable 'C:\installed\vision-worker.exe' --output-dir 'artifacts\vision-installed'`.

The output executable is `src-tauri/binaries/vision-worker-x86_64-pc-windows-msvc.exe`. Its matching complete support directory is `resources/vision`. In an installed Windows application, `vision-worker.exe` and `vision/` must be siblings. Preserve the entire directory and Tauri's resource mapping. The executable deliberately uses the console subsystem for piped stdio; Rust launches it with a hidden window.

For development, set `AUTO_ROBOT_VISION_PYTHON` to the absolute `.venv/Scripts/python.exe` path. The source worker discovers models at `resources/vision/models`. Optional `AUTO_ROBOT_VISION_MODELS` overrides only the local model directory.

## Protocol

Each request uses `{ "protocolVersion": 1, "requestId": "unique-id", "operation": "hello" }`. Operations and fields follow `docs/CONTRACT.md`. `hello` verifies model checksums and initializes the CPU OCR engine, returning `ready: true` only on success. Runtime socket connections are explicitly disabled. Model resources are never fetched at runtime.

`match_templates` accepts a local screenshot, local template entries, threshold, ROI, and scales. It returns original screenshot pixel coordinates and the highest normalized grayscale correlation. Flat templates are rejected because they produce undefined matches. Out-of-bounds ROIs, invalid scales and malformed JSON return errors.

`ocr` returns accepted text plus every raw item and confidence. `rawText` includes low-confidence results for diagnosis. The worker does not alter punctuation, strip trailing digits, convert failures to zero, or make task decisions. Rust owns all numeric parsing. Empty text stays empty. A screenshot's orientation and resolution must be checked by Rust before acting on returned coordinates.

`smart_ocr` takes `imagePath` and optional `minConfidence` (default 0.6) and `layout`. It groups upright OCR boxes by row and repeated gaps, looking for one label column and at least one numeric column across two or more rows. Each entry in `tables` has `columns`, `rows` and an optional layout for the next frame. Uncertain values are null. Merged cells must agree across two crop sizes. The worker returns raw strings, confidence and original pixel bounds. Rust resolves the selected fields.

The first read scans the image. For a subsequent read, the worker checks dimensions and a hash of sampled pixels outside the value regions before trying batched recognition on cached regions. Changed surroundings, row labels, numeric format or insufficient confidence cause a fresh scan of the same frame. Animated backgrounds may trigger frequent scans. The response reports `method` as `scan` or `reuse`. The static import of `smart_ocr.py` in `worker.py` lets the existing PyInstaller specification package the module without another model or service.

`shutdown` responds before exiting. Closing stdin also exits. The Rust worker pool controls timeouts and cancellations. A worker handles one request at a time and reuses its OCR models.

## Validation

Run `vision/smoke.py` with the project Python to exercise the frozen executable. It generates a template and a sample image with Chinese text, English text and numbers. Use `--template` to supply your own local image.

The default output directory `vision/smoke-output/` is excluded from Git and source ZIPs. Reports can contain local paths, and the test scene contains a copy of the selected template. Review any custom output directory before sharing it.

Final acceptance still requires the installed application on a clean Windows x64 machine, offline startup, and calibrated screenshots from actual devices.
