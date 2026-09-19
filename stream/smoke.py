"""Device-free transport/decode checks, also included in the frozen helper."""
import base64
import io
import json
from fractions import Fraction
import socket
import struct
import subprocess
import threading
import time
from types import SimpleNamespace
from unittest.mock import patch

import av
from PIL import Image

from worker import Decoder, Stream, read_exact, touch_message, video_size


def run():
    assert video_size((1080, 2340)) == (1080, 2336)
    assert video_size((2340, 1080)) == (2336, 1080)
    assert video_size((1080, 2400)) == (1080, 2400)
    encoder = av.CodecContext.create("libx264", "w")
    encoder.width = 64
    encoder.height = 64
    encoder.pix_fmt = "yuv420p"
    encoder.time_base = Fraction(1, 10)
    encoder.options = {"preset": "ultrafast", "tune": "zerolatency", "crf": "0"}
    packets = []
    for i, color in enumerate(["red", "blue"]):
        frame = av.VideoFrame.from_image(Image.new("RGB", (64, 64), color))
        frame.pts = i
        packets.extend(bytes(packet) for packet in encoder.encode(frame))
    packets.extend(bytes(packet) for packet in encoder.encode(None))
    assert len(packets) == 2
    decoder = Decoder()
    # Model scrcpy's separate codec configuration followed by the first picture.
    import re
    units = list(re.finditer(b"\x00\x00(?:\x00)?\x01", packets[0]))
    first_picture = next(m.start() for m in units if packets[0][m.end()] & 31 == 5)
    assert decoder.decode(1 << 63, packets[0][:first_picture]) == []
    decoded = decoder.decode(1 << 62, packets[0][first_picture:])
    assert decoded[0].width == 64

    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    port = listener.getsockname()[1]
    advance = threading.Event()
    close = threading.Event()
    def send_video():
        connection, _ = listener.accept()
        with connection:
            data = b"\0" + struct.pack(">III", 0x68323634, 64, 64)
            # Fragment protocol headers to exercise exact-length socket reads.
            for byte in data:
                connection.sendall(bytes([byte]))
            connection.sendall(struct.pack(">QI", 1 << 62, len(packets[0])) + packets[0])
            advance.wait(3)
            connection.sendall(struct.pack(">QI", 100000, len(packets[1])) + packets[1])
            close.wait(3)
    sender = threading.Thread(target=send_video, daemon=True)
    sender.start()
    commands = []
    screenshot = io.BytesIO()
    Image.new("RGB", (64, 70), "red").save(screenshot, format="PNG")
    def fake_run(args, **kwargs):
        commands.append(args)
        if "screencap" in args:
            return SimpleNamespace(returncode=0, stderr=b"", stdout=screenshot.getvalue())
        return SimpleNamespace(returncode=0, stderr=b"", stdout=str(port).encode() if "tcp:0" in args else b"")
    process = SimpleNamespace(stdout=io.BytesIO(), poll=lambda: None, wait=lambda **kw: 0, kill=lambda: None)
    with patch.object(subprocess, "run", fake_run), patch.object(subprocess, "Popen", return_value=process):
        stream = Stream(SimpleNamespace(adb="mock-adb", serial="mock-device", server="mock-server", fps=10))
        try:
            red = stream.frame(2000)
            assert (red["width"], red["height"]) == (64, 70)
            assert Image.open(io.BytesIO(base64.b64decode(red["png"]))).size == (64, 70)
            red_pixel = Image.open(io.BytesIO(base64.b64decode(red["png"]))).getpixel((20, 20))
            assert red_pixel[0] > 200 and red_pixel[2] < 30
            with stream.condition:
                stream.minimum_sequence = stream.sequence + 1
            advance.set()
            blue = stream.frame(2000)
            blue_pixel = Image.open(io.BytesIO(base64.b64decode(blue["png"]))).getpixel((20, 20))
            assert blue["sequence"] > red["sequence"] and blue_pixel[2] > 200
            assert sum("screencap" in command for command in commands) == 1
            # A new orientation uses its measured dimensions, not the old size.
            stream.screen_size = (1080, 2340)
            with patch.object(stream, "read_screen_size", return_value=(70, 64)):
                rotated = stream.frame(2000)
            assert (rotated["width"], rotated["height"]) == (70, 64)
            stream.screen_size = (1080, 2340)
            with patch.object(stream, "read_screen_size", return_value=(1080, 2400)):
                try:
                    stream.frame(2000)
                    raise AssertionError("Mismatched video dimensions accepted")
                except RuntimeError:
                    pass
            with stream.condition:
                stream.latest = (*stream.latest[:2], time.monotonic() - 10, stream.latest[3])
            try:
                stream.frame(20)
                raise AssertionError("Stale frame was accepted")
            except TimeoutError:
                pass
            close.set()
            stream.thread.join(2)
            try:
                stream.frame(20)
                raise AssertionError("Disconnected stream was accepted")
            except (RuntimeError, TimeoutError):
                pass
        finally:
            stream.close()
            advance.set()
            close.set()
            sender.join(2)
            stream.thread.join(3)
            listener.close()
    assert any("--remove" in command for command in commands), "ADB tunnel was not removed"
    # Touch injection: the helper must answer with encoder-space coordinates,
    # reject a stale preview size, and only then fence the next frame.
    class Recording:
        def __init__(self):
            self.sent = []

        def sendall(self, payload):
            self.sent.append(payload)

    recorded = Recording()
    fake = SimpleNamespace(control=recorded, screen_size=(1080, 2340), sequence=7, condition=threading.Condition(),
                           server_log=[], stop=threading.Event(), process=None)
    down = Stream.touch(fake, {"action": "down", "x": 540, "y": 1170, "width": 1080, "height": 2340})
    assert (down["width"], down["height"]) == (1080, 2336), down
    assert (down["x"], down["y"]) == (540, 1168), down
    up = Stream.touch(fake, {"action": "up", "x": 540, "y": 1170, "width": 1080, "height": 2340})
    assert (up["x"], up["y"]) == (540, 1168), up
    assert len(recorded.sent) == 2 and all(len(payload) == 32 for payload in recorded.sent)
    assert recorded.sent[0][0] == 2 and recorded.sent[0][1] == 0 and recorded.sent[1][1] == 1
    assert struct.unpack(">q", recorded.sent[0][2:10])[0] == -2, "pressure/pointer layout drifted"
    assert fake.minimum_sequence == 8, "gesture did not fence the next frame"
    try:
        Stream.touch(fake, {"action": "down", "x": 1, "y": 1, "width": 720, "height": 1280})
        raise AssertionError("Stale preview size was accepted")
    except ValueError:
        pass
    try:
        Stream.touch(fake, {"action": "wiggle", "x": 1, "y": 1, "width": 1080, "height": 2340})
        raise AssertionError("Unknown touch action was accepted")
    except ValueError:
        pass
    # Legal but imprecise coordinates must clamp, never wrap around the screen.
    edge = Stream.touch(fake, {"action": "move", "x": -50, "y": 99999, "width": 1080, "height": 2340})
    assert (edge["x"], edge["y"]) == (0, 2335), edge
    assert fake.minimum_sequence == 8, "a move must not fence the next frame"
    assert touch_message(2, 1, 2, (64, 64), 1.0) == struct.pack(">BBqiiHHHii", 2, 2, -2, 1, 2, 64, 64, 65535, 0, 0)

    left, right = socket.socketpair()
    right.sendall(b"x")
    right.close()
    try:
        read_exact(left, 2)
        raise AssertionError("Truncated packet accepted")
    except EOFError:
        pass
    finally:
        left.close()
    return {"ok": True, "checks": ["fragmented handshake", "H264 config/decode", "PNG pixels",
            "latest frame", "post-action sequence", "stale frame rejection", "disconnect", "tunnel cleanup", "truncated read",
            "screen alignment", "rotation dimensions", "resolution mismatch rejection", "single startup capture",
            "touch encoding", "touch coordinate conversion", "touch clamping", "preview size staleness",
            "gesture frame fence"]}


if __name__ == "__main__":
    print(json.dumps(run()))
