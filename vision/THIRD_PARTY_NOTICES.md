# Vision component third-party notices

The vision worker bundles the following open-source projects. Original distribution license files are retained by the frozen package and should accompany distribution. Versions of all Python packages are pinned in `requirements.lock.txt`.

| Component | License | Upstream |
| --- | --- | --- |
| CPython | Python Software Foundation License | https://www.python.org/ |
| RapidOCR 3.9.2 | Apache-2.0 | https://github.com/RapidAI/RapidOCR |
| PP-OCR models and preprocessing | Apache-2.0 | https://github.com/PaddlePaddle/PaddleOCR |
| ONNX Runtime 1.29.0 | MIT | https://github.com/microsoft/onnxruntime |
| OpenCV 4.12.0 | Apache-2.0 | https://github.com/opencv/opencv |
| opencv-python 4.12.0.88 packaging | MIT | https://github.com/opencv/opencv-python |
| NumPy 2.2.6 | BSD-3-Clause with bundled library notices | https://numpy.org/ |
| Pillow | MIT-CMU | https://python-pillow.github.io/ |
| Shapely / GEOS | BSD-3-Clause / LGPL-2.1 | https://github.com/shapely/shapely |
| pyclipper | MIT | https://github.com/fonttools/pyclipper |
| PyInstaller bootloader | GPL-2.0-or-later with application bundling exception | https://pyinstaller.org/ |

Model filenames, SHA-256 checksums, the official wheel URL, and its published SHA-256 are recorded in `models/manifest.json`. The recognition dictionary is extracted unchanged from the recognition model's ONNX `character` metadata. The models are downloaded as part of the pinned official RapidOCR wheel at build time. No model or font download is performed by the installed application.

Only CPU inference is included. No cloud OCR provider, external OCR server, or GPU driver is required. ONNX Runtime's Windows Visual C++ runtime requirements must be covered and verified by the application installer.
