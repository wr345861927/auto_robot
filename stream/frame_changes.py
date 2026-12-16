"""本轮验证只对已检查过的静态区域复用未命中结果。"""
from functools import lru_cache
from heapq import merge

import cv2
import numpy as np

from template_matching import peaks


TILE = 24
KERNEL = np.ones((TILE, TILE), np.uint8)


def changed_regions(previous, gray):
    """按原始像素找变化，不用缩略图的平均差异排除小图标。"""
    if previous is None or previous.shape != gray.shape:
        return None
    diff = cv2.absdiff(previous, gray)
    height, width = gray.shape
    x, y, w, h = cv2.boundingRect(diff)
    if not w:
        return ()
    if w * h <= gray.size * 0.25:
        return ((x, y, x + w, y + h),)
    # H.264 会在整屏产生微弱的散点噪声。保留单点强变化及成片弱变化，
    # 只在变化分散时去噪，局部出现的低对比度小图标走上方的逐像素路径。
    active = cv2.compare(diff, 7, cv2.CMP_GT)
    active |= cv2.compare(cv2.blur(diff, (7, 7)), 3, cv2.CMP_GE)
    x, y, w, h = cv2.boundingRect(active)
    if not w:
        if cv2.mean(diff)[0] >= 0.5:
            return None
        return ()
    if w * h <= gray.size * 0.25:
        return ((x, y, x + w, y + h),)
    # 左上角为核原点，每格只要一个有效变化就会保留，包含屏幕边缘的残格。
    tiles = cv2.dilate(active, KERNEL, anchor=(0, 0))[::TILE, ::TILE]
    count, _, stats, _ = cv2.connectedComponentsWithStats(tiles)
    if count > 5:
        return None
    regions = []
    total = 0
    for x, y, w, h, _ in stats[1:].tolist():
        x0 = x * TILE
        y0 = y * TILE
        x1 = min(width, (x + w) * TILE)
        y1 = min(height, (y + h) * TILE)
        total += (x1 - x0) * (y1 - y0)
        regions.append((x0, y0, x1, y1))
    if total > gray.size * 0.35:
        return None
    return tuple(regions)


def update_reference(previous, gray, regions):
    if not regions:
        return gray
    # 只推进检查过的区域，静态区的慢速渐变会相对上次实际检查的像素累积。
    reference = previous.copy()
    for left, top, right, bottom in regions:
        reference[top:bottom, left:right] = gray[top:bottom, left:right]
    reference.flags.writeable = False
    return reference


def region_search(shape, regions):
    """在共享的整帧金字塔上裁剪，保持全屏缩放和坐标原点。"""
    height, width = shape

    @lru_cache(maxsize=2048)
    def windows(source_shape, template_shape):
        h, w = source_shape
        th, tw = template_shape
        result = []
        pixels = 0
        for left, top, right, bottom in regions:
            # 任意一个像素与变化区相交的模板都要查，另留一个像素覆盖缩放取整。
            x0 = max(0, left * w // width - tw)
            y0 = max(0, top * h // height - th)
            x1 = min(w, (right * w + width - 1) // width + tw)
            y1 = min(h, (bottom * h + height - 1) // height + th)
            pixels += (x1 - x0) * (y1 - y0)
            if pixels >= w * h * 0.65:
                return ((0, 0, w, h),)
            result.append((x0, y0, x1, y1))
        return tuple(result)

    def local_peaks(source, template, count, rect):
        x0, y0, x1, y1 = rect
        for _, score, (x, y) in peaks(source[y0:y1, x0:x1], template, count):
            yield score, (x + x0, y + y0)

    def locate(source, template, count):
        areas = windows(source.shape, template.shape)
        searches = [local_peaks(source, template, count, rect) for rect in areas]
        if len(searches) == 1:
            ordered = searches[0]
        else:
            ordered = merge(*searches, reverse=True)
        for rank, (score, point) in enumerate(ordered):
            yield rank, score, point
            if rank + 1 == count:
                break

    return locate
