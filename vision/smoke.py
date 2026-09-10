"""Manual packaging smoke: local generated images or an explicitly supplied template."""

import argparse
import json
from pathlib import Path
import subprocess
import sys

from PIL import Image, ImageDraw, ImageFont


ROOT = Path(__file__).resolve().parents[1]


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", action="store_true", help="Exercise Python source instead of the frozen executable")
    parser.add_argument("--template", type=Path)
    parser.add_argument("--executable", type=Path, help="Check a specific installed vision-worker.exe")
    parser.add_argument("--output-dir", type=Path)
    arguments = parser.parse_args()
    if arguments.source and arguments.executable:
        parser.error("--source and --executable are mutually exclusive")
    output_dir = (arguments.output_dir or ROOT / "vision" / "smoke-output").resolve()
    output_dir.mkdir(exist_ok=True, parents=True)
    if arguments.template:
        template = arguments.template.resolve()
    else:
        template = output_dir / "generated-template.png"
        fixture = Image.new("RGB", (96, 72), "white")
        fixture_draw = ImageDraw.Draw(fixture)
        fixture_draw.rectangle((7, 11, 62, 53), fill="navy")
        fixture_draw.ellipse((42, 23, 88, 67), fill="orange")
        fixture_draw.line((0, 71, 95, 0), fill="red", width=3)
        fixture.save(template)
    original = Image.open(template).convert("RGB")
    canvas = Image.new("RGB", (original.width + 220, original.height + 160), (42, 47, 53))
    canvas.paste(original, (83, 67))
    template_scene = output_dir / "template-scene.png"
    canvas.save(template_scene)
    sample = Image.new("RGB", (900, 240), "white")
    font_path = Path("C:/Windows/Fonts/msyh.ttc")
    if not font_path.is_file():
        raise RuntimeError("Microsoft YaHei font is required for the Chinese smoke fixture")
    draw = ImageDraw.Draw(sample)
    font = ImageFont.truetype(str(font_path), 48)
    draw.text((36, 22), "领取体力 Auto Robot", font=font, fill="black")
    draw.text((36, 110), "-3.9% +12.9 2026", font=font, fill="black")
    sample_path = output_dir / "中英数字.png"
    sample.save(sample_path)
    if arguments.source:
        command = [sys.executable, str(ROOT / "vision" / "worker.py")]
        cwd = ROOT
    elif arguments.executable:
        executable = arguments.executable.resolve(strict=True)
        cwd = executable.parent
        command = [str(executable)]
    else:
        cwd = ROOT / "vision" / "dist" / "vision-worker"
        command = [str(cwd / "vision-worker-x86_64-pc-windows-msvc.exe")]
    requests = [
        {"operation": "hello"},
        {"operation": "match_templates", "imagePath": str(template_scene), "templates": [{"id": "smoke-template", "path": str(template)}], "threshold": 0.99, "scales": [0.8, 1, 1.2], "roi": {"x": 50, "y": 40, "width": original.width + 100, "height": original.height + 100}},
        {"operation": "ocr", "imagePath": str(sample_path), "minConfidence": 0.6},
        {"operation": "ocr", "imagePath": str(sample_path), "roi": {"x": 0, "y": 0, "width": 10000, "height": 1}},
        {"operation": "shutdown"},
    ]
    for index, request in enumerate(requests):
        request.update(protocolVersion=1, requestId=f"smoke-{index}")
    completed = subprocess.run(command, input="".join(json.dumps(request, ensure_ascii=False) + "\n" for request in requests),
                               text=True, encoding="utf-8", capture_output=True, cwd=cwd, timeout=90,
                               creationflags=subprocess.CREATE_NO_WINDOW if sys.platform == "win32" else 0)
    responses = [json.loads(line) for line in completed.stdout.splitlines()]
    report = {"command": command, "exitCode": completed.returncode, "responses": responses, "stderr": completed.stderr,
              "limitation": "Generated text/template smoke only; no real-device gameplay acceptance."}
    report_path = output_dir / ("source-report.json" if arguments.source else "frozen-report.json")
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    if completed.returncode != 0 or len(responses) != len(requests):
        raise RuntimeError(f"Worker failed; see {report_path}")
    if any(not responses[index]["ok"] for index in (0, 1, 2, 4)) or responses[3]["ok"]:
        raise RuntimeError(f"Unexpected success/error responses; see {report_path}")
    match = responses[1]["result"]
    if not match["found"] or match["bounds"]["x"] != 83 or match["bounds"]["y"] != 67:
        raise RuntimeError(f"Template coordinates failed; see {report_path}")
    text = responses[2]["result"]["text"]
    if not all(value in text for value in ("领取体力", "Auto Robot", "3.9", "12.9", "2026")):
        raise RuntimeError(f"OCR sample did not preserve expected text; see {report_path}")
    print(json.dumps({"passed": True, "mode": "source" if arguments.source else "frozen", "matchScore": match["score"],
                      "ocrText": text, "report": str(report_path)}, ensure_ascii=False))


if __name__ == "__main__":
    main()
