"""只读访问本地录屏。选帧、补扫和动态蒙版分析按同一顺序解码。"""
from pathlib import Path

import av
import cv2


FORMATS = {
    ".mp4": "mov",
    ".mov": "mov",
    ".m4v": "mov",
    ".3gp": "mov",
    ".mkv": "matroska",
    ".webm": "matroska",
    ".avi": "avi",
}


def check_size(width, height):
    if max(width, height) > 16384 or width * height > 40_000_000:
        raise ValueError("录屏分辨率过大，请降低分辨率后再验证。")


class Recording:
    def __init__(self, path):
        self.path = Path(path)
        self.format = FORMATS.get(self.path.suffix.lower())
        if not self.format:
            raise ValueError("请选择 MP4、MOV、M4V、3GP、MKV、WebM 或 AVI 录屏视频。")
        self.signature = self.file_signature()
        self.size = None
        self.rotation = None
        self.duration = 0.
        self.frame_count = 0

    def file_signature(self):
        try:
            info = self.path.stat()
        except OSError as error:
            raise ValueError("录屏视频无法访问，请重新选择文件。") from error
        return info.st_size, info.st_mtime_ns, info.st_ino

    def check_file(self):
        if self.file_signature() != self.signature:
            raise ValueError("录屏视频已变更，请重新选择文件并验证。")

    def check_frame(self, frame):
        if frame.is_corrupt:
            raise ValueError("录屏包含损坏的画面，请检查文件是否完整。")
        width, height = frame.width, frame.height
        check_size(width, height)
        rotation = frame.rotation % 360
        if rotation % 90:
            raise ValueError("录屏旋转角度无效，请转正画面后再验证。")
        if rotation in (90, 270):
            width, height = height, width
        if self.size is None:
            self.size = width, height
            self.rotation = rotation
        if self.size != (width, height) or self.rotation != rotation:
            raise ValueError("录屏中途改变了分辨率或方向，请分段验证。")

    def picture(self, frame, preview=False):
        if preview:
            scale = min(1., 640 / max(self.size))
            frame = frame.reformat(width=max(1, round(frame.width * scale)),
                                   height=max(1, round(frame.height * scale)), format="bgr24")
        image = frame.to_ndarray(format="bgr24")
        if self.rotation == 90:
            return cv2.rotate(image, cv2.ROTATE_90_COUNTERCLOCKWISE)
        if self.rotation == 180:
            return cv2.rotate(image, cv2.ROTATE_180)
        if self.rotation == 270:
            return cv2.rotate(image, cv2.ROTATE_90_CLOCKWISE)
        return image

    def frames(self):
        self.check_file()
        try:
            # 传入只读文件句柄并固定容器，禁止解码器跟随播放列表和外部引用。
            with self.path.open("rb") as source, av.open(
                source, format=self.format, timeout=12, container_options={"protocol_whitelist": "none"}
            ) as video:
                stream = next((track for track in video.streams.video
                               if not track.disposition & av.stream.Disposition.attached_pic), None)
                if stream is None:
                    raise ValueError("文件中没有视频画面，请选择包含画面的录屏。")
                check_size(stream.width, stream.height)
                if stream.duration and stream.time_base:
                    self.duration = float(stream.duration * stream.time_base)
                elif video.duration:
                    self.duration = video.duration / av.time_base
                self.frame_count = stream.frames
                fps = float(stream.average_rate or 30)
                origin = None
                previous = 0.
                for index, frame in enumerate(video.decode(stream)):
                    self.check_frame(frame)
                    # 以首帧为零点，保留可变帧率录屏的实际时间间隔。
                    timestamp = previous + 1 / fps if index else 0.
                    if frame.time is not None:
                        if origin is None:
                            origin = frame.time - timestamp
                        timestamp = max(previous, frame.time - origin)
                    previous = timestamp
                    yield timestamp, frame
                if self.size is None:
                    raise ValueError("录屏没有可解码的画面，请检查文件是否完整。")
        except (OSError, av.error.FFmpegError) as error:
            raise ValueError("录屏读取或解码失败，请检查文件是否完整，或转为 H.264 编码的 MP4 后重试。") from error
