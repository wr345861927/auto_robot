"""Independent asset matches against a shared, immutable device frame."""
from concurrent.futures import ThreadPoolExecutor, as_completed
from hashlib import sha256
from pathlib import Path
import sys

import cv2
import numpy as np
import psutil

if not getattr(sys, "frozen", False):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vision"))
from template_matching import content_bounds, distinct
from scale_search import Frame, Pattern

REVIEW = 0.85
RELIABLE = 0.95
cv2.setNumThreads(1)


def concurrency(count, pixels):
    cores = psutil.cpu_count(logical=False) or max(1, (psutil.cpu_count() or 2) // 2)
    capacity = min(12, round(cores * 0.78))
    # Reserve headroom for the decoded frame queue, native UI and other programs.
    budget = psutil.virtual_memory().available // 2
    per_thread = max(64 << 20, pixels * 32)
    return max(1, min(count, capacity, budget // per_thread))


class Template:
    def __init__(self, asset, size):
        self.id = asset["id"]
        self.black = asset["blackBars"]
        self.size = size
        self.reference = tuple(asset[name] if asset.get(name) is not None else fallback
                               for name, fallback in zip(("referenceWidth", "referenceHeight"), size))
        rw, rh = self.reference
        if not (0 < rw <= 16384 and 0 < rh <= 16384) or (rw > rh) != (size[0] > size[1]):
            raise ValueError("参考方向或尺寸与设备不同，请恢复原方向再补采。")
        if self.black:
            viewport = asset.get("referenceViewport") or {}
            if not (viewport.get("width", 0) > 0 and viewport.get("height", 0) > 0
                    and 0 <= viewport.get("x", -1) <= rw - viewport["width"]
                    and 0 <= viewport.get("y", -1) <= rh - viewport["height"]):
                raise ValueError("缺少有效的原始内容区，请在制作设备上重新截取。")
            self.reference = viewport["width"], viewport["height"]
        if not asset.get("digest"):
            raise ValueError("素材不存在或文件过大，请重新导入。")
        data = Path(asset["path"]).read_bytes()
        if sha256(data).hexdigest() != asset["digest"]:
            raise ValueError("素材文件已变更，请重新验证。")
        color = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
        if color is None or color.shape[0] * color.shape[1] > 40_000_000:
            raise ValueError("图片损坏或尺寸过大，请重新导入。")
        gray = cv2.cvtColor(color, cv2.COLOR_BGR2GRAY)
        self.pattern = Pattern(gray, self.id, asset.get("matchMode", "smart"), asset.get("mask"))
        self.manual = [(factor, factor) for factor in asset.get("scales", [1.])]
        self.hints = asset.get("scaleHints", [])

    def match(self, frame, viewport, cancelled):
        if self.black and not viewport:
            return None
        area = viewport if self.black else {"x": 0, "y": 0, "width": self.size[0], "height": self.size[1]}
        rx = area["width"] / self.reference[0]
        ry = area["height"] / self.reference[1]
        scales = [(1., 1.), (rx, rx), (ry, ry), (rx, ry)]
        if self.pattern.mode == "manual":
            scales = self.manual
        hint = next((entry for entry in self.hints if entry["width"] == self.size[0]
                     and entry["height"] == self.size[1] and entry["viewport"] == area), None)
        best, candidates = self.pattern.search(frame, scales, REVIEW, 8, hint, cancelled, batch=True)
        if cancelled():
            return None
        boxes = []
        for item in candidates:
            rect = item["bounds"]
            if all(distinct(rect, existing) for existing in boxes):
                boxes.append(rect)
            if len(boxes) >= 8:
                break
        best.pop("bounds", None)
        if len(boxes) == 1 and self.pattern.mode == "smart":
            # Session-only hint for the next frame. Disk cache requires explicit approval.
            self.hints = [{"width": self.size[0], "height": self.size[1], "viewport": area,
                           "x": best["scaleX"], "y": best["scaleY"]}]
        return dict(best, boxes=boxes, viewport=area)


class Matcher:
    def __init__(self, assets, size, update, cancelled):
        self.pending = {}
        self.results = {}
        self.update = update
        self.cancelled = cancelled
        self.threads = concurrency(len(assets), size[0] * size[1])
        for asset in assets:
            if cancelled():
                break
            try:
                self.pending[asset["id"]] = Template(asset, size)
            except Exception as exc:
                self.fail(asset["id"], exc)
        self.pool = ThreadPoolExecutor(max_workers=self.threads)
        self.has_bounds = False

    def fail(self, key, exc):
        message = str(exc) if isinstance(exc, ValueError) else "文件读取或图像匹配异常，请检查素材。"
        self.update(key, {"error": message})
        self.pending.pop(key, None)

    def match(self, picture, save):
        viewport = None
        if any(template.black for template in self.pending.values()):
            try:
                viewport = content_bounds(picture)["bounds"]
                self.has_bounds = True
            except ValueError:
                pass
        gray = cv2.cvtColor(picture, cv2.COLOR_BGR2GRAY)
        gray.flags.writeable = False
        frame = Frame(gray)
        # A barrier between frames prevents a reliable hit ever being resubmitted.
        jobs = {self.pool.submit(template.match, frame, viewport, self.cancelled): key
                for key, template in self.pending.items()}
        for job in as_completed(jobs):
            if self.cancelled():
                for future in jobs:
                    future.cancel()
                return
            key = jobs[job]
            try:
                match = job.result()
            except Exception as exc:
                self.fail(key, exc)
                continue
            if not match:
                continue
            unique = len(match["boxes"]) == 1
            reliable = unique and match["score"] >= RELIABLE and not match.get("requiresReview")
            rank = (unique, reliable, match["score"])
            if rank <= self.results.get(key, (False, False, 0.)):
                continue
            self.results[key] = rank
            if match["boxes"]:
                save(key, match)
            else:
                self.update(key, match)
            if reliable:
                del self.pending[key]

    def close(self):
        self.pool.shutdown(wait=True, cancel_futures=True)
        if not self.has_bounds and not self.cancelled():
            for key, template in list(self.pending.items()):
                if template.black:
                    self.fail(key, ValueError("画面内容区无法识别，请打开目标页面后补采。"))
