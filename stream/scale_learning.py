"""每个验证进程只服务一台设备、一个分辨率和一个轮次。"""
from statistics import median


def scale_group(folder, black, area):
    if folder is None or not isinstance(area, dict):
        return None
    if not all(isinstance(area.get(k), int) for k in ("x", "y", "width", "height")):
        return None
    return folder, black, area["x"], area["y"], area["width"], area["height"]


def dominant_scale(samples):
    if len(samples) < 3:
        return None
    # 不同尺寸的小图标会有像素取整误差。横纵倍率必须同时接近，混合倍率不取平均值。
    center_x, center_y = map(median, zip(*samples))
    close = [(x, y) for x, y in samples
             if abs(x - center_x) <= center_x * 0.03 and abs(y - center_y) <= center_y * 0.03]
    if len(close) < 3 or len(close) * 3 < len(samples) * 2:
        return None
    return tuple(map(median, zip(*close)))


class FolderScales:
    def __init__(self, size, samples):
        self.samples = {}
        self.preferred = {}
        # 本地缓存按新到旧传入，先加入较早的样本，随后优先保留本轮新命中。
        for item in reversed(samples):
            if (item["width"], item["height"]) != size:
                continue
            group = scale_group(item["folderPath"], item["blackBars"], item["viewport"])
            self.observe(group, item["digest"], item["x"], item["y"])

    def observe(self, group, digest, sx, sy):
        if group is None or not digest or not (0.1 <= sx <= 5 and 0.1 <= sy <= 5):
            return
        values = self.samples.setdefault(group, {})
        if digest in values:
            return
        if len(values) >= 16:
            del values[next(iter(values))]
        values[digest] = (sx, sy)
        scale = dominant_scale(values.values())
        if scale:
            self.preferred[group] = scale
        else:
            self.preferred.pop(group, None)
