from pathlib import Path
from PyInstaller.utils.hooks import collect_all, copy_metadata

project = Path(SPECPATH).parent
data, binaries, hidden = collect_all("av")
data += copy_metadata("av") + copy_metadata("Pillow")
for package in ("psutil", "opencv-python", "numpy"):
    data += copy_metadata(package)
analysis = Analysis([str(project / "stream" / "worker.py")], pathex=[str(project / "stream"), str(project / "vision")], binaries=binaries,
                    datas=data, hiddenimports=hidden, excludes=["tkinter"], noarchive=False)
pyz = PYZ(analysis.pure)
exe = EXE(pyz, analysis.scripts, [], exclude_binaries=True,
          name="stream-worker-x86_64-pc-windows-msvc", console=True,
          contents_directory="stream", upx=False)
collection = COLLECT(exe, analysis.binaries, analysis.datas, name="stream-worker", upx=False)
