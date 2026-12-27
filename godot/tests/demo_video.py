# /// script
# requires-python = "==3.13.*" # the newest with ready-made OpenCV packages
# dependencies = ["numpy", "imageio-ffmpeg", "opencv-python-headless"]
# ///
"""Joins what demo_video.gd left in a folder to a video: demo_video.py FOLDER OUT.mp4 [camera]
camera: seen by a camera that moves around it and comes close to where the finger presses."""
import bisect
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import imageio_ffmpeg
import numpy as np

RATE = 48000
FADE_S = 0.01
START = 0.5

folder, out = Path(sys.argv[1]), sys.argv[2]
close = "camera" in sys.argv[3:]
FPS = 60 if close else 30
sound = np.fromfile(folder / "sound.f32", "<f4")
frames = [line.split() for line in (folder / "frames.txt").read_text().splitlines()]
times = [float(t) for _, t in frames]
cuts = [tuple(map(float, line.split())) for line in (folder / "cuts.txt").read_text().splitlines() if line]

starts = [START] + [to for _, to, *_ in cuts]
ends = [at for at, *_ in cuts] + [min(times[-1], len(sound) / RATE)]
for start, end in zip(starts, ends[:-1] + [len(sound) / RATE]):
    seen = [start] + [t for t in times if start <= t < end] + [end]
    gap, at = max((b - a, a) for a, b in zip(seen, seen[1:]))
    if gap > 0.5:
        sys.exit(f"{folder}: no picture for {gap:.1f} s at {at:.1f} s")
fades = [FADE_S] + [fade[0] if fade else FADE_S for _, _, *fade in cuts]
audio, pictures, length = np.zeros(0, "f4"), [], 0.0
pieces = []
for start, end, fade in zip(starts, ends, fades):
    a, b = round(start * RATE), round(end * RATE)
    piece = sound[a:b].copy()
    if len(audio):
        n = round(fade * RATE)
        up = np.linspace(0, 1, n, dtype="f4")
        before = round(ends[starts.index(start) - 1] * RATE)
        piece[:n] = piece[:n] * (up if fade == FADE_S else 1) + sound[before:before + n] * (1 - up)
    audio = np.concatenate([audio, piece])
    while len(pictures) / FPS < length + end - start:
        at = start + len(pictures) / FPS - length
        pictures.append(frames[max(0, bisect.bisect_right(times, at) - 1)][0])
    pieces.append((start, end, length))
    length += end - start

audio[-RATE:] *= np.linspace(1, 0, RATE, dtype="f4")
# 5 dB above full scale; the limiter catches the few peaks up there.
audio *= 10 ** (5 / 20) / np.abs(audio).max()
np.repeat(audio, 2).astype("<f4").tofile(folder / "cut.f32")

render = None
if close:
    from demo_camera import Camera
    touches = [tuple(map(float, line.split())) for line in (folder / "touches.txt").read_text().splitlines()]
    seen = [(at - start + shift, x, y) for start, end, shift in pieces for at, x, y in touches if start <= at < end]
    render = Camera(seen, length).render

ffmpeg = subprocess.Popen([
    imageio_ffmpeg.get_ffmpeg_exe(), "-v", "error", "-y",
    *(["-f", "rawvideo", "-pix_fmt", "bgr24", "-s", "1080x1920"] if close else ["-f", "image2pipe", "-c:v", "mjpeg"]),
    "-framerate", str(FPS), "-i", "-",
    "-f", "f32le", "-ar", str(RATE), "-ac", "2", "-i", str(folder / "cut.f32"),
    "-af", "alimiter=limit=0.89:level=false",
    "-vf", "scale=1080:1920:flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p",
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
    "-c:v", "libx264", "-crf", "18", "-preset", "slow", "-c:a", "aac", "-b:a", "256k",
    "-movflags", "+faststart", out], stdin=subprocess.PIPE)


def shown(i):
    jpg = (folder / pictures[i]).read_bytes()
    return render(jpg, i / FPS) if render else jpg


with ThreadPoolExecutor(6) as pool:
    # Not all at once: the finished pictures would not fit into memory.
    for i in range(0, len(pictures), 60):
        for picture in pool.map(shown, range(i, min(i + 60, len(pictures)))):
            ffmpeg.stdin.write(picture)
ffmpeg.stdin.close()
sys.exit(ffmpeg.wait())
