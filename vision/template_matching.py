"""Image geometry shared by the offline recognizer and verification sessions."""
import cv2
import numpy as np


def content_bounds(image):
    height, width = image.shape[:2]
    # Opt-in: only contiguous near-black rows/columns spanning the whole image.
    # This does not claim to identify Android system bars or arbitrary app panels.
    dark = image.max(axis=2) <= 8
    rows = dark.mean(axis=1) >= 0.999
    cols = dark.mean(axis=0) >= 0.999
    def edges(flags):
        indices = np.flatnonzero(~flags)
        if not len(indices):
            raise ValueError("当前画面全黑，无法确定显示区域")
        return int(indices[0]), int(indices[-1]) + 1
    top, bottom = edges(rows)
    left, right = edges(cols)
    if right-left < width*0.5 or bottom-top < height*0.5:
        raise ValueError("黑边占比异常，无法可靠确定显示区域")
    return {"bounds": {"x": left, "y": top, "width": right-left, "height": bottom-top},
            "detected": top > 0 or left > 0 or bottom < height or right < width}


def scaled_template(original, width, height, name):
    if (width, height) == (original.shape[1], original.shape[0]):
        candidate = original
    else:
        down = width <= original.shape[1] and height <= original.shape[0]
        interpolation = cv2.INTER_AREA if down else cv2.INTER_CUBIC
        candidate = cv2.resize(original, (width, height), interpolation=interpolation)
    if float(candidate.std()) < 0.01:
        raise ValueError(f"Template {name} contains no image variation")
    return candidate


def peaks(source, candidate, count):
    height, width = candidate.shape
    scores = cv2.matchTemplate(source, candidate, cv2.TM_CCOEFF_NORMED)
    for rank in range(count):
        _, score, _, location = cv2.minMaxLoc(scores)
        yield rank, score, location
        if rank + 1 < count:
            x, y = location
            scores[max(0, y-height//2):y+height//2+1, max(0, x-width//2):x+width//2+1] = -1


def distinct(a, b):
    w = min(a["x"] + a["width"], b["x"] + b["width"]) - max(a["x"], b["x"])
    h = min(a["y"] + a["height"], b["y"] + b["height"]) - max(a["y"], b["y"])
    overlap = max(0, w) * max(0, h)
    union = a["width"] * a["height"] + b["width"] * b["height"] - overlap
    return overlap / max(1, union) < 0.3
