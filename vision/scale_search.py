"""Scale proposals are hints. Only original-pixel scores can confirm a match."""
from collections import OrderedDict
from functools import lru_cache
from hashlib import sha256
import math
from threading import Lock

import cv2
import numpy as np

if __package__:
    from .stability import consensus, weights
    from .template_matching import distinct, peaks, scaled_template
else:
    from stability import consensus, weights
    from template_matching import distinct, peaks, scaled_template


MODES = ("smart", "original", "manual", "feature")
# A logarithmic sweep limits the gap on either side of an unknown size to ~3%.
SWEEP = tuple(0.4 * (2.5 / 0.4) ** (i / 32) for i in range(33))
COMMON = (0.5, 2 / 3, 0.75, 1.25, 4 / 3, 1.5, 2.0)


def separate(a, b):
    if not distinct(a, b):
        return False
    # Repeated edges can produce a second near-perfect miniature inside the
    # same object. Suppress nested boxes only within a single template.
    overlap_x = min(a["x"] + a["width"], b["x"] + b["width"]) - max(a["x"], b["x"])
    overlap_y = min(a["y"] + a["height"], b["y"] + b["height"]) - max(a["y"], b["y"])
    smaller = min(a["width"] * a["height"], b["width"] * b["height"])
    return max(0, overlap_x) * max(0, overlap_y) < 0.95 * smaller


class Frame:
    """One immutable source and a small set of shared analysis resolutions."""

    def __init__(self, gray):
        self.gray = gray
        self.levels = {1: gray}
        self.lock = Lock()
        self.features = None

    def level(self, divisor):
        with self.lock:
            if divisor not in self.levels:
                h, w = self.gray.shape
                reduced = cv2.resize(self.gray, (max(1, round(w / divisor)), max(1, round(h / divisor))),
                                     interpolation=cv2.INTER_AREA)
                reduced.flags.writeable = False
                self.levels[divisor] = reduced
            return self.levels[divisor]

    def pairs(self, descriptors):
        with self.lock:
            if self.features is None:
                self.features = cv2.SIFT_create(nfeatures=5000).detectAndCompute(self.gray, None)
                if self.features[1] is not None and len(self.features[0]) >= 8:
                    self.index = cv2.FlannBasedMatcher(dict(algorithm=1, trees=4), dict(checks=64))
                    self.index.add([self.features[1]])
                    self.index.train()
            targets, scene = self.features
            if scene is None or len(targets) < 8:
                return targets, []
            return targets, self.index.knnMatch(descriptors, k=2)


# Bounded in-process keypoint cache. Keys depend on pixels, dimensions and the active mask.
FEATURES = OrderedDict()
FEATURE_LOCK = Lock()


def descriptors_for(gray, mask):
    key = (gray.shape, sha256(np.ascontiguousarray(gray)).digest(), mask)
    with FEATURE_LOCK:
        if key in FEATURES:
            FEATURES.move_to_end(key)
            return FEATURES[key]
    allowed = weights(mask)
    if allowed is not None:
        allowed = cv2.resize((allowed >= 0.5).astype(np.uint8) * 255, gray.shape[::-1],
                             interpolation=cv2.INTER_NEAREST)
    features = cv2.SIFT_create(nfeatures=900).detectAndCompute(gray, allowed)
    with FEATURE_LOCK:
        FEATURES[key] = features
        if len(FEATURES) > 48:
            FEATURES.popitem(last=False)
    return features


def feature_location(frame, template, shape):
    points, descriptors = template
    if descriptors is None or len(points) < 8:
        return None
    targets, pairs = frame.pairs(descriptors)
    good = [a for a, b in pairs if a.distance < 0.73 * b.distance]
    if len(good) < 8:
        return None
    src = np.float32([points[m.queryIdx].pt for m in good])
    dst = np.float32([targets[m.trainIdx].pt for m in good])
    transform, inliers = cv2.estimateAffinePartial2D(src, dst, method=cv2.RANSAC, ransacReprojThreshold=3.)
    if transform is None or int(inliers.sum()) < max(8, len(good) * 0.30):
        return None
    scale = math.hypot(transform[0, 0], transform[0, 1])
    if scale == 0 or transform[0, 0] / scale < 0.985:
        return None
    h, w = shape
    center = transform @ np.array([w / 2, h / 2, 1.])
    rect = {"x": round(center[0] - w * scale / 2), "y": round(center[1] - h * scale / 2),
            "width": round(w * scale), "height": round(h * scale)}
    return scale, rect, int(inliers.sum())


class Pattern:
    def __init__(self, gray, name, mode, mask=None, verified=False):
        if mode not in MODES:
            raise ValueError("匹配模式无效")
        if gray.std() < 0.01:
            raise ValueError("素材没有可区分的图像内容，请重新截取。")
        self.gray = gray
        self.name = name
        self.mode = mode
        self.mask = weights(mask)
        self.encoded = mask
        self.verified = verified
        self.features = None
        # Never retain dozens of full-sized copies of each library image.
        @lru_cache(maxsize=48)
        def reduce_image(w, h):
            small = cv2.resize(gray, (w, h), interpolation=cv2.INTER_AREA)
            if float(small.std()) < 0.01:
                return None
            return small

        self.reduced = reduce_image

    def search(self, frame, scales, threshold, limit, hint=None, cancelled=lambda: False, batch=False,
               learned=None, locate=None):
        locate = locate or peaks
        source = frame.gray
        height, width = source.shape
        th, tw = self.gray.shape
        checked = set()
        proposals = {}
        matches = []
        evidence = []
        location = None
        verified_hint = None
        best = {"score": 0.0}
        smart = self.mode == "smart"
        exhaustive = limit > 1

        def size(sx, sy):
            if not (0.1 <= sx <= 5.0 and 0.1 <= sy <= 5.0):
                return None
            w = round(tw * sx)
            h = round(th * sy)
            if w > width or h > height or min(w, h) < 2:
                return None
            return w, h

        def full(sx, sy, method):
            nonlocal best
            dims = size(sx, sy)
            if not dims or dims in checked or cancelled():
                return
            checked.add(dims)
            w, h = dims
            try:
                actual = scaled_template(self.gray, w, h, self.name)
            except ValueError:
                return
            for rank, score, (x, y) in locate(source, actual, max(2, limit)):
                if not math.isfinite(score):
                    break
                rect = {"x": x, "y": y, "width": w, "height": h}
                item = {"bounds": rect, "score": score, "scaleX": sx, "scaleY": sy, "method": method,
                        "originalWidth": tw, "originalHeight": th}
                accepted = score >= threshold
                if accepted and self.mask is not None:
                    weight = cv2.resize(self.mask, (w, h), interpolation=cv2.INTER_NEAREST)
                    patch = source[y:y+h, x:x+w]
                    masked = cv2.matchTemplate(patch, actual, cv2.TM_CCOEFF_NORMED, mask=np.sqrt(weight))[0, 0]
                    accepted = math.isfinite(masked) and masked >= threshold
                    item["masked"] = True
                    item["weightedScore"] = float(masked) if math.isfinite(masked) else 0.
                    if not accepted:
                        item["score"] = min(item["score"], item["weightedScore"])
                if item["score"] > best["score"]:
                    best = item
                if accepted:
                    matches.append(item)
                if score >= 0.42:
                    evidence.append(item)
                if score < min(0.42, threshold):
                    break

        def propose(sx, sy, method):
            dims = size(sx, sy)
            if not dims or dims in checked or cancelled():
                return
            w, h = dims
            # Very small automatically generated patches have too little evidence.
            if method == "sweep" and (min(w, h) < 8 or w * h < 160 or not 0.4 <= sx <= 2.5):
                return
            # Wide sweeps need only an approximate location. Keep a finer level for
            # small icons at their actual capture and reference resolutions.
            if method == "sweep":
                divisor = min(max(1, round(max(width, height) / 300)), max(1, min(w, h) // 7))
            else:
                divisor = min(max(1, round(max(width, height) / 360)), max(1, min(w, h) // 12))
            small = frame.level(divisor)
            sw = max(2, round(w * small.shape[1] / width))
            sh = max(2, round(h * small.shape[0] / height))
            key = (divisor, sw, sh)
            if key in proposals:
                return
            template = self.reduced(sw, sh)
            if template is None:
                return
            _, score, (x, y) = next(locate(small, template, 1))
            if method == "learned":
                # 学习倍率独立试探，不占用原有候选名额。缩略尺寸相同的不同原图倍率仍可回退。
                if score >= 0.55:
                    full(sx, sy, method)
                return
            center_x = (x + sw / 2) * width / small.shape[1]
            center_y = (y + sh / 2) * height / small.shape[0]
            rect = {"x": round(center_x - w / 2), "y": round(center_y - h / 2), "width": w, "height": h}
            proposals[key] = score, rect, sx, sy, method, divisor

        def refine(proposal):
            _, box, sx, sy, method, divisor = proposal
            x, y = box["x"], box["y"]
            w, h = box["width"], box["height"]
            margin = 2 * divisor + round(max(w, h) * 0.05)
            region = source[max(0, y-margin):y+h+margin, max(0, x-margin):x+w+margin]
            tested = set()
            peak = 0.
            winner = 1.
            for step, span in ((0.01, 4), (0.002, 5), (0.0005, 3)):
                center = winner
                for i in range(-span, span + 1):
                    if cancelled():
                        return
                    factor = center + i * step
                    if method == "sweep" and not 0.4 <= sx * factor <= 2.5:
                        continue
                    dims = size(sx * factor, sy * factor)
                    if not dims or dims in tested or dims[0] > region.shape[1] or dims[1] > region.shape[0]:
                        continue
                    tested.add(dims)
                    try:
                        resized = scaled_template(self.gray, *dims, self.name)
                    except ValueError:
                        continue
                    _, score, _ = next(peaks(region, resized, 1))
                    if score > peak:
                        peak = score
                        winner = factor
            if peak > best["score"] or peak >= threshold or (not matches and peak >= 0.55):
                full(sx * winner, sy * winner, method if winner == 1. or method == "feature" else "refined")

        def check_blocks(item, inliers=0):
            x, y, w, h = (item["bounds"][k] for k in ("x", "y", "width", "height"))
            detail = consensus(self.gray, source[y:y+h, x:x+w], self.mask, item["score"], inliers)
            if detail and detail["score"] >= threshold:
                return dict(item, **detail)
            return None

        if self.mode in ("original", "manual"):
            for sx, sy in ([(1., 1.)] if self.mode == "original" else scales):
                full(sx, sy, self.mode)
        elif smart:
            preferred = []
            if hint:
                preferred.append((hint["x"], hint["y"], "cached"))
            if batch and learned:
                preferred.append((*learned, "learned"))
            for sx, sy in scales:
                preferred.append((sx, sy, "original" if sx == sy == 1 else "geometry"))
            for sx, sy, method in preferred:
                if not exhaustive and best["score"] >= max(0.95, threshold):
                    break
                if (batch or verified_hint) and method != "cached":
                    propose(sx, sy, method)
                else:
                    full(sx, sy, method)
                    if method == "cached" and self.verified and not matches and best["score"] >= 0.65:
                        verified_hint = check_blocks(best)
                        if verified_hint:
                            matches.append(verified_hint)
            # Evaluate likely exact sizes before a nearby low-resolution proposal can
            # hide the true peak. This also avoids unnecessary full scans on misses.
            if batch:
                for coarse, _, sx, sy, method, _ in sorted(proposals.values(), key=lambda p: -p[0]):
                    if coarse >= 0.55:
                        full(sx, sy, method)
                    if best["score"] >= 0.95:
                        break
            # A uniqueness request still needs a search for *other* sizes and positions.
            if exhaustive or best["score"] < max(0.95, threshold):
                for factor in COMMON + SWEEP:
                    propose(factor, factor, "sweep")
                shortlist = []
                for proposal in sorted(proposals.values(), key=lambda p: -p[0]):
                    coarse, box, sx, sy, method, _ = proposal
                    if coarse < min(0.40, threshold) or cancelled():
                        break
                    if (best["score"] >= 0.95 or verified_hint) and (coarse < 0.62 or not separate(box, best["bounds"])):
                        continue
                    if any(not distinct(box, old[1]) for old in shortlist):
                        continue
                    if method in ("original", "geometry"):
                        full(sx, sy, method)
                        if best["score"] >= 0.95 and not separate(box, best["bounds"]):
                            continue
                    if shortlist and coarse < min(0.62, threshold * 0.8):
                        continue
                    shortlist.append(proposal)
                    if len(shortlist) >= 4:
                        break
                for proposal in shortlist:
                    if cancelled():
                        break
                    refine(proposal)
                    if not exhaustive and best["score"] >= max(0.95, threshold):
                        break
        if (self.mode == "feature" or (smart and not matches and min(tw, th) >= 48)) and not cancelled():
            if self.features is None:
                self.features = descriptors_for(self.gray, self.encoded)
            location = feature_location(frame, self.features, self.gray.shape)
            if location and size(location[0], location[0]):
                factor, box, inliers = location
                full(factor, factor, "feature")
                if best["score"] < 0.995:
                    refine((0., box, factor, factor, "feature", 3))
                # Even a heavily occluded target can be absent from the strongest global peaks.
                if 0 <= box["x"] <= width - box["width"] and 0 <= box["y"] <= height - box["height"]:
                    x, y, w, h = (box[k] for k in ("x", "y", "width", "height"))
                    scaled = scaled_template(self.gray, w, h, self.name)
                    _, score, _ = next(peaks(source[y:y+h, x:x+w], scaled, 1))
                    evidence.append({"score": score, "method": "feature", "bounds": box,
                                     "scaleX": factor, "scaleY": factor,
                                     "originalWidth": tw, "originalHeight": th})
                if self.mode == "feature" and exhaustive and matches:
                    for candidate in COMMON + SWEEP:
                        propose(candidate, candidate, "sweep")
                    for proposal in sorted(proposals.values(), key=lambda p: -p[0]):
                        if cancelled() or proposal[0] < 0.65:
                            break
                        if separate(proposal[1], best["bounds"]):
                            refine(proposal)
                            if any(separate(item["bounds"], best["bounds"]) for item in matches):
                                break
        # Raw pixels and spatial consensus have separate acceptance rules. A recovered
        # position is provisional until the user explicitly approves its evidence.
        if (smart or self.mode == "feature" or self.mask is not None) and (not matches or exhaustive):
            for item in sorted(evidence, key=lambda candidate: -candidate["score"])[:12]:
                if cancelled():
                    break
                box = item["bounds"]
                if matches and item["score"] < 0.62 and self.mask is None and not location:
                    continue
                if any(not separate(box, match["bounds"]) for match in matches):
                    continue
                inliers = location[2] if location and not distinct(box, location[1]) else 0
                result = check_blocks(item, inliers)
                if result:
                    matches.append(result)
        if matches:
            matches.sort(key=lambda item: (bool(item.get("requiresReview")), -round(item["score"], 5)))
            best = matches[0]
            matches = [best] + [item for item in matches[1:] if separate(item["bounds"], best["bounds"])]
        if location and "bounds" in best and not distinct(location[1], best["bounds"]):
            best["inliers"] = location[2]
        return best, matches
