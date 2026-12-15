# Third-party components

The application packages local runtimes and models needed for offline operation.

- Tauri and its official plugins: MIT / Apache-2.0; https://github.com/tauri-apps/tauri
- Vue, Vite, Pinia, Element Plus, Vue Flow: MIT; retain dependency package notices.
- Rust crates: resolved versions in `src-tauri/Cargo.lock`; their individual licenses apply.
- Android SDK Platform Tools 35.0.1: bundled component notices are in `resources/adb/NOTICE.txt`; file checksums and download origin are recorded in `resources/adb/manifest.json`.
- Python, OpenCV, RapidOCR, ONNX Runtime, NumPy, PyInstaller and recognition models: see `vision/README.md`, locked requirements, generated model manifest and bundled vision licenses.
- Microsoft Visual C++ Redistributable: distributed as the official signed installer; version and SHA-256 are recorded in `resources/prerequisites/manifest.json`.
- Microsoft Edge WebView2: the official offline runtime is embedded by the Tauri Windows bundler, under Microsoft's runtime redistribution terms.
- Earlier revisions included third-party game template images. The current distribution omits them. The project's GPL license grants no redistribution rights for those images.

The installation includes `licenses/` with collected npm and Rust package notices and an inventory. Python component notices accompany the `vision/` runtime. The project's generated lockfiles and bundled notices are authoritative for the final installed versions. No cloud recognition service is required or configured.

## Screen streaming

The optional video frame source includes scrcpy 3.3.4, PyAV 16.1.0 and its shared FFmpeg libraries, and Pillow 12.3.0. See `stream/THIRD_PARTY_NOTICES.md` in the source tree and `stream/THIRD_PARTY_NOTICES.md`, license metadata and `stream/licenses/` in the installed resources for source links and notices.
