"""从横排文字的相对位置寻找重复行列，返回可绑定字段及本次运行的复读区域。"""

from dataclasses import dataclass
from hashlib import sha256
from statistics import median
import math

import numpy as np


@dataclass(frozen=True)
class Block:
    text: str
    left: int
    top: int
    right: int
    bottom: int
    score: float

    @property
    def height(self):
        return self.bottom - self.top

    @property
    def center(self):
        return (self.top + self.bottom) / 2

    def bounds(self):
        return {"x": self.left, "y": self.top, "width": self.right - self.left, "height": self.height}

    def cell(self):
        return {"text": self.text, "confidence": self.score, "bounds": self.bounds()}


def _has_digit(text):
    return any(c.isdecimal() for c in text)


def _label(text):
    return bool(text) and (text[0].isalpha() or (not _has_digit(text) and any(c.isalpha() for c in text)))


def _number_shape(text):
    # 复用时数字可以变化，位数、前导符号、分隔符或单位变了就重新定位，避免裁掉边缘。
    return "".join("0" if c.isdecimal() else "+" if c in "+-−＋－" else c for c in text if not c.isspace())


def _surroundings(image, rects, stride):
    # 局部复读无法发现新增的行或另一张同名表。跳过数值区，检查其余画面有无变化。
    step = max(1, min(image.shape[:2]) // 320)
    sample = image[::step, ::step].copy()
    for i, (x, y, right, bottom) in enumerate(rects):
        if i % stride:
            sample[math.ceil(y / step):math.ceil(bottom / step), math.ceil(x / step):math.ceil(right / step)] = 0
    return sha256(sample).hexdigest()


def _text_lines(items, minimum):
    lines = []
    for item in items:
        box = item["bounds"]
        if item["confidence"] < minimum or not item["text"].strip() or min(box["width"], box["height"]) <= 0:
            continue
        lines.append(Block(item["text"].strip(), box["x"], box["y"], box["x"] + box["width"],
                           box["y"] + box["height"], item["confidence"]))
    rows = []
    for box in sorted(lines, key=lambda b: b.center):
        same_line = False
        if rows:
            previous = rows[-1]
            gap = abs(box.center - median(b.center for b in previous))
            same_line = gap <= 0.62 * median([box.height] + [b.height for b in previous])
        if not same_line:
            rows.append([])
        rows[-1].append(box)
    return [sorted(row, key=lambda b: b.left) for row in rows if len(row) >= 2]


def _tables(rows):
    group = []
    centers = []
    for row in rows:
        center = median(b.center for b in row)
        if group:
            size = median([b.height for b in group[-1] + row])
            left = median(r[0].left for r in group)
            right = median(r[-1].right for r in group)
            shift = max(abs(row[0].left - left), abs(row[-1].right - right))
            max_step = 5 * size
            if len(centers) > 1:
                max_step = min(max_step, 1.65 * median(y - x for x, y in zip(centers, centers[1:])))
            if shift > max(1.9 * size, (right - left) * 0.13) or center - centers[-1] > max_step:
                if len(group) >= 2:
                    yield group
                group = []
                centers = []
        group.append(row)
        centers.append(center)
    if len(group) >= 2:
        yield group


def _columns(table, width):
    # 只有多行都留白的位置才是列间隙。单行粘连时仍可用其余行确定切分点。
    height = median(b.height for row in table for b in row)
    votes = np.zeros(width, dtype=np.int32)
    for row in table:
        for left, right in zip(row, row[1:]):
            if right.left - left.right > height * 0.25:
                votes[left.right:right.left] += 1
    mask = votes >= max(2, math.ceil(0.6 * len(table)))
    changes = np.flatnonzero(np.diff(np.pad(mask.astype(np.int8), 1)))
    cuts = [int((a + b) // 2) for a, b in changes.reshape(-1, 2) if b - a > height * 0.25]
    if not cuts or len(cuts) > 32:
        return []
    columns = []
    for left, right in zip([0] + cuts, cuts + [width]):
        members = [b for row in table for b in row if left <= b.left and b.right <= right]
        if not members:
            return []
        columns.append((left, right, median(b.left for b in members), median(b.right for b in members),
                        median(b.height for b in members)))
    return columns


def _crop_box(block, col, height, padx, pady):
    left, right, _, _, _ = col
    dx = block.height * padx
    dy = block.height * pady
    return [max(left, round(block.left - dx)), max(0, round(block.top - dy)),
            min(right, round(block.right + dx)), min(height, round(block.bottom + dy))]


def _recognize(engine, image, rects):
    if not rects:
        return []
    tiles = [np.ascontiguousarray(image[y:t, x:r]) for x, y, r, t in rects]
    result = engine.recognize_txt(tiles)
    return [(s.strip(), float(conf)) for s, conf in zip(result.txts, result.scores, strict=True)]


def _candidate(row, col):
    left, right, start, end, size = col
    # 小字的检测框可能略跨过间隙，只有实质占据相邻列时才拆分。
    hits = [b for b in row if left <= (b.left + b.right) / 2 < right
            or min(b.right, right) - max(b.left, left) > 0.5 * b.height]
    if not hits:
        return None, False
    if len(hits) > 1:
        # 落在常见列宽之外的独立图标不能决定数值。两个数字竞争同一格时拒绝猜测。
        core = [b for b in hits if min(b.right, end) - max(b.left, start) > 0.3 * min(b.right - b.left, end - start)]
        if len(core) == 1 and _has_digit(core[0].text) and sum(_has_digit(b.text) for b in hits) == 1:
            hits = core
        elif sum(_has_digit(b.text) for b in hits) > 1:
            return None, False
    if len(hits) == 1 and max(left - hits[0].left, hits[0].right - right) <= 0.5 * hits[0].height:
        return hits[0], False
    x1 = max(left, hits[0].left)
    x2 = min(right, max(b.right for b in hits))
    if x1 == left:
        x1 = max(x1, round(start - 0.12 * size))
    if x2 == right:
        x2 = min(x2, round(end + 0.12 * size))
    if x2 <= x1:
        return None, False
    return Block("", x1, min(b.top for b in hits), x2, max(b.bottom for b in hits), 0), True


def _cells(engine, image, table, cols, minimum):
    cells = []
    pending = []
    for i, row in enumerate(table):
        cells.append([])
        for j, col in enumerate(cols):
            block, split = _candidate(row, col)
            cells[i].append(block)
            if split:
                pending.append((i, j, block))
    if pending:
        reads = []
        for dx, dy in [(0.10, 0.15), (0.23, 0.18)]:
            rects = [_crop_box(b, cols[j], image.shape[0], dx, dy) for _, j, b in pending]
            reads.append(_recognize(engine, image, rects))
        for (i, j, box), first, second in zip(pending, *reads, strict=True):
            score = min(first[1], second[1])
            if first[0] and first[0] == second[0] and score >= minimum:
                cells[i][j] = Block(first[0], box.left, box.top, box.right, box.bottom, score)
            else:
                cells[i][j] = None
    return cells


def _roles(cells):
    required = max(2, math.ceil(len(cells) * 0.65))
    labels = []
    values = []
    for i, column in enumerate(zip(*cells)):
        words = [b.text for b in column if b]
        if sum(_label(word) for word in words) >= required:
            labels.append(i)
        elif sum(_has_digit(word) for word in words) >= required:
            values.append(i)
    if len(labels) != 1 or not values:
        return []
    return [labels[0], *values]


def _table_result(rows, layout):
    data = []
    for row in rows:
        label = row[0]
        if not label or not _label(label.text):
            continue
        values = [b.cell() if b and _has_digit(b.text) else None for b in row[1:]]
        data.append({"label": label.text, "labelBounds": label.bounds(), "values": values})
    if len(data) < 2:
        return None
    return {"columns": len(rows[0]) - 1, "rows": data, "layout": layout}


def _discover(engine, image, items, minimum):
    height, width = image.shape[:2]
    tables = []
    for table in _tables(_text_lines(items, minimum)):
        cols = _columns(table, width)
        if not cols or len(cols) * len(table) > 512:
            continue
        cells = _cells(engine, image, table, cols, minimum)
        roles = _roles(cells)
        if not roles:
            continue
        rows = [[row[j] for j in roles] for row in cells]
        layout = None
        if all(all(row) and _label(row[0].text) and all(_has_digit(b.text) for b in row[1:]) for row in rows):
            rects = []
            for row in rows:
                for j, b in zip(roles, row):
                    col = cols[j]
                    wide = Block("", min(b.left, col[2]), b.top, max(b.right, col[3]), b.bottom, 0)
                    rects.append(_crop_box(wide, col, height, 0.19, 0.15))
            layout = {"width": width, "height": height, "labels": [row[0].text for row in rows],
                      "shapes": [[_number_shape(b.text) for b in row[1:]] for row in rows],
                      "surroundings": _surroundings(image, rects, len(roles)),
                      "stride": len(roles), "rects": rects}
        result = _table_result(rows, layout)
        if result:
            tables.append(result)
    return tables


def _reuse(engine, image, layout, minimum):
    if not layout:
        return None
    height, width = image.shape[:2]
    if width != layout["width"] or height != layout["height"]:
        return None
    rects = layout["rects"]
    stride = layout["stride"]
    labels = layout["labels"]
    if not 2 <= stride <= 33 or len(rects) != stride * len(labels) or not 2 <= len(labels) <= 256:
        return None
    shapes = layout.get("shapes", [])
    if len(shapes) != len(labels) or any(len(row) != stride - 1 for row in shapes):
        return None
    if len(rects) > 512 or not all(0 <= x < r <= width and 0 <= y < t <= height for x, y, r, t in rects):
        return None
    if layout.get("surroundings") != _surroundings(image, rects, stride):
        return None
    rows = []
    for i, (text, score) in enumerate(_recognize(engine, image, rects)):
        if score < minimum or not text:
            return None
        if i % stride == 0:
            if text != labels[i // stride]:
                return None
            rows.append([])
        elif not _has_digit(text) or _number_shape(text) != shapes[i // stride][i % stride - 1]:
            return None
        rows[-1].append(Block(text, *rects[i], score))
    return _table_result(rows, layout)


def analyze(engine, image, layout, minimum, read_items):
    cached = _reuse(engine, image, layout, minimum)
    if cached:
        return {"tables": [cached], "method": "reuse"}
    items = read_items(image, upright=True)
    return {"tables": _discover(engine, image, items, minimum), "method": "scan"}
