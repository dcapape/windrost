"""Dibuja los fondos de pantalla de windrost, que son propios. Necesita numpy y Pillow.

    python recursos/fondos/generar.py
"""

from pathlib import Path

import numpy as np
from PIL import Image

WIDTH, HEIGHT = 1920, 1080
FOLDER = Path(__file__).parent
Y, X = np.mgrid[0:HEIGHT, 0:WIDTH].astype(np.float64)
U, V = X / WIDTH, Y / HEIGHT


def rgb(text):
    return np.array([int(text[at : at + 2], 16) for at in (0, 2, 4)], dtype=np.float64)


def mix(under, over, amount):
    amount = np.clip(amount, 0, 1)[..., None]
    return under * (1 - amount) + over * amount


def gradient(at, *stops):
    """`stops` son parejas de posición y color."""
    places = [place for place, _ in stops]
    colors = np.array([rgb(color) for _, color in stops])
    at = np.clip(at, 0, 1)
    return np.stack([np.interp(at, places, colors[:, part]) for part in range(3)], -1)


def smooth(at):
    at = np.clip(at, 0, 1)
    return at * at * (3 - 2 * at)


def save(name, picture):
    # Un poco de ruido, para que los degradados no tengan escalones.
    noise = np.random.default_rng(7).normal(0, 0.9, (HEIGHT, WIDTH, 1))
    picture = np.clip(picture + noise, 0, 255).astype(np.uint8)
    Image.fromarray(picture).save(FOLDER / f"{name}.jpg", quality=88, optimize=True)


def waves(name, sky, colors, glow):
    picture = gradient(V, *sky)
    away = np.hypot((U - 0.72) * 16 / 9, V - 0.3)
    picture = mix(picture, rgb(glow), 0.75 * np.exp(-((away / 0.32) ** 2)))
    for at, color in enumerate(colors):
        level = 0.50 + 0.095 * at
        height = 0.055 * np.sin(U * (5.2 - 0.5 * at) + 1.7 * at)
        height = level + height + 0.022 * np.sin(U * (11 + 2 * at) + 2.6 * at)
        inside = smooth((V - height) * HEIGHT / 2 + 0.5)
        # Más claro en la cresta que en el fondo.
        light = np.exp(-np.clip(V - height, 0, None) / 0.11)
        body = mix(np.broadcast_to(rgb(color), picture.shape), rgb(glow), 0.28 * light)
        picture = mix(picture, body, inside)
    save(name, picture)


def aurora():
    picture = gradient(V, (0, "050b1f"), (0.6, "0c2340"), (1, "123a4d"))
    for at, (color, strength) in enumerate([("2ee6a8", 0.62), ("36b7ff", 0.5), ("9b6bff", 0.42)]):
        line = 0.60 - 0.12 * at + 0.09 * np.sin(U * (4.1 + at) + 1.3 * at)
        line = line + 0.03 * np.sin(U * (13 + 3 * at) + at)
        above = line - V
        curtain = np.where(above > 0, np.exp(-above / 0.24), np.exp(above / 0.018))
        folds = 0.72 + 0.28 * np.sin(U * (70 + 23 * at) + 5 * np.sin(U * 9 + at))
        picture = mix(picture, rgb(color), strength * curtain * folds)
    stars = np.random.default_rng(3)
    for x, y, light in zip(
        stars.integers(2, WIDTH - 2, 420), stars.integers(2, 620, 420), stars.random(420)
    ):
        picture[y, x] = np.maximum(picture[y, x], 90 + 165 * light**2)
    ridge = 0.84 + 0.035 * np.sin(U * 7 + 0.6) + 0.02 * np.sin(U * 17 + 2)
    ridge = ridge + 0.006 * np.sin(U * 61)
    save("Aurora", mix(picture, rgb("04101a"), smooth((V - ridge) * HEIGHT / 2 + 0.5)))


def flower():
    picture = gradient((U + V) / 2, (0, "f7e9dc"), (0.55, "f3d3c4"), (1, "e7b7b0"))
    colors = ["e98f7a", "d9657a", "9d5fa6", "5b67b9", "3f97b5", "f0b469"]
    turn = np.arctan2(V - 1.06, (U - 0.5) * 16 / 9)
    away = np.hypot((U - 0.5) * 16 / 9, V - 1.06)
    for at, color in enumerate(colors):
        middle = -np.pi + (at + 0.5) * np.pi / len(colors)
        side = np.abs(np.angle(np.exp(1j * (turn - middle))))
        edge = 0.86 * np.cos(np.clip(side / 0.42, 0, 1) * np.pi / 2) ** 0.6
        inside = smooth((edge - away) * HEIGHT / 2.5 + 0.5)
        light = np.clip(away / np.maximum(edge, 0.01), 0, 1)
        body = mix(np.broadcast_to(rgb(color), picture.shape), rgb("fff4ea"), 0.45 * light**2)
        picture = mix(picture, body, 0.86 * inside)
    save("Flor", picture)


waves(
    "Mareas",
    [(0, "0b2a55"), (0.45, "2f6fb0"), (1, "8fc7e8")],
    ["2a78b8", "1f629f", "184f86", "123d6b", "0c2c50"],
    "dff3ff",
)
waves(
    "Dunas",
    [(0, "3a2a56"), (0.4, "c5607a"), (0.62, "f3a66f"), (1, "f8cf97")],
    ["d9825f", "bd6350", "994a4b", "733643", "4c2538"],
    "ffe6b5",
)
aurora()
flower()
