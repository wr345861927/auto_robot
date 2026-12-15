"""Package the source and source assets without downloaded build runtimes."""
from pathlib import Path
import zipfile

root = Path(__file__).resolve().parent.parent
output = root / "artifacts" / "Auto Robot_0.1.0_source.zip"
roots = ["src", "src-tauri", "scripts", "docs", "vision", "stream", "resources/licenses"]
excluded = {"target", "binaries", "gen", "build", "dist", "smoke-output", "__pycache__", ".venv"}
files = {file for file in root.iterdir() if file.is_file() and file.suffix != ".log"}
for folder in roots:
    for file in (root / folder).rglob("*"):
        if file.is_file() and not excluded.intersection(file.relative_to(root / folder).parts):
            files.add(file)
for folder in ["resources/adb", "resources/prerequisites"]:
    for file in (root / folder).glob("*"):
        if file.is_file() and file.suffix in {".json", ".txt", ".properties"}:
            files.add(file)
manifest = root / "resources/vision/models/manifest.json"
if manifest.exists():
    files.add(manifest)
output.parent.mkdir(exist_ok=True)
with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6, strict_timestamps=False) as archive:
    for file in sorted(files):
        archive.write(file, file.relative_to(root))
print(f"{output} ({len(files)} files, {output.stat().st_size:,} bytes)")
