"""Independent asset matches against a shared, immutable device frame."""
from concurrent.futures import ThreadPoolExecutor, as_completed
from functools import lru_cache
from hashlib import sha256
import math
from pathlib import Path
import sys

import cv2
import numpy as np
import psutil

if not getattr(sys, "frozen", False):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vision"))
from template_matching import content_bounds, distinct, peaks, scaled_template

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


def scales(rx, ry):
    yield 1., 1.
    if math.isclose(rx, 1.) and math.isclose(ry, 1.):
        return
    yield rx, rx
    yield ry, ry
    yield rx, ry
    lower = max(0.1, min(rx * 0.9, ry * 0.9, 1.))
    upper = min(5., max(rx * 1.1, ry * 1.1, 1.))
    span = math.log(upper / lower)
    samples = min(242, math.ceil(span / math.log(1.02)))
    for i in range(samples):
        factor = lower * math.exp(span * (i + 0.5) / samples)
        yield factor, factor


def thumbnail(image):
    return cv2.resize(image, (max(1, round(image.shape[1] / 3)), max(1, round(image.shape[0] / 3))),
                      interpolation=cv2.INTER_AREA)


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
        self.gray = cv2.cvtColor(color, cv2.COLOR_BGR2GRAY)
        if self.gray.std() < 0.01:
            raise ValueError("素材没有可区分的图像内容，请重新截取。")
        self.cached = lru_cache(maxsize=4)(self.prepare)

    def prepare(self, w, h):
        image = scaled_template(self.gray, w, h, self.id)
        return image, thumbnail(image) if min(w, h) >= 30 else None

    def match(self, source, small, viewport, cancelled):
        if self.black and not viewport:
            return None
        geometry = (viewport["width"], viewport["height"]) if self.black else self.size
        rx = geometry[0] / self.reference[0]
        ry = geometry[1] / self.reference[1]
        checked = set()
        candidates = []
        best = (0., 1., 1., 0, 0)

        def inspect(sx, sy):
            nonlocal best
            if not (0.1 <= sx <= 5 and 0.1 <= sy <= 5):
                return
            w = max(1, round(self.gray.shape[1] * sx))
            h = max(1, round(self.gray.shape[0] * sy))
            if (w, h) in checked or w > source.shape[1] or h > source.shape[0] or min(w, h) < 2:
                return
            checked.add((w, h))
            full, reduced = self.cached(w, h)
            if reduced is not None:
                _, coarse, _ = next(peaks(small, reduced, 1))
                if coarse < 0.40:
                    return
            # The coarse pass cannot confirm uniqueness. Search the entire original
            # frame at this size and suppress duplicate peaks at the same object.
            for rank, score, (x, y) in peaks(source, full, 8):
                if rank == 0 and score > best[0]:
                    best = score, sx, sy, x, y
                if score < REVIEW or not math.isfinite(score):
                    break
                rect = {"x": x, "y": y, "width": w, "height": h}
                candidates.append((score, rect, sx, sy))

        for sx, sy in scales(rx, ry):
            if cancelled():
                return None
            inspect(sx, sy)
        if not checked:
            raise ValueError("素材尺寸与画面不匹配，请检查参考分辨率。")
        if 0.45 <= best[0] < RELIABLE:
            # Refine size around the strongest candidate cheaply, then repeat the
            # full-screen uniqueness search at the winning size before accepting it.
            score, cx, cy, x, y = best
            refined = None
            for step in range(-5, 6):
                if cancelled():
                    return None
                sx = cx * (1 + step * 0.005)
                sy = cy * (1 + step * 0.005)
                w = round(self.gray.shape[1] * sx)
                h = round(self.gray.shape[0] * sy)
                if (w, h) in checked or min(w, h) < 2:
                    continue
                margin = 3 + round(max(w, h) * 0.03)
                region = source[max(0, y-margin):y+h+margin, max(0, x-margin):x+w+margin]
                if region.shape[0] < h or region.shape[1] < w:
                    continue
                full, _ = self.cached(w, h)
                _, local, _ = next(peaks(region, full, 1))
                if local > score:
                    score = local
                    refined = sx, sy
            if refined:
                inspect(*refined)
        if not candidates:
            return {"score": best[0], "boxes": []}
        boxes = []
        for _, rect, _, _ in sorted(candidates, key=lambda item: -item[0]):
            if all(distinct(rect, existing) for existing in boxes):
                boxes.append(rect)
            if len(boxes) >= 8:
                break
        return {"score": best[0], "boxes": boxes, "scaleX": best[1], "scaleY": best[2]}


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
        small = thumbnail(gray)
        small.flags.writeable = False
        # A barrier between frames prevents a reliable hit ever being resubmitted.
        jobs = {self.pool.submit(template.match, gray, small, viewport, self.cancelled): key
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
            rank = (unique, match["score"])
            if rank <= self.results.get(key, (False, 0.)):
                continue
            self.results[key] = rank
            if match["boxes"]:
                save(key, match)
            else:
                self.update(key, match)
            if unique and match["score"] >= RELIABLE:
                del self.pending[key]

    def close(self):
        self.pool.shutdown(wait=True, cancel_futures=True)
        if not self.has_bounds and not self.cancelled():
            for key, template in list(self.pending.items()):
                if template.black:
                    self.fail(key, ValueError("画面内容区无法识别，请打开目标页面后补采。"))
