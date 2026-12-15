"""Offline image operations over UTF-8 JSONL; only Rust may operate devices."""

from __future__ import annotations

import contextlib
import hashlib
import json
import math
import os
from pathlib import Path
import socket
import sys
import time


PROTOCOL_VERSION = 1
MAX_LINE_BYTES = 1024 * 1024


def deny_network(*_args, **_kwargs):
    raise RuntimeError("Vision worker is offline; network access is disabled")


# Third-party fallbacks must never download missing models or fonts at runtime.
socket.create_connection = deny_network
socket.socket.connect = deny_network
socket.socket.connect_ex = deny_network

with contextlib.redirect_stdout(sys.stderr):
    import cv2
    import numpy as np

if __package__:
    from .smart_ocr import analyze as analyze_table
    from .scale_search import Frame, Pattern
    from .template_matching import content_bounds, distinct, peaks, scaled_template
else:
    from smart_ocr import analyze as analyze_table
    from scale_search import Frame, Pattern
    from template_matching import content_bounds, distinct, peaks, scaled_template

cv2.setNumThreads(1)


def model_directory() -> Path:
    configured = os.environ.get("AUTO_ROBOT_VISION_MODELS")
    if configured:
        return Path(configured).resolve()
    if getattr(sys, "frozen", False):
        return Path(sys._MEIPASS) / "models"
    return Path(__file__).resolve().parents[1] / "resources" / "vision" / "models"


def finite_number(value, label: str, minimum=None, maximum=None) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ValueError(f"{label} must be a number")
    number = float(value)
    if not math.isfinite(number):
        raise ValueError(f"{label} must be finite")
    if minimum is not None and number < minimum:
        raise ValueError(f"{label} must be at least {minimum}")
    if maximum is not None and number > maximum:
        raise ValueError(f"{label} must be at most {maximum}")
    return number


def read_image(path_value):
    if not isinstance(path_value, str) or not path_value:
        raise ValueError("image path is required")
    path = Path(path_value)
    if not path.is_absolute() or not path.is_file():
        raise ValueError(f"Local image does not exist: {path}")
    if path.stat().st_size > 64 * 1024 * 1024:
        raise ValueError("Image exceeds the 64 MiB file limit")
    # imdecode avoids Windows cv2.imread failures for Chinese file names.
    image = cv2.imdecode(np.frombuffer(path.read_bytes(), dtype=np.uint8), cv2.IMREAD_COLOR)
    if image is None or image.size == 0:
        raise ValueError(f"Image could not be decoded: {path.name}")
    if image.shape[0] * image.shape[1] > 40_000_000:
        raise ValueError("Decoded image exceeds the 40 megapixel limit")
    return image


def crop_roi(image, roi):
    if roi is None:
        return image, 0, 0
    if not isinstance(roi, dict):
        raise ValueError("roi must be a rectangle")
    values = [finite_number(roi.get(key), f"roi.{key}") for key in ("x", "y", "width", "height")]
    x, y = math.floor(values[0]), math.floor(values[1])
    right, bottom = math.ceil(values[0] + values[2]), math.ceil(values[1] + values[3])
    if values[2] <= 0 or values[3] <= 0 or x < 0 or y < 0 or right > image.shape[1] or bottom > image.shape[0]:
        raise ValueError("ROI is empty or outside the screenshot")
    return image[y:bottom, x:right], x, y


class VisionWorker:
    def __init__(self):
        self.models = model_directory()
        self.manifest = None
        self.engine = None

    def verify_models(self):
        if self.manifest is not None:
            return self.manifest
        manifest_path = self.models / "manifest.json"
        if not manifest_path.is_file():
            raise RuntimeError("Offline OCR models are missing; run scripts/prepare-vision.ps1 during development")
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        for item in manifest["files"]:
            filename = item["file"]
            if Path(filename).name != filename:
                raise RuntimeError("Invalid bundled OCR model filename")
            file = self.models / filename
            if not file.is_file():
                raise RuntimeError(f"Bundled OCR resource is missing: {filename}")
            digest = hashlib.sha256(file.read_bytes()).hexdigest()
            if digest != item["sha256"]:
                raise RuntimeError(f"Bundled OCR resource checksum mismatch: {filename}")
        self.manifest = manifest
        return manifest

    def get_engine(self):
        if self.engine is not None:
            return self.engine
        manifest = self.verify_models()
        params = dict(manifest["parameters"])
        for stage in ("Det", "Cls", "Rec"):
            params[f"{stage}.model_path"] = str(self.models / manifest["models"][stage])
        if manifest.get("dictionary"):
            params["Rec.rec_keys_path"] = str(self.models / manifest["dictionary"])
        params.update({
            "EngineConfig.onnxruntime.intra_op_num_threads": 2,
            "EngineConfig.onnxruntime.inter_op_num_threads": 1,
            "EngineConfig.onnxruntime.use_cuda": False,
            "EngineConfig.onnxruntime.use_dml": False,
        })
        with contextlib.redirect_stdout(sys.stderr):
            from rapidocr import RapidOCR, EngineType, LangDet, LangCls, LangRec, ModelType, OCRVersion
            for stage, language_enum in (("Det", LangDet), ("Cls", LangCls), ("Rec", LangRec)):
                params[f"{stage}.engine_type"] = EngineType(params[f"{stage}.engine_type"])
                params[f"{stage}.lang_type"] = language_enum(params[f"{stage}.lang_type"])
                params[f"{stage}.model_type"] = ModelType(params[f"{stage}.model_type"])
                params[f"{stage}.ocr_version"] = OCRVersion(params[f"{stage}.ocr_version"])
            self.engine = RapidOCR(params=params)
        return self.engine

    def hello(self):
        manifest = self.verify_models()
        self.get_engine()
        return {"ready": True, "engine": "rapidocr-onnxruntime-cpu", "modelVersion": manifest["modelVersion"],
                "operations": ["hello", "match_templates", "ocr", "smart_ocr", "viewport", "shutdown"],
                "matchingVersions": [2, 3], "offline": True}

    def viewport(self, request):
        image = read_image(request.get("imagePath"))
        return content_bounds(image)

    def match_templates(self, request):
        source, offset_x, offset_y = crop_roi(read_image(request.get("imagePath")), request.get("roi"))
        source = cv2.cvtColor(source, cv2.COLOR_BGR2GRAY)
        threshold = finite_number(request.get("threshold", 0.85), "threshold", 0, 1)
        templates = request.get("templates")
        if not isinstance(templates, list) or not 1 <= len(templates) <= 64:
            raise ValueError("templates must contain between 1 and 64 local assets")
        unique = request.get("requireUnique", False)
        if not isinstance(unique, bool):
            raise ValueError("requireUnique must be boolean")
        candidates = []
        best = {"found": False, "score": 0.0}
        matching_version = 2
        mode = request.get("matchMode")
        frame = Frame(source)
        for template in templates:
            if not isinstance(template, dict) or not isinstance(template.get("id"), str):
                raise ValueError("Each template requires an id and a local path")
            if "scalesXY" in template:
                if "scales" in template:
                    raise ValueError("A template cannot contain both scales and scalesXY")
                matching_version = 3
                values = template["scalesXY"]
                if not isinstance(values, list) or not 1 <= len(values) <= 256:
                    raise ValueError("scalesXY must contain between 1 and 256 values")
                scales = []
                for value in values:
                    if not isinstance(value, dict):
                        raise ValueError("Each scalesXY value requires x and y")
                    scales.append((finite_number(value.get("x"), "scaleX", 0.1, 5),
                                   finite_number(value.get("y"), "scaleY", 0.1, 5)))
            else:
                values = template.get("scales", request.get("scales", [1]))
                if not isinstance(values, list) or not 1 <= len(values) <= 256:
                    raise ValueError("scales must contain between 1 and 256 values")
                values = [finite_number(value, "scale", 0.1, 5) for value in values]
                scales = [(value, value) for value in values]
            original = cv2.cvtColor(read_image(template.get("path")), cv2.COLOR_BGR2GRAY)
            if mode and mode != "legacy":
                pattern = Pattern(original, template["id"], mode, template.get("mask"), template.get("stableVerified"))
                hint = template.get("scaleHint")
                if hint:
                    hint = {"x": finite_number(hint.get("x"), "hintX", 0.1, 5),
                            "y": finite_number(hint.get("y"), "hintY", 0.1, 5)}
                learn = mode == "smart" and template.get("learnScale") and not hint
                verify_position = unique or learn or template.get("stableVerified")
                winner, alternatives = pattern.search(frame, scales, threshold, 2 if verify_position else 1, hint)
                if mode == "smart" and template.get("learnScale") and winner.get("method") != "cached" and not winner.get("requiresReview"):
                    if hint and not unique and winner["score"] >= 0.95:
                        winner, alternatives = pattern.search(frame, scales, threshold, 2, hint)
                    if alternatives and all(not distinct(winner["bounds"], alt["bounds"]) for alt in alternatives):
                        winner["learnScale"] = True
                if "bounds" not in winner:
                    continue
                for item in alternatives or [winner]:
                    item["assetId"] = template["id"]
                    item["bounds"]["x"] += offset_x
                    item["bounds"]["y"] += offset_y
                    item["found"] = item["score"] >= threshold
                    if item.get("requiresReview"):
                        if not template.get("stableVerified"):
                            item.update(found=False, reason="needsReview")
                        elif len(alternatives) > 1:
                            item.update(found=False, reason="ambiguous")
                    if item["scaleX"] == item["scaleY"]:
                        item["scale"] = item["scaleX"]
                    if (item["found"], item["score"]) > (best["found"], best["score"]):
                        best = item
                    if item["found"]:
                        candidates.append(item)
                continue
            checked = set()
            local_best = {"score": 0.0, "scaleX": scales[0][0], "scaleY": scales[0][1]}
            def inspect(scale_x, scale_y):
                nonlocal best, local_best
                width = max(1, round(original.shape[1] * scale_x))
                height = max(1, round(original.shape[0] * scale_y))
                if len(checked) >= 256 or (width, height) in checked or width > source.shape[1] or height > source.shape[0]:
                    return
                checked.add((width, height))
                candidate = scaled_template(original, width, height, template['id'])
                for rank, score, location in peaks(source, candidate, 2 if unique else 1):
                    if not math.isfinite(score):
                        break
                    item = {"found": score >= threshold, "assetId": template["id"], "score": float(score),
                            "bounds": {"x": location[0] + offset_x, "y": location[1] + offset_y, "width": width, "height": height},
                            "scaleX": scale_x, "scaleY": scale_y}
                    if scale_x == scale_y:
                        item["scale"] = scale_x
                    if score > best["score"]:
                        best = item
                    if rank == 0 and score > local_best["score"]:
                        local_best = item
                    if unique and score >= threshold:
                        candidates.append(item)
            for scale_x, scale_y in scales:
                inspect(scale_x, scale_y)
            if request.get("refineScales") and local_best["score"] >= 0.45:
                center_x, center_y = local_best["scaleX"], local_best["scaleY"]
                for delta in (-0.025, -0.02, -0.015, -0.01, -0.005, 0.005, 0.01, 0.015, 0.02, 0.025):
                    scale_x, scale_y = center_x * (1 + delta), center_y * (1 + delta)
                    if 0.1 <= scale_x <= 5 and 0.1 <= scale_y <= 5:
                        inspect(scale_x, scale_y)
        if best["found"] and (unique or best.get("requiresReview")):
            a = best["bounds"]
            for other in candidates:
                b = other["bounds"]
                if distinct(a, b):
                    best.update(found=False, reason="ambiguous", alternativeScore=other["score"])
                    break
        if not best["found"]:
            if mode and "scaleX" in best:
                best["suggestedScale"] = {"x": best["scaleX"], "y": best["scaleY"]}
            best.pop("assetId", None)
            best.pop("bounds", None)
            best.pop("scale", None)
            best.pop("scaleX", None)
            best.pop("scaleY", None)
            best.setdefault("reason", "belowThreshold")
        best["matchingVersion"] = matching_version
        return best

    def text_items(self, image, offset_x=0, offset_y=0, upright=False):
        with contextlib.redirect_stdout(sys.stderr):
            engine = self.get_engine()
            # RapidOCR 会保留调用参数，不能让横排识别改变普通 OCR 的方向策略。
            previous = engine.use_cls
            try:
                output = engine(image, use_cls=False if upright else previous)
            finally:
                engine.use_cls = previous
        items = []
        boxes, texts, scores = output.boxes, output.txts, output.scores
        if boxes is not None and texts is not None and scores is not None:
            for box, text, confidence in zip(boxes, texts, scores):
                confidence = float(confidence)
                if not math.isfinite(confidence):
                    continue
                points = np.asarray(box)
                left = max(0, int(math.floor(float(points[:, 0].min()))))
                top = max(0, int(math.floor(float(points[:, 1].min()))))
                right = min(image.shape[1], int(math.ceil(float(points[:, 0].max()))))
                bottom = min(image.shape[0], int(math.ceil(float(points[:, 1].max()))))
                items.append({"text": str(text), "confidence": confidence, "bounds": {
                    "x": left + offset_x, "y": top + offset_y, "width": max(0, right - left), "height": max(0, bottom - top)}})
        return items

    def ocr(self, request):
        image, offset_x, offset_y = crop_roi(read_image(request.get("imagePath")), request.get("roi"))
        minimum = finite_number(request.get("minConfidence", 0.6), "minConfidence", 0, 1)
        items = self.text_items(image, offset_x, offset_y)
        accepted = [item for item in items if item["confidence"] >= minimum]
        # Preserve punctuation and raw strings. Rust owns numeric parsing and decisions.
        return {"text": "\n".join(item["text"] for item in accepted), "rawText": "\n".join(item["text"] for item in items),
                "confidence": min((item["confidence"] for item in accepted), default=0.0), "items": items}

    def dispatch(self, request):
        if not isinstance(request, dict) or request.get("protocolVersion") != PROTOCOL_VERSION:
            raise ValueError("Unsupported protocolVersion; expected 1")
        if not isinstance(request.get("requestId"), (str, int)) or isinstance(request.get("requestId"), bool):
            raise ValueError("requestId is required")
        operation = request.get("operation")
        if operation == "hello":
            return self.hello()
        if operation == "viewport":
            return self.viewport(request)
        if operation == "match_templates":
            return self.match_templates(request)
        if operation == "ocr":
            return self.ocr(request)
        if operation == "smart_ocr":
            image = read_image(request.get("imagePath"))
            minimum = finite_number(request.get("minConfidence", 0.6), "minConfidence", 0, 1)
            with contextlib.redirect_stdout(sys.stderr):
                return analyze_table(self.get_engine(), image, request.get("layout"), minimum, self.text_items)
        if operation == "shutdown":
            return {"stopped": True}
        raise ValueError(f"Unsupported operation: {operation}")


def main():
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="strict")
    worker = VisionWorker()
    while True:
        line = sys.stdin.buffer.readline(MAX_LINE_BYTES + 1)
        if not line:
            break
        request = None
        response = {"protocolVersion": PROTOCOL_VERSION, "requestId": None, "ok": False}
        started = time.perf_counter()
        try:
            if len(line) > MAX_LINE_BYTES:
                raise ValueError("JSONL request exceeds the 1 MiB limit")
            request = json.loads(line.decode("utf-8"))
            if isinstance(request, dict):
                response["requestId"] = request.get("requestId")
            response["result"] = worker.dispatch(request)
            response["result"]["elapsedMs"] = round((time.perf_counter() - started) * 1000, 2)
            response["ok"] = True
        except Exception as error:
            response["error"] = str(error) or type(error).__name__
            print(f"vision request failed: {type(error).__name__}: {error}", file=sys.stderr, flush=True)
        print(json.dumps(response, ensure_ascii=False, allow_nan=False, separators=(",", ":")), flush=True)
        if len(line) > MAX_LINE_BYTES or (response["ok"] and request.get("operation") == "shutdown"):
            break


if __name__ == "__main__":
    main()
