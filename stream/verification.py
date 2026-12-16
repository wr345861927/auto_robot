"""Read-only verification transport. One process owns exactly one pass."""
import base64
from collections import Counter
from contextlib import closing
import json
import os
from pathlib import Path
import queue
import struct
import subprocess
import sys
import threading
import time

import cv2
import numpy as np

from matcher import Matcher
from recording import Recording
from stability import MotionSamples

MAX_BYTES = 256 * 1024 * 1024
MAX_SECONDS = 300
HEADER = struct.Struct(">QI")
OUTPUT = threading.Lock()


def emit(**fields):
    with OUTPUT:
        print(json.dumps(fields, allow_nan=False), flush=True)


def preview_data(picture, size):
    _, encoded = cv2.imencode(".jpg", picture, [cv2.IMWRITE_JPEG_QUALITY, 78])
    return dict(preview="data:image/jpeg;base64," + base64.b64encode(encoded).decode("ascii"),
                width=size[0], height=size[1])


def lines():
    # Avoid leaving a daemon blocked inside a buffered Python reader at shutdown.
    data = bytearray()
    while True:
        chunk = os.read(sys.stdin.fileno(), 16384)
        if not chunk:
            return
        data.extend(chunk)
        while b"\n" in data:
            line, _, data = data.partition(b"\n")
            yield line.decode("utf-8")


def commands(session):
    # The pipe closing also terminates a worker whose host has exited.
    try:
        for line in session.input:
            action = line.strip()
            if action == "finish":
                session.finish.set()
            elif action == "stopScan":
                session.skip.set()
            elif action == "reconnect":
                session.retry.set()
            elif action == "cancel":
                break
    finally:
        session.cancel.set()
        session.finish.set()


class Selector:
    """Protect both sides of a change, including small short-lived popups."""
    def __init__(self, keep):
        self.keep = keep
        self.previous = None
        self.activity = np.zeros((36, 20), np.float32)
        self.last_change = None
        self.last_kept = -1.
        self.last_distinct = None

    def add(self, index, frame, timestamp):
        small = frame.reformat(width=200, height=360, format="gray").to_ndarray()
        # 缩略图相似只影响代表帧选择。原始像素有变化时仍参与补扫，避免漏掉短暂的小图标。
        if self.last_distinct is not None and cv2.norm(small, self.last_distinct, cv2.NORM_INF) <= 3:
            previous = self.previous[1]
            if frame.format.name != previous.format.name:
                return False
            return all(np.array_equal(np.frombuffer(left, np.uint8), np.frombuffer(right, np.uint8))
                       for left, right in zip(previous.planes, frame.planes))
        self.last_distinct = small
        if self.previous is None:
            self.keep(index, frame)
            self.last_kept = timestamp
        else:
            old_index, old_frame, old_small = self.previous
            difference = cv2.absdiff(old_small, small)
            blocks = cv2.resize(difference, (20, 36), interpolation=cv2.INTER_AREA)
            moving = blocks >= 8
            self.activity *= 0.78
            self.activity += moving * 0.22
            changed = (difference.mean() > 12 and timestamp - self.last_kept >= 0.35
                       or np.any((blocks >= 12) & (self.activity < 0.5))
                       or np.count_nonzero(difference > 70) >= 6 and blocks.max() < 12)
            if changed:
                self.keep(old_index, old_frame)
                self.keep(index, frame)
                self.last_change = timestamp
                self.last_kept = timestamp
            elif self.last_change is not None and timestamp - self.last_change >= 0.19:
                self.keep(index, frame)
                self.last_change = None
                self.last_kept = timestamp
            elif timestamp - self.last_kept >= 1:
                self.keep(index, frame)
                self.last_kept = timestamp
        self.previous = index, frame, small
        return False


class Session:
    def __init__(self, args, spec, stream, decoder, video_size, recording=None):
        self.args = args
        self.spec = spec
        self.directory = Path(spec["directory"])
        self.stream_type = stream
        self.decoder = decoder
        self.video_size = video_size
        self.recording = recording
        self.cancel = threading.Event()
        self.finish = threading.Event()
        self.stream = None
        self.skip = threading.Event()
        self.retry = threading.Event()
        self.done = threading.Event()
        self.live = queue.Queue(maxsize=4)
        self.selected = set()
        self.scanned = set()
        self.duplicates = set()
        self.times = []
        self.segments = []
        self.evidence = {}
        self.observations = {}
        self.uses = Counter()
        self.size = None
        self.matcher = None
        self.started = None
        self.previous_time = 0.
        self.last_preview = -1.
        self.reason = ""
        self.bytes = 0
        self.storage = threading.Lock()
        self.phase = "starting"
        self.progress = 0
        self.problem = ""
        self.disk_error = None

    def interrupted(self):
        return self.cancel.is_set() or self.skip.is_set()

    def elapsed(self):
        if self.started is None:
            return self.previous_time
        return self.previous_time + time.monotonic() - self.started

    def optimization_stats(self):
        fields = self.matcher.stats() if self.matcher else {}
        fields["duplicateFrames"] = fields.get("duplicateFrames", 0) + len(self.duplicates)
        return fields

    def heartbeat(self):
        while not self.done.wait(0.35):
            if not self.recording and self.elapsed() >= MAX_SECONDS and not self.finish.is_set():
                self.reason = "达到 5 分钟上限"
                self.finish.set()
            stream = self.stream
            if self.finish.is_set() and stream and not stream.stop.is_set():
                stream.close()
            phase = "drain" if self.finish.is_set() and self.phase in ("live", "paused") else self.phase
            fields = dict(phase=phase, elapsed=round(self.elapsed(), 2), kept=len(self.selected),
                          frames=len(self.times), bytes=self.bytes, width=self.size and self.size[0],
                          height=self.size and self.size[1], reason=self.reason, problem=self.problem,
                          backlog=max(0, len(self.selected) - len(self.scanned)), progress=self.progress)
            if self.matcher:
                fields["threads"] = min(len(self.matcher.pending), self.matcher.threads)
            emit(**fields, **self.optimization_stats())

    def keep(self, index, frame):
        if index in self.selected or index in self.duplicates:
            return
        self.selected.add(index)
        try:
            self.live.put_nowait((index, frame))
        except queue.Full:
            # The compressed stream retains this index for ordered catch-up.
            pass

    def record(self, stream, flags, payload, frames):
        if self.finish.is_set():
            return
        if self.size is None:
            self.size = stream.screen_size
        if stream.screen_size != self.size:
            raise ValueError("设备分辨率已改变，请恢复原分辨率和方向后重连。")
        if any((frame.width, frame.height) != self.video_size(self.size) for frame in frames):
            raise ValueError("屏幕方向或分辨率已改变，请恢复后重连。")
        with self.storage:
            length = len(payload) + HEADER.size
            if self.bytes + length > MAX_BYTES:
                self.reason = "达到 256 MB 上限"
                self.finish.set()
                return
            try:
                self.file.write(HEADER.pack(flags, len(payload)))
                self.file.write(payload)
            except OSError as error:
                self.disk_error = error
                self.finish.set()
                return
            self.bytes += length
        for frame in frames:
            if self.started is None:
                self.started = time.monotonic()
                self.phase = "live"
            index = len(self.times)
            timestamp = self.elapsed()
            self.times.append(timestamp)
            # A PyAV frame caches its scaler. Complete every producer-side
            # conversion before handing the frame to the matching thread.
            if timestamp - self.last_preview >= 0.35:
                self.last_preview = timestamp
                preview = frame.reformat(width=max(1, round(480 * frame.width / frame.height)),
                                         height=480, format="bgr24").to_ndarray()
                self.preview(preview)
            if self.selector.add(index, frame, timestamp):
                self.duplicates.add(index)

    def preview(self, picture):
        emit(phase=self.phase, **preview_data(picture, self.size))

    def update(self, key, result):
        emit(assetId=key, result=result)

    def picture(self, frame, grayscale=False):
        if self.recording:
            picture = self.recording.picture(frame)
        elif isinstance(frame, np.ndarray):
            picture = frame
        else:
            picture = frame.to_ndarray(format="bgr24")
        if grayscale:
            picture = cv2.cvtColor(picture, cv2.COLOR_BGR2GRAY)
        if not self.recording and (picture.shape[1], picture.shape[0]) != self.size:
            picture = cv2.resize(picture, self.size, interpolation=cv2.INTER_LINEAR)
        return picture

    def inspect(self, index, frame, dense=False):
        if not self.matcher:
            self.matcher = Matcher(self.spec["assets"], self.size, self.update, self.interrupted,
                                   self.spec.get("scaleSamples", []))
            emit(threads=self.matcher.threads)
        if not self.matcher.pending or self.interrupted():
            return
        picture = self.picture(frame)
        path = self.directory / f"{index}.jpg"

        def save(key, match):
            if not self.uses[index]:
                _, data = cv2.imencode(".jpg", picture, [cv2.IMWRITE_JPEG_QUALITY, 95])
                with self.storage:
                    if self.bytes + data.nbytes > MAX_BYTES:
                        self.reason = "达到 256 MB 上限"
                        self.finish.set()
                        self.skip.set()
                        return
                    path.write_bytes(data.tobytes())
                    self.bytes += data.nbytes
            previous = self.evidence.get(key)
            self.evidence[key] = index
            self.uses[index] += 1
            if previous is not None:
                self.uses[previous] -= 1
                if not self.uses[previous]:
                    old = self.directory / f"{previous}.jpg"
                    with self.storage:
                        self.bytes -= old.stat().st_size
                        old.unlink()
            observation = dict(match, time=self.times[index], dense=dense, frame=index,
                               width=self.size[0], height=self.size[1])
            self.observations[key] = observation
            self.update(key, observation)

        self.matcher.match(picture, save)
        self.scanned.add(index)

    def single(self):
        self.phase = "snapshot"
        result = subprocess.run([self.args.adb, "-s", self.args.serial, "exec-out", "screencap", "-p"],
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=12,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode or not result.stdout:
            raise RuntimeError("截图失败，请确认设备在线且屏幕已解锁。")
        picture = cv2.imdecode(np.frombuffer(result.stdout, np.uint8), cv2.IMREAD_COLOR)
        if picture is None:
            raise RuntimeError("无法解码设备截图，请重新连接。")
        h, w = picture.shape[:2]
        self.size = w, h
        self.times.append(0.)
        self.selected.add(0)
        self.preview(cv2.resize(picture, (max(1, round(w * 480 / h)), 480)))
        self.inspect(0, picture)

    def capture(self):
        while not self.finish.is_set():
            self.phase = "starting"
            self.problem = ""
            self.selector = Selector(self.keep)
            path = self.directory / f"video-{len(self.segments)}.h264"
            self.segments.append((len(self.times), path))
            with path.open("wb") as self.file:
                stream = self.stream_type(self.args, self)
                self.stream = stream
                try:
                    while not self.finish.is_set():
                        try:
                            index, frame = self.live.get(timeout=0.1)
                        except queue.Empty:
                            if stream.error or not stream.thread.is_alive():
                                break
                            continue
                        self.inspect(index, frame)
                        if not self.matcher.pending:
                            self.finish.set()
                finally:
                    if self.finish.is_set():
                        self.phase = "drain"
                    stream.close()
                    self.previous_time = self.elapsed()
                    self.started = None
                    stream.thread.join()
                    self.stream = None
            if self.disk_error:
                raise RuntimeError("临时录屏写入失败，请检查磁盘可用空间。")
            if not self.finish.is_set():
                self.problem = stream.error or "视频连接中断"
                if not self.times:
                    raise RuntimeError(self.problem)
                self.retry.clear()
                self.phase = "paused"
                while not self.finish.is_set() and not self.retry.wait(0.2):
                    pass
        if not self.times and not self.cancel.is_set():
            raise RuntimeError("尚未采集到画面，请等预览开始后再结束。")

    def preview_recording(self, frame, timestamp):
        now = time.monotonic()
        if now - self.last_preview >= 0.35:
            self.last_preview = now
            picture = self.recording.picture(frame, preview=True)
            emit(phase=self.phase, previewTime=timestamp, **preview_data(picture, self.size))

    def scan_recording(self):
        def inspect_selected(index, frame):
            if index not in self.selected and not self.interrupted():
                self.selected.add(index)
                self.inspect(index, frame)

        selector = Selector(inspect_selected)
        self.phase = "video"
        with closing(self.recording.frames()) as frames:
            for index, (timestamp, frame) in enumerate(frames):
                if self.interrupted():
                    return
                if not index:
                    self.size = self.recording.size
                    emit(duration=self.recording.duration)
                self.times.append(timestamp)
                self.previous_time = timestamp
                if self.recording.duration > 0:
                    self.progress = min(99, int(100 * timestamp / self.recording.duration))
                elif self.recording.frame_count:
                    self.progress = min(99, int(100 * index / self.recording.frame_count))
                self.preview_recording(frame, timestamp)
                if selector.add(index, frame, timestamp):
                    self.duplicates.add(index)
                if self.matcher and not self.matcher.pending:
                    return
        self.progress = 100
        self.previous_time = max(self.previous_time, self.recording.duration)

    def replay_frames(self):
        if self.recording:
            with closing(self.recording.frames()) as frames:
                for index, (_, frame) in enumerate(frames):
                    yield index, frame
            return
        for start, path in self.segments:
            decoder = self.decoder()
            index = start
            with path.open("rb") as video:
                while not self.interrupted():
                    header = video.read(HEADER.size)
                    if not header:
                        break
                    flags, length = HEADER.unpack(header)
                    for frame in decoder.decode(flags, video.read(length)):
                        yield index, frame
                        index += 1

    def replay(self, indices, dense, collect=None):
        if not indices or self.interrupted():
            return
        total = len(indices)
        self.progress = 0
        with closing(self.replay_frames()) as frames:
            for index, frame in frames:
                if self.interrupted() or (collect is None and self.matcher and not self.matcher.pending):
                    return
                if index not in indices:
                    continue
                if self.recording:
                    self.preview_recording(frame, self.times[index])
                if collect is None:
                    self.inspect(index, frame, dense)
                else:
                    collect(index, frame)
                indices.remove(index)
                self.progress = round(100 * (1 - len(indices) / total))
                if not indices:
                    return
        if indices and not self.interrupted():
            raise RuntimeError("录屏解码不完整，请检查视频或重新采集。")

    def learn_motion(self):
        if self.interrupted() or len(self.times) < 3:
            return
        samples = {}
        requests = {}
        for key, item in self.observations.items():
            if len(item["boxes"]) != 1:
                continue
            rect = item["boxes"][0]
            if min(rect["width"], rect["height"]) < 48:
                continue
            index = item["frame"]
            neighbors = [i for i in (index - 8, index - 4, index - 1, index + 1, index + 4, index + 8)
                         if 0 <= i < len(self.times) and abs(self.times[i] - self.times[index]) <= 1.6]
            if len(neighbors) < 2:
                continue
            samples[key] = MotionSamples(rect)
            for i in [index, *neighbors]:
                requests.setdefault(i, []).append(key)
        if not requests:
            return
        self.phase = "drain"

        def collect(index, frame):
            if self.interrupted():
                return
            gray = self.picture(frame, grayscale=True)
            for key in requests[index]:
                bucket = samples[key]
                if not bucket.samples:
                    anchor = self.directory / (str(self.evidence[key]) + ".jpg")
                    pixels = cv2.imdecode(np.frombuffer(anchor.read_bytes(), np.uint8), cv2.IMREAD_GRAYSCALE)
                    if pixels is None:
                        continue
                    bucket.add(pixels, anchor=True)
                bucket.add(gray)

        # Decode the neighboring frames once, without saving additional screenshots.
        self.replay(set(requests), False, collect)
        if not self.interrupted():
            for key, bucket in samples.items():
                learned = bucket.result()
                if learned:
                    self.update(key, dict(self.observations[key], **learned))

    def drain_capture(self):
        self.capture()
        if self.interrupted() or (self.matcher and not self.matcher.pending):
            return
        self.phase = "drain"
        self.problem = ""
        while not self.live.empty() and not self.interrupted():
            if self.matcher and not self.matcher.pending:
                return
            self.inspect(*self.live.get_nowait())
        self.replay(self.selected - self.scanned - self.duplicates, False)

    def continuous(self):
        if self.recording:
            self.scan_recording()
        else:
            self.drain_capture()
        if self.matcher and self.matcher.pending and not self.interrupted():
            self.phase = "scan"
            self.replay(set(range(len(self.times))) - self.scanned - self.duplicates, True)

    def run(self):
        threading.Thread(target=commands, args=(self,), daemon=True).start()
        threading.Thread(target=self.heartbeat, daemon=True).start()
        try:
            if self.spec["single"]:
                self.single()
            else:
                self.continuous()
                self.learn_motion()
                if self.recording and not self.cancel.is_set():
                    self.recording.check_file()
        finally:
            self.done.set()
            if self.matcher:
                self.matcher.close()
            for _, path in self.segments:
                path.unlink(missing_ok=True)
        emit(phase="cancelled" if self.cancel.is_set() else "done", elapsed=round(self.elapsed(), 2),
             kept=len(self.selected), frames=len(self.times), reason=self.reason, incomplete=self.skip.is_set(),
             **self.optimization_stats())


def run_verification(args=None, stream=None, decoder=None, video_size=None):
    try:
        messages = lines()
        spec = json.loads(next(messages))
        recording = Recording(spec["videoPath"]) if args is None else None
        if recording and spec.get("previewOnly"):
            with closing(recording.frames()) as frames:
                _, frame = next(frames)
                picture = recording.picture(frame, preview=True)
                emit(duration=recording.duration, videoBytes=recording.signature[0],
                     **preview_data(picture, recording.size))
            return
        session = Session(args, spec, stream, decoder, video_size, recording)
        session.input = messages
        session.run()
    except Exception as exc:
        emit(phase="error", problem=str(exc) or "验证未完成，请检查设备和素材。")
