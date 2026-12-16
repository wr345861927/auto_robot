"""Independent asset matches against a shared, immutable device frame."""
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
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
from frame_changes import changed_regions, region_search, update_reference
from scale_learning import FolderScales, scale_group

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
        self.folder = asset.get("folderPath")
        self.digest = asset.get("digest")
        self.size = size
        self.reference = tuple(asset[name] if asset.get(name) is not None else fallback
                               for name, fallback in zip(("referenceWidth", "referenceHeight"), size))
        rw, rh = self.reference
        if not (0 < rw <= 16384 and 0 < rh <= 16384) or (rw > rh) != (size[0] > size[1]):
            raise ValueError("参考方向或尺寸与当前画面不符，请调整方向后再补采。")
        if self.black:
            viewport = asset.get("referenceViewport") or {}
            if not (viewport.get("width", 0) > 0 and viewport.get("height", 0) > 0
                    and 0 <= viewport.get("x", -1) <= rw - viewport["width"]
                    and 0 <= viewport.get("y", -1) <= rh - viewport["height"]):
                raise ValueError("缺少有效的原始内容区，请在制作设备上重新截取。")
            self.reference = viewport["width"], viewport["height"]
        if not self.digest:
            raise ValueError("素材不存在或文件过大，请重新导入。")
        data = Path(asset["path"]).read_bytes()
        if sha256(data).hexdigest() != self.digest:
            raise ValueError("素材文件已变更，请重新验证。")
        color = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
        if color is None or color.shape[0] * color.shape[1] > 40_000_000:
            raise ValueError("图片损坏或尺寸过大，请重新导入。")
        gray = cv2.cvtColor(color, cv2.COLOR_BGR2GRAY)
        self.pattern = Pattern(gray, self.id, asset.get("matchMode", "smart"), asset.get("mask"))
        self.manual = [(factor, factor) for factor in asset.get("scales", [1.])]
        self.hints = asset.get("scaleHints", [])
        self.had_candidates = False
        self.last_learned = None

    def match(self, frame, area, cancelled, learned, locate):
        if not area:
            return None
        rx = area["width"] / self.reference[0]
        ry = area["height"] / self.reference[1]
        scales = [(1., 1.), (rx, rx), (ry, ry), (rx, ry)]
        if self.pattern.mode == "manual":
            scales = self.manual
        hint = next((entry for entry in self.hints if entry["width"] == self.size[0]
                     and entry["height"] == self.size[1] and entry["viewport"] == area), None)
        # 局部结果只用于排除未命中。候选和接近阈值的结果都在整帧上重新评分和查重。
        options = dict(batch=True, learned=learned)
        best, candidates = self.pattern.search(frame, scales, REVIEW, 8, hint, cancelled, locate=locate, **options)
        if locate and not cancelled() and (candidates or best["score"] >= REVIEW - 0.01):
            best, candidates = self.pattern.search(frame, scales, REVIEW, 8, hint, cancelled, **options)
        if cancelled():
            return None
        self.had_candidates = bool(candidates)
        self.last_learned = learned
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
    def __init__(self, assets, size, update, cancelled, samples=()):
        self.pending = {}
        self.results = {}
        self.update = update
        self.cancelled = cancelled
        self.threads = concurrency(len(assets), size[0] * size[1])
        self.screen = {"x": 0, "y": 0, "width": size[0], "height": size[1]}
        self.scales = FolderScales(size, samples)
        self.previous = None
        self.viewport = None
        self.seen = set()
        self.duplicates = 0
        self.regional = 0
        self.learned_hits = 0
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

    def stats(self):
        return dict(duplicateFrames=self.duplicates, regionalFrames=self.regional,
                    learnedGroups=len(self.scales.preferred), learnedHits=self.learned_hits)

    def accept(self, template, group, match, save):
        key = template.id
        unique = len(match["boxes"]) == 1
        reliable = unique and match["score"] >= RELIABLE and not match.get("requiresReview")
        rank = (unique, reliable, match["score"])
        if rank <= self.results.get(key, (False, False, 0.)):
            return
        self.results[key] = rank
        if match["boxes"]:
            save(key, match)
        else:
            self.update(key, match)
        if reliable:
            if group and not self.cancelled():
                previous = self.scales.preferred.get(group)
                self.scales.observe(group, template.digest, match["scaleX"], match["scaleY"])
                if self.scales.preferred.get(group) != previous:
                    # 返回先前页面时，新倍率可能找回上次漏掉的素材。
                    self.seen.clear()
                if match.get("method") == "learned":
                    self.learned_hits += 1
            del self.pending[key]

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
        # 只缓存本轮实际检查过的画面。跳过重复帧时，变化基准仍是上次完成搜索的帧。
        signature = (sha256(gray).digest(), tuple(sorted(viewport.items())) if viewport else None)
        if signature in self.seen:
            self.duplicates += 1
            return
        regions = changed_regions(self.previous, gray) if self.viewport == viewport else None
        if regions == ():
            self.duplicates += 1
            return
        locate = region_search(gray.shape, regions) if regions else None
        frame = Frame(gray)
        # 限制在途工作量，同一张画面后续派发的素材也能用到刚学会的倍率。
        remaining = list(reversed(self.pending.values()))
        jobs = {}
        used_regions = False
        while remaining or jobs:
            if self.cancelled():
                for future in jobs:
                    future.cancel()
                return
            while remaining and len(jobs) < self.threads * 2:
                template = remaining.pop()
                area = viewport if template.black else self.screen
                group = None
                if template.pattern.mode == "smart":
                    group = scale_group(template.folder, template.black, area)
                learned = self.scales.preferred.get(group)
                probe = None
                # 倍率变化或上次已有候选时重查整屏，防止漏掉两个相似位置中剩下的一个。
                if locate and area and not template.had_candidates and template.last_learned == learned:
                    probe = locate
                    used_regions = True
                job = self.pool.submit(template.match, frame, area, self.cancelled, learned, probe)
                jobs[job] = template, group
            completed, _ = wait(jobs, return_when=FIRST_COMPLETED)
            for job in completed:
                template, group = jobs.pop(job)
                try:
                    match = job.result()
                except Exception as exc:
                    self.fail(template.id, exc)
                    continue
                if match and not self.cancelled():
                    self.accept(template, group, match, save)
        if not self.cancelled():
            self.previous = update_reference(self.previous, gray, regions)
            self.viewport = viewport
            self.seen.add(signature)
            if used_regions:
                self.regional += 1

    def close(self):
        self.pool.shutdown(wait=True, cancel_futures=True)
        if not self.has_bounds and not self.cancelled():
            for key, template in list(self.pending.items()):
                if template.black:
                    self.fail(key, ValueError("画面内容区无法识别，请打开目标页面后补采。"))
