"""Small, original WebM test patterns. No recordings or network codecs."""
from __future__ import annotations

from fractions import Fraction
import io
import math
import re
import struct

from .package import check

VIDEO = {"vp8": "libvpx", "vp9": "libvpx-vp9"}
WIDTH, HEIGHT, FPS, SECONDS = 192, 112, 20, 4
HZ, SAMPLE_RATE, SAMPLES = 1200, 48000, 960


def pattern(av, index):
    frame = av.VideoFrame(WIDTH, HEIGHT, "yuv420p")
    # Wide red and blue fields switch at two seconds. A moving white bar
    # across the bottom distinguishes frames within each field.
    color = (81, 90, 240) if index < FPS * 2 else (41, 240, 110)
    for plane, value, white in zip(frame.planes, color, (235, 128, 128)):
        stripe = plane.width // 8
        start = index * plane.width // FPS % (plane.width - stripe)
        row = bytes([value]) * plane.line_size
        bar = row[:start] + bytes([white]) * stripe + row[start+stripe:]
        plane.update(row * (plane.height * 3 // 4) + bar * (plane.height // 4))
    frame.pts, frame.time_base = index, Fraction(1, FPS)
    return frame


def webm(codec):
    """Build VP8/VP9 with a low-level, fixed-frequency Opus calibration tone."""
    import av
    check(codec in VIDEO, "Undeclared video codec")
    stream = io.BytesIO()
    signal = struct.pack("<" + "h" * SAMPLES, *(
        round(2100 * math.sin(2 * math.pi * HZ * i / SAMPLE_RATE)) for i in range(SAMPLES)))
    with av.open(stream, mode="w", format="webm") as output:
        video = output.add_stream(VIDEO[codec], rate=FPS)
        video.width, video.height, video.pix_fmt = WIDTH, HEIGHT, "yuv420p"
        video.options = {"deadline": "realtime", "cpu-used": "5"}
        video.gop_size = FPS
        video.thread_count = 1
        audio = output.add_stream("libopus", rate=SAMPLE_RATE)
        audio.layout, audio.bit_rate = "mono", 48000
        audio.format = "s16"
        for tick in range(SECONDS * 100):
            if tick % (100 // FPS) == 0:
                output.mux(video.encode(pattern(av, tick * FPS // 100)))
            if tick % 2 == 0:
                frame = av.AudioFrame(format="s16", layout="mono", samples=SAMPLES)
                frame.sample_rate, frame.time_base = SAMPLE_RATE, Fraction(1, SAMPLE_RATE)
                frame.pts = tick * SAMPLE_RATE // 100
                frame.planes[0].update(signal)
                output.mux(audio.encode(frame))
        output.mux(video.encode())
        output.mux(audio.encode())
    raw = stream.getvalue()
    check(1024 < len(raw) <= 512 * 1024 and raw.startswith(b"\x1aE\xdf\xa3"),
          "The generated clip is not a bounded WebM stream")
    return raw


def select_range(size, header):
    if header is None:
        return 200, 0, size
    partial = re.fullmatch(r"bytes=([0-9]{0,12})-([0-9]{0,12})", header)
    if not partial or not any(partial.groups()):
        return 416, 0, 0
    first, last = partial.groups()
    if not first:
        start, end = max(0, size - int(last)), size
    else:
        start, end = int(first), min(size, int(last) + 1) if last else size
    return (206, start, end) if start < end else (416, 0, 0)


def clip_route(data):
    async def serve(request, route):
        from aiohttp import web
        check(request.method == "GET" and request.secure and route == "direct" and not request.query_string,
              "Unexpected media resource request")
        size = len(data)
        status, start, end = select_range(size, request.headers.get("Range"))
        headers = {"Accept-Ranges": "bytes", "Cache-Control": "no-store"}
        if status == 206:
            headers["Content-Range"] = f"bytes {start}-{end-1}/{size}"
        elif status == 416:
            headers["Content-Range"] = f"bytes */{size}"
        return web.Response(status=status, headers=headers, body=data[start:end], content_type="video/webm")
    return serve
