"""The camera of demo_video.py: the app as a card in space, seen at an angle, close where the finger presses."""
import cv2
import numpy as np

W, H = 1080, 1920
# The card is 2 high and this far away; at DISTANCE it fills FULL of the picture's height.
DISTANCE, FULL = 5.0, 0.80
# How long before a touch the camera is there, how long it stays, and how long each way takes.
AHEAD_S, STAY_S, WAY_S = 0.15, 1.1, 1.3
ZOOM = 1.55
CORNER = 0.045


def smooth(x):
    x = min(max(x, 0.0), 1.0)
    return x * x * x * (x * (6 * x - 15) + 10)


class Camera:
    def __init__(self, touches, length):
        self.length = length
        self.shots = []
        for at, x, y in touches:
            last = self.shots[-1] if self.shots else None
            # Too near the last one for the way out and back in: from one to the other.
            linked = last is not None and at - AHEAD_S - last[1] < 2 * WAY_S
            self.shots.append((at - AHEAD_S, at + STAY_S, x, y, linked))
        self.card = None

    def at(self, t):
        """Where the camera looks (parts of the card), its zoom and its angles, in degrees."""
        x, y, near = 0.5, 0.5, 0.0
        for i, (come, go, tx, ty, linked) in enumerate(self.shots):
            way = min(WAY_S, max(0.3, come - self.shots[i - 1][1])) if linked else WAY_S
            into = smooth((t - come + way) / way)
            x, y, near = x + (tx - x) * into, y + (ty - y) * into, near + (1 - near) * into
            following = i + 1 < len(self.shots) and self.shots[i + 1][4]
            if not following:
                out = smooth((t - go) / WAY_S)
                x, y, near = x + (0.5 - x) * out, y + (0.5 - y) * out, near * (1 - out)
        # Straight in the end; until then it sways slowly from side to side.
        tilt = 1 - smooth((t - self.length + 2.6) / 1.8)
        sway = np.sin(2 * np.pi * t / 13.0 + 0.9)
        yaw = tilt * (30 * sway + 5 * near * np.sign(0.5 - x))
        pitch = tilt * (14 + 4 * near)
        roll = tilt * -8 * sway
        # Not all the way to the finger: the rest of the app stays in the picture.
        return 0.5 + (x - 0.5) * 0.55, 0.5 + (y - 0.5) * 0.65, 1 + (ZOOM - 1) * near, yaw, pitch, roll

    def corners(self, t, w, h):
        x, y, zoom, yaw, pitch, roll = self.at(t)
        a, b, c = np.radians([yaw, pitch, roll])
        ry = np.array([[np.cos(a), 0, np.sin(a)], [0, 1, 0], [-np.sin(a), 0, np.cos(a)]])
        rx = np.array([[1, 0, 0], [0, np.cos(b), -np.sin(b)], [0, np.sin(b), np.cos(b)]])
        rz = np.array([[np.cos(c), -np.sin(c), 0], [np.sin(c), np.cos(c), 0], [0, 0, 1]])
        flat = np.array([[0, 0], [1, 0], [1, 1], [0, 1]]) - (x, y)
        points = np.column_stack([flat * (2 * w / h, 2), np.zeros(4)]) @ (rz @ rx @ ry).T
        scale = FULL * H / 2 * zoom * DISTANCE / (DISTANCE + points[:, 2])
        return (points[:, :2] * scale[:, None] + (W / 2, H / 2)).astype("f4")

    def shape(self, w, h):
        """The card's rounded outline, and a thin bright edge."""
        r = round(CORNER * h)
        mask = np.zeros((h, w), "u1")
        cv2.rectangle(mask, (r, 0), (w - r, h), 255, -1)
        cv2.rectangle(mask, (0, r), (w, h - r), 255, -1)
        for cx, cy in ((r, r), (w - r - 1, r), (r, h - r - 1), (w - r - 1, h - r - 1)):
            cv2.circle(mask, (cx, cy), r, 255, -1, cv2.LINE_AA)
        inner = cv2.erode(mask, np.ones((7, 7), "u1"), borderType=cv2.BORDER_CONSTANT, borderValue=0)
        return mask, cv2.GaussianBlur(mask - inner, (0, 0), 1.0).astype("f4")[..., None] / 255 * 0.35

    def render(self, jpg, t):
        card = cv2.imdecode(np.frombuffer(jpg, "u1"), cv2.IMREAD_COLOR)
        h, w = card.shape[:2]
        if self.card is None:
            self.card = self.shape(w, h)
        mask, edge = self.card
        corners = self.corners(t, w, h)

        # Behind it, its own colours, dark and out of focus.
        small = cv2.GaussianBlur(cv2.resize(card, (W // 12, H // 12), interpolation=cv2.INTER_AREA), (0, 0), 9)
        back = cv2.resize(small, (W, H), interpolation=cv2.INTER_CUBIC).astype("f4") * 0.45

        flat = np.array([[0, 0], [w, 0], [w, h], [0, h]], "f4")
        shadow = cv2.getPerspectiveTransform(flat, (corners + np.float32([0, 60])) / 8)
        dark = cv2.GaussianBlur(cv2.warpPerspective(mask, shadow, (W // 8, H // 8)), (0, 0), 6)
        back *= 1 - 0.7 * cv2.resize(dark, (W, H), interpolation=cv2.INTER_CUBIC).astype("f4")[..., None] / 255

        front = (card * (1 - edge) + 255 * edge).astype("u1")
        shrink = np.linalg.norm(corners[3] - corners[0]) / h
        if shrink < 0.95:
            front = cv2.GaussianBlur(front, (0, 0), 0.45 * np.sqrt(1 / shrink**2 - 1))
        to = cv2.getPerspectiveTransform(flat, corners)
        front = cv2.warpPerspective(front, to, (W, H), flags=cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
        alpha = cv2.warpPerspective(mask, to, (W, H), flags=cv2.INTER_AREA).astype("f4")[..., None] / 255
        return np.clip(front * alpha + back * (1 - alpha), 0, 255).astype("u1").tobytes()
