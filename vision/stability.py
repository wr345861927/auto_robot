"""Spatial consensus and temporal weights. The template itself is never modified."""
import cv2
import numpy as np

GRID = 16
SIDE = 256
CELLS = GRID * GRID


def weights(mask):
    if not mask:
        return None
    if not isinstance(mask, str) or len(mask) != CELLS or set(mask) - set("01234"):
        raise ValueError("素材蒙版数据无效，请重置蒙版。")
    values = np.array([int(c) for c in mask], np.float32).reshape(GRID, GRID) / 4
    if values.mean() < 0.5:
        raise ValueError("请至少保留一半素材区域用于匹配。")
    if values.min() == 1:
        return None
    return values


def normalize(image):
    return cv2.resize(image, (SIDE, SIDE), interpolation=cv2.INTER_AREA)


def tiles(matrix):
    return matrix.reshape(4, SIDE // 4, 4, SIDE // 4).transpose(0, 2, 1, 3).reshape(4, 4, -1)


def correlation(left, right, weight):
    total = np.maximum(weight.sum(-1, keepdims=True), 1.)
    x = left - (left * weight).sum(-1, keepdims=True) / total
    y = right - (right * weight).sum(-1, keepdims=True) / total
    product = np.sqrt((weight * x * x).sum(-1) * (weight * y * y).sum(-1))
    return np.clip((weight * x * y).sum(-1) / np.maximum(1., product), -1., 1.)


def edges(image):
    return cv2.magnitude(cv2.Sobel(image, cv2.CV_32F, 1, 0), cv2.Sobel(image, cv2.CV_32F, 0, 1))


def consensus(template, actual, mask, pixel_score, inliers):
    # A match on one corner, one horizontal bar, or a largely blank patch is insufficient.
    if min(template.shape) < 40 or min(actual.shape) < 40:
        return None
    left = normalize(template).astype(np.float32)
    right = normalize(actual).astype(np.float32)
    if mask is None:
        weight = np.ones_like(left)
    else:
        weight = cv2.resize(mask, (SIDE, SIDE), interpolation=cv2.INTER_NEAREST)
    w = tiles(weight)
    blocks = correlation(tiles(left), tiles(right), w)
    contours = correlation(tiles(edges(left)), tiles(edges(right)), w)
    areas = w.mean(-1)
    usable = (areas >= 0.35) & (tiles(left).std(-1) >= 7)
    stable = usable & (blocks >= 0.78) & (contours >= 0.28)
    count = int(stable.sum())
    quadrants = stable.reshape(2, 2, 2, 2).any(axis=(1, 3))
    if count < 7 or quadrants.sum() < 3 or stable.any(0).sum() < 3 or stable.any(1).sum() < 3:
        return None
    coverage = float(areas[stable].sum() / areas.sum())
    detail = float(np.average(blocks[stable], weights=areas[stable]))
    edge = float(np.average(contours[stable], weights=areas[stable]))
    weighted = float(correlation(left.reshape(1, -1), right.reshape(1, -1), weight.reshape(1, -1))[0])
    if coverage < 0.54 or detail < 0.87 or edge < 0.52:
        return None
    if weighted < 0.65 and (inliers < 12 or weighted < 0.45):
        return None
    score = 0.78 * detail + 0.12 * edge + 0.10 * coverage
    if score < 0.85:
        return None
    return {"score": min(1., score), "pixelScore": pixel_score, "weightedScore": weighted,
            "support": count, "coverage": coverage, "edgeScore": edge,
            "inliers": inliers, "requiresReview": True, "masked": mask is not None}


class MotionSamples:
    """Fit nearby observations to the approved box and retain only a 16x16 weight map."""

    def __init__(self, rect):
        self.rect = rect
        self.samples = []

    def add(self, frame, anchor=False):
        x, y, w, h = (self.rect[key] for key in ("x", "y", "width", "height"))
        if min(w, h) < 48:
            return
        if anchor:
            patch = frame[y:y+h, x:x+w]
            if patch.shape != (h, w):
                return
            self.samples.insert(0, normalize(patch))
            return
        if not self.samples:
            return
        dx, dy = max(5, w // 6), max(5, h // 6)
        x0, y0 = max(0, x - dx), max(0, y - dy)
        window = frame[y0:y+h+dy, x0:x+w+dx]
        if window.shape[1] < w or window.shape[0] < h:
            return
        shape = (round(SIDE * window.shape[1] / w), round(SIDE * window.shape[0] / h))
        window = cv2.resize(window, shape, interpolation=cv2.INTER_AREA)
        scores = cv2.matchTemplate(window, self.samples[0], cv2.TM_CCOEFF_NORMED)
        _, peak, _, (px, py) = cv2.minMaxLoc(scores)
        if peak < 0.75:
            return
        self.samples.append(window[py:py+SIDE, px:px+SIDE].copy())

    def result(self):
        # The JPEG evidence is only a registration guide. Use the identically
        # resampled video observations for motion detection, including the source frame.
        if len(self.samples) < 4:
            return None
        stack = np.array(self.samples[1:], dtype=np.float32)
        stack -= np.median(stack, axis=(1, 2), keepdims=True)
        delta = np.ptp(stack, axis=0)
        # Ignore codec noise. Moving pixels need to occupy a substantial part of a cell.
        active = cv2.resize((delta > 28).astype(np.float32), (GRID, GRID), interpolation=cv2.INTER_AREA)
        values = np.select([active >= 0.45, active >= 0.25, active >= 0.14], [0, 1, 2], default=4)
        if values.mean() < 2.6 or values.min() == 4:
            return None
        return {"learnedMask": "".join(str(v) for v in values.flat), "sampleCount": len(stack),
                "dynamicCells": int(np.count_nonzero(values != 4))}
