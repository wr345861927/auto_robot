# Screen streaming components

- scrcpy server 3.3.4, Genymobile and contributors: Apache-2.0.
  Source and build instructions: https://github.com/Genymobile/scrcpy/tree/v3.3.4
  Bundled license: `scrcpy-LICENSE`.
  Server SHA-256: `8588238c9a5a00aa542906b6ec7e6d5541d9ffb9b5d0f6e1bc0e365e2303079e`.
- PyAV 16.1.0: BSD-3-Clause; source: https://github.com/PyAV-Org/PyAV/tree/v16.1.0
  Its binary wheel supplies dynamically loaded FFmpeg libraries. Actual linked versions,
  license strings and configure flags are recorded in `licenses/ffmpeg-build.json`.
  FFmpeg source: https://github.com/FFmpeg/FFmpeg/tree/n8.0
  PyAV wheel build sources: https://github.com/PyAV-Org/pyav-ffmpeg
  LGPL/GPL license texts are included under `licenses/`; keep these notices with distribution.
- Pillow 12.3.0: HPND; source: https://github.com/python-pillow/Pillow/tree/12.3.0
- PyInstaller 6.22.2 bootloader: GPL-2.0-or-later with the PyInstaller exception;
  source: https://github.com/pyinstaller/pyinstaller/tree/v6.22.2

PyAV and Pillow license metadata is bundled alongside their modules. The stream worker
is an independent process. Its Python source and build specification are in `stream/`;
rebuild with `scripts/build-stream.ps1`. FFmpeg is dynamically loaded from the helper's
support directory and can be replaced with an ABI-compatible build.

Verification also uses NumPy 2.2.6 (BSD-3-Clause), opencv-python 4.12.0.88
(MIT wrapper, Apache-2.0 OpenCV) and psutil 7.1.3 (BSD-3-Clause). Package
metadata and license texts are bundled with the stream worker.
