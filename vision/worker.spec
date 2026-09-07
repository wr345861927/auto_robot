# PyInstaller build specification. Console stays enabled because Rust owns stdio.
from pathlib import Path
from PyInstaller.utils.hooks import collect_all, copy_metadata

project = Path(SPECPATH).parent
data, binaries, hidden = collect_all("rapidocr")
# The single canonical model directory is supplied explicitly below.
data = [(source, target) for source, target in data if "/models/" not in source.replace("\\", "/")]
ort_data, ort_binaries, ort_hidden = collect_all("onnxruntime")
data += ort_data + copy_metadata("rapidocr") + copy_metadata("onnxruntime")
data += [(str(project / "resources" / "vision" / "models"), "models")]
data += [(str(project / "resources" / "vision" / "licenses"), "licenses")]

analysis = Analysis(
    [str(project / "vision" / "worker.py")],
    pathex=[str(project / "vision")],
    binaries=binaries + ort_binaries,
    datas=data,
    hiddenimports=hidden + ort_hidden,
    excludes=["torch", "paddle", "openvino", "tensorrt", "tkinter", "matplotlib", "pytest"],
    noarchive=False,
)
pyz = PYZ(analysis.pure)
exe = EXE(
    pyz, analysis.scripts, [], exclude_binaries=True,
    name="vision-worker-x86_64-pc-windows-msvc", debug=False,
    bootloader_ignore_signals=False, strip=False, upx=False,
    console=True, contents_directory="vision",
)
collection = COLLECT(exe, analysis.binaries, analysis.datas, strip=False, upx=False, name="vision-worker")
