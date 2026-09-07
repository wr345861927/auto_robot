"""Build-time extraction of the models shipped in the pinned official wheel."""

import hashlib
import importlib.metadata
import json
from pathlib import Path
import shutil
import sys
import urllib.request

import onnxruntime as ort


ROOT = Path(__file__).resolve().parents[1]
DESTINATION = ROOT / "resources" / "vision" / "models"
VERSION = "3.9.2"
MODELS = {
    "Det": "PP-OCRv6_det_small.onnx",
    "Cls": "ch_ppocr_mobile_v2.0_cls_mobile.onnx",
    "Rec": "PP-OCRv6_rec_small.onnx",
}


def main():
    distribution = importlib.metadata.distribution("rapidocr")
    if distribution.version != VERSION:
        raise RuntimeError(f"Expected rapidocr {VERSION}, found {distribution.version}")
    DESTINATION.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(f"https://pypi.org/pypi/rapidocr/{VERSION}/json", timeout=60) as response:
        package = json.load(response)
    wheel = next(item for item in package["urls"] if item["filename"] == f"rapidocr-{VERSION}-py3-none-any.whl")
    source = {"package": f"rapidocr=={VERSION}", "url": wheel["url"], "wheelSha256": wheel["digests"]["sha256"],
              "upstream": "https://github.com/RapidAI/RapidOCR"}
    entries = []
    for name in MODELS.values():
        source_path = Path(distribution.locate_file(f"rapidocr/models/{name}"))
        if not source_path.is_file():
            raise RuntimeError(f"Pinned wheel does not contain {name}")
        destination = DESTINATION / name
        shutil.copyfile(source_path, destination)
        entries.append({"file": name, "sha256": hashlib.sha256(destination.read_bytes()).hexdigest(), "bytes": destination.stat().st_size})
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    session = ort.InferenceSession(str(DESTINATION / MODELS["Rec"]), sess_options=options, providers=["CPUExecutionProvider"])
    characters = session.get_modelmeta().custom_metadata_map.get("character")
    if not characters:
        raise RuntimeError("Pinned recognition model does not contain its character dictionary")
    dictionary = DESTINATION / "PP-OCRv6_rec_small.keys.txt"
    dictionary.write_text(characters, encoding="utf-8")
    entries.append({"file": dictionary.name, "sha256": hashlib.sha256(dictionary.read_bytes()).hexdigest(),
                    "bytes": dictionary.stat().st_size, "derivedFrom": MODELS["Rec"] + " ONNX metadata:character"})
    parameters = {"Global.log_level": "warning", "Global.text_score": 0.0,
                  "Det.limit_type": "max", "Det.limit_side_len": 960}
    for stage in MODELS:
        parameters.update({f"{stage}.engine_type": "onnxruntime", f"{stage}.lang_type": "ch",
                           f"{stage}.ocr_version": "PP-OCRv4" if stage == "Cls" else "PP-OCRv6",
                           f"{stage}.model_type": "mobile" if stage == "Cls" else "small"})
    manifest = {"schemaVersion": 1, "modelVersion": "rapidocr-3.9.2-ppocrv6-small", "source": source,
                "models": MODELS, "dictionary": dictionary.name, "parameters": parameters, "files": entries}
    (DESTINATION / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    license_root = DESTINATION.parent / "licenses"
    for package_distribution in importlib.metadata.distributions():
        package_name = package_distribution.metadata["Name"]
        for entry in package_distribution.files or []:
            if any(word in entry.name.lower() for word in ("license", "copying", "notice")):
                original = Path(package_distribution.locate_file(entry))
                if original.is_file() and original.stat().st_size < 2 * 1024 * 1024:
                    target = license_root / package_name / str(entry).replace("../", "")
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(original, target)
    python_license = Path(sys.base_prefix) / "LICENSE.txt"
    if python_license.is_file():
        license_root.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(python_license, license_root / "CPython-LICENSE.txt")
    shutil.copyfile(ROOT / "vision" / "THIRD_PARTY_NOTICES.md", license_root / "THIRD_PARTY_NOTICES.md")
    for label, url in {
        "RapidOCR-APACHE-2.0.txt": "https://raw.githubusercontent.com/RapidAI/RapidOCR/v3.9.2/LICENSE",
        "PaddleOCR-APACHE-2.0.txt": "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/main/LICENSE",
    }.items():
        with urllib.request.urlopen(url, timeout=60) as response:
            (license_root / label).write_bytes(response.read())
    print(f"Prepared {len(entries)} offline model resources from verified package version {VERSION}")


if __name__ == "__main__":
    main()
