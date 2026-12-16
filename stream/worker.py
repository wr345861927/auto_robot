"""Pinned scrcpy 3.3.4 video-only client. JSON lines on stdin/stdout, no GUI."""
import argparse
import base64
from collections import deque
from datetime import datetime, timezone
import io
import json
import os
import queue
import secrets
import socket
import struct
import subprocess
import sys
import threading
import time

import av
from PIL import Image

VERSION = "3.3.4"
MAX_PACKET = 32 * 1024 * 1024
CONTROL_TYPE_TOUCH = 2
TOUCH_ACTIONS = {"down": 0, "up": 1, "move": 2, "cancel": 3}
TOUCH_POINTER_FINGER = -2  # scrcpy pointer id for a generic finger


def trace(event, **details):
    if os.environ.get("AUTO_ROBOT_STREAM_LOG"):
        print(json.dumps({"event": event, "monotonic": time.monotonic(), **details},
                         ensure_ascii=False), file=sys.stderr, flush=True)


def video_size(size):
    """Match scrcpy Size.round8() without treating arbitrary resizing as alignment."""
    width, height = size
    portrait = height > width
    major, minor = (height, width) if portrait else (width, height)
    major &= ~7
    minor = min((minor + 4) & ~7, major)
    return (minor, major) if portrait else (major, minor)


def touch_message(action, x, y, size, pressure):
    """Serialize one scrcpy CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT (32 bytes)."""
    width, height = size
    return (struct.pack(">BBqiiHHHii", CONTROL_TYPE_TOUCH, action, TOUCH_POINTER_FINGER,
                        x, y, width, height, min(0xFFFF, int(pressure * 65536)), 0, 0))


def read_exact(connection, size, idle=None):
    data = bytearray()
    while len(data) < size:
        try:
            chunk = connection.recv(size - len(data))
        except socket.timeout:
            if idle is not None and not data and idle():
                continue
            raise
        if not chunk:
            raise EOFError("视频连接已断开")
        data.extend(chunk)
    return bytes(data)


class Decoder:
    """Consumes framed H.264 continuously; retains only the newest decoded frame."""
    def __init__(self):
        self.codec = av.CodecContext.create("h264", "r")
        self.codec.thread_count = 1
        self.config = b""

    def decode(self, flags, payload):
        if flags & (1 << 63):
            self.config += payload
            if len(self.config) > MAX_PACKET:
                raise ValueError("视频编码配置过大")
            return []
        packet = av.Packet(self.config + payload)
        self.config = b""
        return self.codec.decode(packet)


class Stream:
    def __init__(self, args, observer=None):
        self.observer = observer
        self.args = args
        self.stop = threading.Event()
        self.condition = threading.Condition()
        self.latest = None
        self.screen_size = None
        self.sequence = 0
        self.minimum_sequence = 0
        self.error = None
        self.connection = None
        self.control = None
        self.process = None
        self.port = None
        self.remote = "/data/local/tmp/auto-robot-scrcpy-" + secrets.token_hex(8) + ".jar"
        self.server_log = deque(maxlen=8)
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def command(self, *args):
        return [self.args.adb, "-s", self.args.serial, *args]

    def adb(self, *args):
        if self.stop.is_set():
            raise RuntimeError("视频流已停止")
        result = subprocess.run(self.command(*args), stdin=subprocess.DEVNULL, capture_output=True, timeout=8,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode:
            raise RuntimeError(result.stderr.decode("utf-8", errors="replace").strip())
        return result.stdout.decode("utf-8", errors="replace").strip()

    def run(self):
        try:
            trace("screen_size_start")
            self.screen_size = self.read_screen_size()
            trace("screen_size_ready", size=self.screen_size)
            scid = f"{secrets.randbits(31):08x}"
            self.adb("push", self.args.server, self.remote)
            trace("server_pushed")
            self.port = int(self.adb("forward", "tcp:0", "localabstract:scrcpy_" + scid))
            self.process = subprocess.Popen(self.command(
                "shell", "CLASSPATH=" + self.remote, "app_process", "/",
                "com.genymobile.scrcpy.Server", VERSION, "scid=" + scid,
                "tunnel_forward=true", "audio=false", "control=false" if self.observer else "control=true",
                # Device messages (clipboard) are never consumed here, so keep
                # the control socket write-only.
                "clipboard_autosync=false", "cleanup=true",
                "power_on=false", "video_codec=h264", "max_size=0",
                "video_bit_rate=8000000", "max_fps=" + str(self.args.fps),
                "send_device_meta=false", "send_dummy_byte=true", "send_codec_meta=true",
                "send_frame_meta=true", "log_level=warn"),
                # stdin belongs exclusively to the parent's JSON request reader.
                # Otherwise adb shell can consume fragments of those requests.
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            def drain():
                for line in self.process.stdout:
                    self.server_log.append(line.decode("utf-8", errors="replace").strip())
            threading.Thread(target=drain, daemon=True).start()
            deadline = time.monotonic() + 8
            while not self.stop.is_set():
                try:
                    connection = socket.create_connection(("127.0.0.1", self.port), timeout=0.5)
                    self.connection = connection
                    if read_exact(connection, 1) != b"\0":
                        raise ValueError("scrcpy 握手无效")
                    break
                except (OSError, EOFError):
                    if self.connection:
                        self.connection.close()
                        self.connection = None
                    if time.monotonic() > deadline or self.process.poll() is not None:
                        raise RuntimeError("scrcpy 服务未就绪：" + " / ".join(self.server_log))
                    self.stop.wait(0.05)
            if self.stop.is_set():
                return
            self.connection.settimeout(5)
            if not self.observer:
                self.connect_control()
            trace("handshake_ready")
            codec, width, height = struct.unpack(">III", read_exact(self.connection, 12))
            if codec != 0x68323634 or not (0 < width <= 16384 and 0 < height <= 16384):
                raise ValueError("scrcpy 视频格式或尺寸无效")
            decoder = Decoder()
            idle = None
            while not self.stop.is_set():
                flags, size = struct.unpack(">QI", read_exact(self.connection, 12, idle))
                if not 0 < size <= MAX_PACKET:
                    raise ValueError("scrcpy 视频包长度无效")
                if idle:
                    self.connection.settimeout(5)
                payload = read_exact(self.connection, size)
                frames = decoder.decode(flags, payload)
                if self.observer:
                    if frames or idle:
                        # A still device can stop sending packets. Poll the stop flag
                        # instead of waiting indefinitely for a blocked Windows recv.
                        idle = lambda: not self.stop.is_set() and self.process.poll() is None
                        self.connection.settimeout(0.35)
                    self.observer.record(self, flags, payload, frames)
                    continue
                for frame in frames:
                    with self.condition:
                        self.sequence += 1
                        if self.sequence == 1:
                            trace("first_frame")
                        self.latest = (frame, self.sequence, time.monotonic(),
                                       datetime.now(timezone.utc).isoformat())
                        self.condition.notify_all()
        except Exception as error:
            trace("stream_error", error=str(error), serverLog=list(self.server_log))
            with self.condition:
                self.error = str(error)
                self.latest = None
                self.condition.notify_all()
        finally:
            self.cleanup()

    def connect_control(self):
        # tunnel_forward: the server accepts video and then control before it
        # starts encoding, so control must be connected before the header read.
        deadline = time.monotonic() + 8
        while not self.stop.is_set():
            try:
                self.control = socket.create_connection(("127.0.0.1", self.port), timeout=0.5)
                trace("control_ready")
                return
            except OSError:
                if time.monotonic() > deadline or self.process.poll() is not None:
                    raise RuntimeError("scrcpy 控制通道未就绪：" + " / ".join(self.server_log))
                self.stop.wait(0.05)
        raise RuntimeError("视频流已停止")

    def touch(self, request):
        """Inject one touch event and report the encoder-space coordinates.

        Coordinates arrive in screen space (the preview frame size) and are
        converted to the encoder video space, which is the space the server
        maps back to device coordinates. A stale preview size is rejected.
        """
        action = TOUCH_ACTIONS.get(str(request.get("action")))
        if action is None:
            raise ValueError("触摸动作无效")
        if not self.screen_size:
            raise RuntimeError("视频流尺寸尚未就绪")
        if not self.control:
            raise RuntimeError("视频流未提供控制通道")
        screen = self.screen_size
        space = (int(request.get("width", 0)), int(request.get("height", 0)))
        if space != screen:
            raise ValueError(
                "预览画面尺寸已变化（预览 %d×%d，当前 %d×%d），请刷新预览后重试"
                % (space[0], space[1], screen[0], screen[1]))
        video = video_size(screen)
        x = min(max(round(float(request.get("x", 0)) * video[0] / screen[0]), 0), video[0] - 1)
        y = min(max(round(float(request.get("y", 0)) * video[1] / screen[1]), 0), video[1] - 1)
        pressure = 0.0 if action == TOUCH_ACTIONS["up"] else 1.0
        try:
            self.control.sendall(touch_message(action, x, y, video, pressure))
        except OSError as error:
            raise RuntimeError("控制通道写入失败：%s" % error)
        if action != TOUCH_ACTIONS["move"]:
            # The next preview frame must come from after this gesture.
            with self.condition:
                self.minimum_sequence = self.sequence + 1
        return {"x": x, "y": y, "width": video[0], "height": video[1]}

    def read_screen_size(self):
        # Capture once per stream start, not per video frame. This also respects
        # Android resolution overrides and the current screen orientation.
        result = subprocess.run(self.command("exec-out", "screencap", "-p"),
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=8,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode:
            raise RuntimeError("无法读取原始屏幕尺寸")
        with Image.open(io.BytesIO(result.stdout)) as screen:
            width, height = screen.size
        if not (0 < width <= 16384 and 0 < height <= 16384):
            raise ValueError("原始屏幕尺寸无效")
        return width, height

    def cleanup(self):
        if self.control:
            try:
                self.control.close()
            except OSError:
                pass
        if self.connection:
            try:
                self.connection.close()
            except OSError:
                pass
        if self.process:
            try:
                self.process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        if self.port:
            try:
                subprocess.run(self.command("forward", "--remove", f"tcp:{self.port}"),
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=2,
                               creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            except (OSError, subprocess.TimeoutExpired):
                pass
        # Only the unique file created by this session is removed.
        try:
            subprocess.run(self.command("shell", "rm", "-f", self.remote), capture_output=True,
                           stdin=subprocess.DEVNULL, timeout=2, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except (OSError, subprocess.TimeoutExpired):
            pass

    def close(self):
        self.stop.set()
        if self.connection:
            try:
                self.connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
        with self.condition:
            self.condition.notify_all()

    def frame(self, timeout_ms):
        deadline = time.monotonic() + timeout_ms / 1000
        with self.condition:
            while True:
                if self.stop.is_set():
                    raise RuntimeError("视频流已停止")
                if self.error:
                    raise RuntimeError(self.error)
                if self.latest and self.latest[1] >= self.minimum_sequence:
                    if time.monotonic() - self.latest[2] < 3:
                        frame, sequence, received, at = self.latest
                        break
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError("视频流未提供可用的新画面")
                self.condition.wait(min(remaining, 0.1))
        output = io.BytesIO()
        encoded_size = (frame.width, frame.height)
        if encoded_size != video_size(self.screen_size):
            # A rotation/resolution change must be measured, never stretched
            # blindly to the old calibration. A racing frame falls back to ADB.
            self.screen_size = self.read_screen_size()
            if encoded_size != video_size(self.screen_size):
                raise RuntimeError("视频尺寸与当前屏幕不一致，等待视频流更新")
        picture = frame.to_image()
        if picture.size != self.screen_size:
            picture = picture.resize(self.screen_size, Image.Resampling.BILINEAR)
        picture.save(output, format="PNG", compress_level=1)
        return {"png": base64.b64encode(output.getvalue()).decode("ascii"),
                "sequence": sequence, "capturedAt": at,
                "ageMs": round((time.monotonic() - received) * 1000),
                "width": picture.width, "height": picture.height,
                "encodedWidth": frame.width, "encodedHeight": frame.height}


def main():
    if sys.argv[1:] == ["--self-check"]:
        from smoke import run
        print(json.dumps(run()), flush=True)
        return
    if sys.argv[1:] == ["--verify-recording"]:
        from verification import run_verification
        run_verification()
        return
    parser = argparse.ArgumentParser()
    parser.add_argument("--adb", required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--server", required=True)
    parser.add_argument("--fps", type=int, required=True)
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    if not 1 <= args.fps <= 60:
        parser.error("fps must be 1..60")
    if args.verify:
        from verification import run_verification
        run_verification(args, Stream, Decoder, video_size)
        return
    stream = Stream(args)
    requests = queue.Queue()
    output = threading.Lock()

    def respond(response):
        # Touch requests answer from the reader thread, so stdout is shared.
        with output:
            trace("response_ready", requestId=response.get("requestId"), ok=response.get("ok"))
            print(json.dumps(response, ensure_ascii=False), flush=True)
            trace("response_sent", requestId=response.get("requestId"))

    def read_requests():
        for line in sys.stdin:
            try:
                request = json.loads(line)
            except ValueError:
                requests.put(line)  # Report malformed input through the main loop.
                continue
            if isinstance(request, dict) and request.get("operation") == "touch":
                # Answer immediately: a queued frame request must not delay input.
                trace("request_received", requestId=request.get("requestId"), operation="touch")
                try:
                    result = stream.touch(request)
                except Exception as error:
                    respond({"requestId": request.get("requestId"), "ok": False, "error": str(error)})
                else:
                    respond({"requestId": request.get("requestId"), "ok": True, "result": result})
                continue
            requests.put(line)
        stream.close()
        requests.put(None)

    threading.Thread(target=read_requests, daemon=True).start()
    try:
        while not stream.stop.is_set():
            try:
                line = requests.get(timeout=30)
            except queue.Empty:
                break  # No consumers: release encoder, tunnel and ADB process.
            if line is None:
                break
            request = {}
            try:
                trace("request_line", characters=len(line), text=line[:512])
                request = json.loads(line)
                trace("request_received", requestId=request.get("requestId"))
                if request.get("operation") == "invalidate":
                    with stream.condition:
                        stream.minimum_sequence = stream.sequence + 1
                    result = {}
                else:
                    result = stream.frame(min(int(request.get("timeoutMs", 3000)), 12000))
                response = {"requestId": request.get("requestId"), "ok": True, "result": result}
            except Exception as error:
                response = {"requestId": request.get("requestId"), "ok": False, "error": str(error)}
            respond(response)
    finally:
        stream.close()
        stream.thread.join(timeout=10)


if __name__ == "__main__":
    main()
