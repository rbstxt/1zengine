#!/usr/bin/env python3
# サンプル作品の .1z を書く。標準ライブラリだけ。
# 文字の輪郭は Geist Black（SIL Open Font License 1.1）から取って、ここに埋め込んである。
# 書体ファイル自体は同梱しない。

import io
import json
import math
import re
import sys
import zipfile
from pathlib import Path

# 帯の中心線。端点は (x-150, 240) と (x+150, -240)、太さ 52。
# 進む向き（+x 側）の法線を lead とし、最後の濃紺の帯の後ろ縁に赤の覆いを合わせる。
BAND_WIDTH = 52.0
_BAND_DX = 300.0
_BAND_DY = -480.0
_BAND_LEN = math.hypot(_BAND_DX, _BAND_DY)
_BAND_ALONG = (_BAND_DX / _BAND_LEN, _BAND_DY / _BAND_LEN)
_BAND_LEAD = (-_BAND_DY / _BAND_LEN, _BAND_DX / _BAND_LEN)
_WIPE_WIDTH = 4000.0
_WIPE_HALF = 2800.0
# 半帯ぶん戻した位置から、帯が赤を 6px かぶせる。後ろにはみ出すと赤線が残る。
_WIPE_SHIFT = _WIPE_WIDTH / 2.0 - BAND_WIDTH / 2.0 + 6.0
WIPE_OX = _WIPE_SHIFT * _BAND_LEAD[0]
WIPE_OY = _WIPE_SHIFT * _BAND_LEAD[1]
WIPE_AX = _WIPE_HALF * _BAND_ALONG[0]
WIPE_AY = _WIPE_HALF * _BAND_ALONG[1]

# 色は5つ。HSVA は h が 0..100 で1周、s と v は 0..100、a は 0 が不透明。
NAVY = (66.67, 53.49, 16.86)
RED = (0.0, 70.2, 100.0)
BLUE = (59.68, 70.2, 100.0)
YELLOW = (12.48, 100.0, 100.0)
WHITE = (0.0, 0.0, 100.0)

# font units。ascender 側に i の点、descender 側に g が入る共通の箱。
BOX_TOP = 760.0
BOX_BOTTOM = -180.0

# Geist Black の advance と輪郭。SVG の H/V を含むので、書き出す前に L へ直す。
GLYPH = {
    " ": {"adv": 214, "d": ""},
    "1": {"adv": 492, "d": "M194 0V428H36V564H98Q170 564 202.0 596.0Q234 628 234 710H390V0Z"},
    "z": {"adv": 613, "d": "M49 0V140L318 403H63V540H557V400L280 137H564V0Z"},
    "e": {"adv": 635, "d": "M321 -12Q234 -12 169.0 23.0Q104 58 68.0 121.5Q32 185 32 270Q32 355 68.0 418.0Q104 481 169.0 516.5Q234 552 321 552Q408 552 471.5 515.5Q535 479 569.0 412.0Q603 345 603 254V220H232Q234 171 259.5 147.5Q285 124 325 124Q354 124 374.5 135.0Q395 146 404 174L596 164Q574 77 500.0 32.5Q426 -12 321 -12ZM232 324H409Q408 371 384.0 395.5Q360 420 321 420Q284 420 259.5 394.0Q235 368 232 324Z"},
    "n": {"adv": 631, "d": "M56 0V540H230L234 457Q256 509 297.0 530.5Q338 552 390 552Q474 552 524.5 499.0Q575 446 575 347V0H381V280Q381 339 369.5 371.0Q358 403 319 403Q282 403 266.0 371.0Q250 339 250 280V0Z"},
    "g": {"adv": 660, "d": "M323 -162Q233 -162 177.5 -143.0Q122 -124 92.0 -90.5Q62 -57 49 -14L247 0Q253 -19 269.5 -29.5Q286 -40 323 -40Q364 -40 386.0 -17.0Q408 6 408 60V99Q389 65 347.0 44.0Q305 23 253 23Q188 23 138.0 55.0Q88 87 60.0 146.0Q32 205 32 286Q32 364 60.0 424.0Q88 484 138.0 518.0Q188 552 253 552Q314 552 352.0 526.0Q390 500 412 458V540H604V64Q604 -14 567.5 -64.0Q531 -114 467.5 -138.0Q404 -162 323 -162ZM322 154Q363 154 386.5 189.0Q410 224 410 288Q410 351 386.5 386.5Q363 422 322 422Q279 422 255.0 385.0Q231 348 231 288Q231 227 256.0 190.5Q281 154 322 154Z"},
    "i": {"adv": 306, "d": "M56 0V540H250V0ZM53 594V730H253V594Z"},
    "v": {"adv": 657, "d": "M218 0 20 540H220L329 194L437 540H637L438 0Z"},
    ".": {"adv": 260, "d": "M32 0V180H228V0Z"},
    "0": {"adv": 713, "d": "M357 -16Q259 -16 187.5 28.5Q116 73 78.0 156.0Q40 239 40 354Q40 469 78.5 552.5Q117 636 188.0 681.0Q259 726 357 726Q455 726 525.5 681.0Q596 636 634.5 552.5Q673 469 673 354Q673 240 635.0 157.0Q597 74 526.0 29.0Q455 -16 357 -16ZM357 141Q413 141 442.5 193.0Q472 245 472 354Q472 569 357 569Q241 569 241 354Q241 245 270.5 193.0Q300 141 357 141Z"},
    "B": {"adv": 718, "d": "M62 0V710H360Q496 710 570.5 663.5Q645 617 645 516Q645 386 498 368V366Q587 357 631.0 313.5Q675 270 675 196Q675 96 601.0 48.0Q527 0 390 0ZM258 425H352Q394 425 421.5 441.5Q449 458 449 492Q449 528 422.0 544.0Q395 560 352 560H258ZM258 150H377Q420 150 449.5 167.5Q479 185 479 223Q479 261 450.0 279.0Q421 297 377 297H258Z"},
    "E": {"adv": 634, "d": "M62 0V710H588V553H258V434H576V278H258V157H596V0Z"},
    "T": {"adv": 631, "d": "M217 0V553H10V710H621V553H414V0Z"},
    "A": {"adv": 771, "d": "M18 0 274 710H497L753 0H553L513 117H257L217 0ZM309 269H462L386 494Z"},
}

PARAMS = {
    "easing": ["kind", "start", "length", "from", "to", "offset", "power", "speed"],
    "batch_easing": [
        "count", "kind", "start", "length", "from", "to", "offset", "offset_step",
        "power", "speed", "order", "offset_power",
    ],
    "hsva_queue": [
        "x", "y", "direction", "size", "costume", "no_camera", "no_hue", "h", "s", "v", "a",
    ],
    "line": [
        "x1", "y1", "x2", "y2", "width", "h", "s", "v", "a", "weighted", "shadow", "no_camera",
    ],
    "arc": [
        "x", "y", "start_angle", "end_angle", "inner", "outer", "h", "s", "v", "a", "no_camera",
    ],
    "shape": [
        "shape", "x", "y", "inner", "outer", "direction", "h", "s", "v", "a", "no_camera",
    ],
    "shockwave": [
        "shape", "start", "length", "x", "y", "direction", "size", "grid", "h", "s", "v", "a",
        "no_shadow", "stroke_width", "stroke_h", "stroke_s", "stroke_v", "stroke_a", "no_camera",
    ],
}

_TOKENS = re.compile(r"[A-Za-z]|[-+]?(?:\d*\.\d+|\d+)(?:[eE][-+]?\d+)?")


def _fmt(value):
    return f"{value:.4f}".rstrip("0").rstrip(".")


def _svg_num(value):
    return f"{value:.6f}".rstrip("0").rstrip(".")


def normalize_path(d):
    """H/V と、M のあとに続く座標を、明示的な L にする。"""
    toks = _TOKENS.findall(d)
    i = 0
    cx = cy = 0.0
    cmd = None
    out = []

    def take():
        nonlocal i
        value = float(toks[i])
        i += 1
        return value

    while i < len(toks):
        if toks[i].isalpha():
            cmd = toks[i]
            i += 1
            if cmd == "Z":
                out.append("Z")
            continue
        if cmd == "M":
            cx, cy = take(), take()
            out.append(f"M{_fmt(cx)} {_fmt(cy)}")
            cmd = "L"
        elif cmd == "L":
            cx, cy = take(), take()
            out.append(f"L{_fmt(cx)} {_fmt(cy)}")
        elif cmd == "H":
            cx = take()
            out.append(f"L{_fmt(cx)} {_fmt(cy)}")
        elif cmd == "V":
            cy = take()
            out.append(f"L{_fmt(cx)} {_fmt(cy)}")
        elif cmd == "Q":
            x1, y1 = take(), take()
            cx, cy = take(), take()
            out.append(f"Q{_fmt(x1)} {_fmt(y1)} {_fmt(cx)} {_fmt(cy)}")
        else:
            raise SystemExit(f"未対応のパス命令: {cmd}")
    return "".join(out)


def layout(text, width):
    advances = [GLYPH[ch]["adv"] for ch in text]
    scale = width / sum(advances)
    height = (BOX_TOP - BOX_BOTTOM) * scale
    baseline = BOX_TOP * scale
    centers = []
    cursor = -width / 2
    glyphs = []
    for ch, adv in zip(text, advances):
        glyph_width = adv * scale
        centers.append(cursor + glyph_width / 2)
        glyphs.append((ch, adv))
        cursor += glyph_width
    return {
        "scale": scale,
        "width": width,
        "height": height,
        "baseline": baseline,
        "centers": centers,
        "glyphs": glyphs,
    }


def svg_for(text, width):
    info = layout(text, width)
    paths = []
    x = 0.0
    for ch, adv in info["glyphs"]:
        d = GLYPH[ch]["d"]
        if d:
            paths.append(
                f'<path transform="translate({_svg_num(x)} 0)" fill="#ffffff" d="{normalize_path(d)}"/>'
            )
        x += adv
    scale = info["scale"]
    baseline = info["baseline"]
    w = info["width"]
    h = info["height"]
    body = "".join(paths)
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{_svg_num(w)}" height="{_svg_num(h)}" '
        f'viewBox="0 0 {_svg_num(w)} {_svg_num(h)}">'
        f'<g transform="translate(0 {_svg_num(baseline)}) scale({_svg_num(scale)} {_svg_num(-scale)})">'
        f"{body}</g></svg>"
    )
    return svg, w, h, info["centers"]


class ProjectBuilder:
    def __init__(self):
        self._id = 0

    def block(self, op, **fields):
        self._id += 1
        block = {"id": self._id, "op": op}
        block.update(fields)
        return block

    def builtin(self, builtin_name, outputs=None, **args):
        order = PARAMS[builtin_name]
        missing = [name for name in order if name not in args]
        extra = [name for name in args if name not in order]
        if missing or extra:
            raise SystemExit(f"{builtin_name} 引数 missing={missing} extra={extra}")
        encoded = []
        for name in order:
            encoded.append(self.lit(args[name]))
        fields = {"builtin": builtin_name, "args": encoded}
        if outputs:
            fields["outputs"] = [
                {"to": {"var": name}, "how": "set"} for name in outputs
            ]
        return self.block("builtin", **fields)

    def lit(self, value):
        if isinstance(value, dict):
            return value
        if isinstance(value, bool):
            return {"op": "bool", "value": value}
        if isinstance(value, (int, float)):
            return {"op": "num", "value": float(value)}
        if isinstance(value, str):
            return {"op": "text", "value": value}
        raise SystemExit(f"式にできない値: {value!r}")

    def num(self, value):
        return self.lit(value)

    def read(self, name, index=None):
        place = {"var": name}
        if index is not None:
            place["index"] = self.lit(index)
        return {"op": "read", "place": place}

    def clock(self):
        return {"op": "clock", "clock": "beat"}

    def op(self, kind, a, b):
        return {"op": "binary", "kind": kind, "a": self.lit(a), "b": self.lit(b)}

    def add(self, a, b):
        return self.op("add", a, b)

    def sub(self, a, b):
        return self.op("sub", a, b)

    def mul(self, a, b):
        return self.op("mul", a, b)

    def mod(self, a, b):
        return self.op("mod", a, b)

    def lt(self, a, b):
        return self.op("lt", a, b)

    def gt(self, a, b):
        return self.op("gt", a, b)

    def eq(self, a, b):
        return self.op("eq", a, b)

    def land(self, a, b):
        return self.op("and", a, b)

    def lor(self, a, b):
        return self.op("or", a, b)

    def neg(self, a):
        return {"op": "not", "a": a}

    def ge(self, a, b):
        return self.neg(self.lt(a, b))

    def math(self, kind, a):
        return {"op": "math", "kind": kind, "a": self.lit(a)}

    def assign(self, name, value, how="set"):
        return self.block(
            "assign",
            to={"var": name},
            how=how,
            value=self.lit(value),
        )

    def repeat(self, times, body):
        return self.block("repeat", times=self.lit(times), body=body)

    def when(self, cond, then, otherwise=None):
        fields = {"cond": cond, "then": then}
        if otherwise:
            fields["else"] = otherwise
        return self.block("if", **fields)

    def call(self, name):
        return self.block("call", function=name, args=[])

    def easing(self, var, kind, start, length, frm, to, power, speed=1):
        return self.builtin(
            "easing",
            [var],
            kind=kind,
            start=start,
            length=length,
            **{"from": frm},
            to=to,
            offset=0,
            power=power,
            speed=speed,
        )

    def batch(self, var, count, kind, start, length, frm, to, step, power, speed=1, order="forward"):
        return self.builtin(
            "batch_easing",
            [var],
            count=count,
            kind=kind,
            start=start,
            length=length,
            **{"from": frm},
            to=to,
            offset=0,
            offset_step=step,
            power=power,
            speed=speed,
            order=order,
            offset_power=1,
        )

    def hsva(self, x, y, costume, color, size=100, ghost=0, direction=90, no_camera=False):
        h, s, v = color
        return self.builtin(
            "hsva_queue",
            x=x,
            y=y,
            direction=direction,
            size=size,
            costume=costume,
            no_camera=no_camera,
            no_hue=True,
            h=h,
            s=s,
            v=v,
            a=ghost,
        )

    def line(self, x1, y1, x2, y2, width, color, ghost=0, no_camera=True):
        h, s, v = color
        return self.builtin(
            "line",
            x1=x1,
            y1=y1,
            x2=x2,
            y2=y2,
            width=width,
            h=h,
            s=s,
            v=v,
            a=ghost,
            weighted=False,
            shadow=False,
            no_camera=no_camera,
        )

    def arc(self, x, y, start, end, inner, outer, color, ghost=0, no_camera=False):
        h, s, v = color
        return self.builtin(
            "arc",
            x=x,
            y=y,
            start_angle=start,
            end_angle=end,
            inner=inner,
            outer=outer,
            h=h,
            s=s,
            v=v,
            a=ghost,
            no_camera=no_camera,
        )

    def shape(self, x, y, outer, color, direction=90, ghost=0, no_camera=False, inner=0):
        h, s, v = color
        return self.builtin(
            "shape",
            shape="Rect",
            x=x,
            y=y,
            inner=inner,
            outer=outer,
            direction=direction,
            h=h,
            s=s,
            v=v,
            a=ghost,
            no_camera=no_camera,
        )

    def shock(self, start, length, x, y, size, color, ghost=0):
        h, s, v = color
        return self.builtin(
            "shockwave",
            shape="Circle",
            start=start,
            length=length,
            x=x,
            y=y,
            direction=90,
            size=size,
            grid=0,
            h=h,
            s=s,
            v=v,
            a=ghost,
            no_shadow=True,
            stroke_width=0,
            stroke_h=0,
            stroke_s=0,
            stroke_v=100,
            stroke_a=0,
            no_camera=False,
        )


def count_blocks(blocks):
    total = 0
    for block in blocks:
        total += 1
        total += count_blocks(block.get("then", []))
        total += count_blocks(block.get("else", []))
        total += count_blocks(block.get("body", []))
    return total


def build():
    b = ProjectBuilder()
    beat = b.clock()
    assets = {}
    costumes = []

    def add_costume(name, file_name, text, width):
        svg, w, h, centers = svg_for(text, width)
        assets[file_name] = svg.encode("utf-8")
        costumes.append(
            {
                "name": name,
                "file": file_name,
                "center": [w / 2, h / 2],
                "size": [w, h],
            }
        )
        return centers

    add_costume("Logo", "title.svg", "1z", 210)
    # 8文字は幅340。1文字ずつコスチュームにして、中心のxを並べる。
    word = layout("1zengine", 300)
    letter_names = {"1": "1", "z": "z", "e": "e", "n": "n", "g": "g", "i": "i"}
    letter_files = {"1": "g1.svg", "z": "gz.svg", "e": "ge.svg", "n": "gn.svg", "g": "gg.svg", "i": "gi.svg"}
    made = set()
    for ch in "1zengi":
        if ch in made:
            continue
        made.add(ch)
        svg, w, h, _ = svg_for(ch, word["scale"] * GLYPH[ch]["adv"])
        assets[letter_files[ch]] = svg.encode("utf-8")
        costumes.append(
            {
                "name": letter_names[ch],
                "file": letter_files[ch],
                "center": [w / 2, h / 2],
                "size": [w, h],
            }
        )
    add_costume("Badge", "badge.svg", "v1.0 BETA", 156)
    letters = list(zip("1zengine", word["centers"]))

    # 背景。カメラを先に決めてから、濃紺と、帯が通るまでの赤を塗る。
    bg = []
    bg.append(
        b.when(
            b.lt(beat, 18),
            [b.easing("camera.zoom", "CircIn", 10, 4, 1, 1.08, 2)],
            [b.easing("camera.zoom", "Out", 18, 1.6, 1.08, 0.86, 2)],
        )
    )
    bg.append(b.shape(0, 0, 640, NAVY, no_camera=True))

    # 飾り。格子、斜めの帯、衝撃波、円弧、札。題名より奥に描く。
    deco = []
    deco.append(
        b.when(
            b.land(b.ge(beat, 9.4), b.lt(beat, 19.7)),
            [
                b.easing("grid.alpha", "Out", 9.5, 0.8, 100, 48, 2),
                b.easing("grid.near", "Out", 9.5, 0.8, 100, 78, 2),
                b.assign("col", 0),
                b.repeat(
                    12,
                    [
                        b.assign("col", 1, how="add"),
                        b.assign("row", 0),
                        b.repeat(
                            8,
                            [
                                b.assign("row", 1, how="add"),
                                b.assign("point.x", b.add(-260, b.mul(b.read("col"), 40))),
                                b.assign(
                                    "point.y",
                                    b.add(
                                        b.sub(156, b.mul(b.sub(b.read("row"), 1), 42)),
                                        b.mul(
                                            b.math(
                                                "sin",
                                                b.add(
                                                    b.mul(beat, 45),
                                                    b.mul(b.read("col"), 28),
                                                ),
                                            ),
                                            7,
                                        ),
                                    ),
                                ),
                                b.when(
                                    b.land(
                                        b.land(b.gt(b.read("point.x"), -165), b.lt(b.read("point.x"), 165)),
                                        b.land(b.gt(b.read("point.y"), -8), b.lt(b.read("point.y"), 72)),
                                    ),
                                    [
                                        b.arc(
                                            b.read("point.x"),
                                            b.read("point.y"),
                                            0,
                                            360,
                                            0,
                                            6,
                                            WHITE,
                                            ghost=b.read("grid.near"),
                                        )
                                    ],
                                    [
                                        b.arc(
                                            b.read("point.x"),
                                            b.read("point.y"),
                                            0,
                                            360,
                                            0,
                                            6,
                                            WHITE,
                                            ghost=b.read("grid.alpha"),
                                        )
                                    ],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        )
    )
    band_colors = [BLUE, YELLOW, WHITE, BLUE, NAVY]
    band_draws = []
    for index, color in enumerate(band_colors, start=1):
        x = b.read("band.x", index)
        band_draws.append(
            b.line(b.sub(x, 150), 240, b.add(x, 150), -240, 52, color, no_camera=True)
        )
    deco.append(b.batch("band.x", 5, "Out", 8, 1.15, -420, 460, 0.2, 1))
    last_band = b.read("band.x", 5)
    deco.append(
        b.when(
            b.land(b.ge(beat, 2), b.lt(beat, 10.2)),
            [
                b.line(
                    b.add(last_band, WIPE_OX + WIPE_AX),
                    WIPE_OY + WIPE_AY,
                    b.add(last_band, WIPE_OX - WIPE_AX),
                    WIPE_OY - WIPE_AY,
                    _WIPE_WIDTH,
                    RED,
                    no_camera=True,
                )
            ],
        )
    )
    deco.append(b.when(b.land(b.ge(beat, 7.8), b.lt(beat, 10.3)), band_draws))
    deco.append(b.shock(4, 0.85, 0, 12, 480, WHITE, ghost=0))
    deco.append(
        b.when(
            b.land(b.ge(beat, 16), b.lt(beat, 16.85)),
            [
                b.easing("ring.outer", "Out", 16, 0.8, 36, 440, 2),
                b.arc(
                    0,
                    30,
                    0,
                    360,
                    b.sub(b.read("ring.outer"), 14),
                    b.read("ring.outer"),
                    WHITE,
                    ghost=20,
                ),
            ],
        )
    )
    deco.append(
        b.when(
            b.land(b.ge(beat, 14), b.lt(beat, 18.6)),
            [
                b.easing("arc.left", "CircOut", 14, 4, 0, -12, 1),
                b.easing("arc.right", "In", 14, 4, 0, 12, 1),
                # 画面中央が中心。半径 208 と 195、太さ 3 と 6、開き 76 度と 88 度。
                b.arc(
                    0,
                    0,
                    b.add(232, b.read("arc.left")),
                    b.add(308, b.read("arc.left")),
                    410,
                    416,
                    WHITE,
                ),
                b.arc(
                    0,
                    0,
                    b.add(46, b.read("arc.right")),
                    b.add(134, b.read("arc.right")),
                    378,
                    390,
                    BLUE,
                ),
                b.easing("badge.width", "Out", 14, 1.25, 0, 150, 2),
                # 両端の円はカメラに乗る。線の既定は乗らないので、1.08倍で約3pxずれる。
                b.line(
                    b.mul(b.read("badge.width"), -0.5),
                    -42,
                    b.mul(b.read("badge.width"), 0.5),
                    -42,
                    36,
                    YELLOW,
                    no_camera=False,
                ),
                b.arc(
                    b.mul(b.read("badge.width"), -0.5),
                    -42,
                    0,
                    360,
                    0,
                    36,
                    YELLOW,
                ),
                b.arc(
                    b.mul(b.read("badge.width"), 0.5),
                    -42,
                    0,
                    360,
                    0,
                    36,
                    YELLOW,
                ),
                b.easing("badge.alpha", "Out", 15.05, 0.6, 100, 0, 2),
                b.hsva(0, -42, "Badge", NAVY, ghost=b.read("badge.alpha")),
            ],
        )
    )

    # 粒。赤の上を、四角と丸が放射状に飛んで減速し、回りながら消える。
    particles = []
    particles.append(b.batch("particle.dist", 14, "Out", 4, 1.15, 136, 255, 0, 2))
    particles.append(b.batch("particle.angle", 14, "In", 4, 3.0, 0, 220, 0, 1))
    particles.append(b.batch("particle.alpha", 14, "In", 5.5, 1.45, 0, 100, 0, 2))
    angle = b.mul(b.read("i"), 360 / 14)
    dist = b.read("particle.dist", b.read("i"))
    px = b.mul(dist, b.math("sin", angle))
    py = b.mul(dist, b.math("cos", angle))
    spin = b.add(90, b.read("particle.angle", b.read("i")))
    ghost = b.read("particle.alpha", b.read("i"))
    particles.append(
        b.when(
            b.land(b.ge(beat, 3.9), b.lt(beat, 7.05)),
            [
                b.assign("i", 0),
                b.repeat(
                    14,
                    [
                        b.assign("i", 1, how="add"),
                        b.when(
                            b.eq(b.mod(b.read("i"), 2), 1),
                            [
                                b.shape(
                                    px,
                                    py,
                                    20,
                                    YELLOW,
                                    direction=spin,
                                    ghost=ghost,
                                )
                            ],
                            [
                                b.arc(
                                    px,
                                    py,
                                    0,
                                    360,
                                    0,
                                    16,
                                    BLUE,
                                    ghost=ghost,
                                )
                            ],
                        ),
                    ],
                ),
            ],
        )
    )

    # 題名。最初の「1z」と、あとから1文字ずつ上がる「1zengine」。
    title = []
    title.append(
        b.when(
            b.land(b.ge(beat, 3.7), b.lt(beat, 8.2)),
            [
                b.when(
                    b.lt(beat, 5.15),
                    [b.easing("title.scale", "Elastic", 4, 1.05, 0, 100, 1, speed=0.5 / 1.05)],
                    [b.easing("title.scale", "CircOut", 5.15, 2.2, 100, 110, 2)],
                ),
                b.easing("title.angle", "In", 5.15, 2.2, 90, 93, 1),
                b.easing("title.x", "In", 6.4, 1.6, 0, -42, 3),
                b.easing("title.alpha", "Out", 7.7, 0.35, 0, 100, 2),
                b.hsva(
                    b.read("title.x"),
                    12,
                    "Logo",
                    WHITE,
                    size=b.read("title.scale"),
                    ghost=b.read("title.alpha"),
                    direction=b.read("title.angle"),
                ),
            ],
        )
    )
    title.append(b.batch("letter.y", 8, "Out", 10, 0.75, -240, 30, 0.2, 2))
    letter_draws = []
    for index, (ch, x) in enumerate(letters, start=1):
        color = RED if index <= 2 else WHITE
        letter_draws.append(
            b.hsva(x, b.read("letter.y", index), ch, color)
        )
    title.append(b.when(b.land(b.ge(beat, 9.8), b.lt(beat, 19.7)), letter_draws))

    # 幕。最初の白線、左右に開く白、最後に上下から閉じる赤と、残る白線。
    curtain = []
    curtain.append(b.easing("line.length", "Out", 0, 0.75, 0, 250, 4))
    curtain.append(b.easing("line.angle", "In", 0.7, 1.3, 0, 90, 2))
    half_x = b.mul(b.read("line.length"), b.math("cos", b.read("line.angle")))
    half_y = b.mul(b.read("line.length"), b.math("sin", b.read("line.angle")))
    curtain.append(
        b.when(
            b.lt(beat, 2),
            [
                b.line(
                    b.mul(half_x, -1),
                    half_y,
                    half_x,
                    b.mul(half_y, -1),
                    8,
                    WHITE,
                )
            ],
        )
    )
    curtain.append(
        b.when(
            b.land(b.ge(beat, 2), b.lt(beat, 4.15)),
            [
                b.easing("Curtain", "Out", 2, 2, 0, 1, 3),
                b.line(
                    b.mul(b.read("Curtain"), -430),
                    -220,
                    b.mul(b.read("Curtain"), -430),
                    220,
                    b.add(10, b.mul(b.read("Curtain"), 250)),
                    WHITE,
                ),
                b.line(
                    b.mul(b.read("Curtain"), 430),
                    -220,
                    b.mul(b.read("Curtain"), 430),
                    220,
                    b.add(10, b.mul(b.read("Curtain"), 250)),
                    WHITE,
                ),
            ],
        )
    )
    curtain.append(
        b.when(
            b.land(b.ge(beat, 18), b.lt(beat, 19.7)),
            [
                b.easing("closed", "Out", 18, 1.6, 0, 1, 2),
                b.line(-300, b.sub(290, b.mul(b.read("closed"), 180)), 300, b.sub(290, b.mul(b.read("closed"), 180)), 220, RED),
                b.line(-300, b.add(-290, b.mul(b.read("closed"), 180)), 300, b.add(-290, b.mul(b.read("closed"), 180)), 220, RED),
            ],
        )
    )
    curtain.append(
        b.when(
            b.ge(beat, 19.7),
            [
                b.easing("end.length", "In", 19.7, 0.3, 250, 0, 2),
                b.line(b.mul(b.read("end.length"), -1), 0, b.read("end.length"), 0, 6, WHITE),
            ],
        )
    )

    functions = [
        {"name": "BG", "params": [], "body": bg, "role": "user"},
        {"name": "Decor", "params": [], "locals": ["col", "row", "point.x", "point.y"], "body": deco, "role": "user"},
        {"name": "Particles", "params": [], "locals": ["i"], "body": particles, "role": "user"},
        {"name": "Title", "params": [], "body": title, "role": "user"},
        {"name": "Curtain", "params": [], "body": curtain, "role": "user"},
    ]
    frame = [b.call(name) for name in ("BG", "Decor", "Particles", "Title", "Curtain")]
    total = count_blocks(frame) + sum(count_blocks(fn["body"]) for fn in functions)
    if total > 120:
        raise SystemExit(f"ブロックが120を超えた: {total}")

    project = {
        "format": 1,
        "name": "Sample",
        "stage": {"width": 480, "height": 360, "fps": 60.0},
        "timeline": {
            "bpm": 120.0,
            "offset": 0.0,
            "end": 20.0,
            "music": None,
            "sync": [],
            "sections": [
                {"name": "Lines", "start": 0.0, "end": 2.0, "fps": None},
                {"name": "Curtain", "start": 2.0, "end": 4.0, "fps": None},
                {"name": "Title", "start": 4.0, "end": 8.0, "fps": None},
                {"name": "Band", "start": 8.0, "end": 10.0, "fps": None},
                {"name": "Logo", "start": 10.0, "end": 14.0, "fps": None},
                {"name": "Tags", "start": 14.0, "end": 18.0, "fps": None},
                {"name": "End", "start": 18.0, "end": 20.0, "fps": None},
            ],
            "lyrics": [],
        },
        "vars": [
            {"name": "camera.zoom", "kind": "scalar"},
            {"name": "grid.alpha", "kind": "scalar"},
            {"name": "grid.near", "kind": "scalar"},
            {"name": "ring.outer", "kind": "scalar"},
            {"name": "band.x", "kind": "array", "len": 5},
            {"name": "arc.left", "kind": "scalar"},
            {"name": "arc.right", "kind": "scalar"},
            {"name": "badge.width", "kind": "scalar"},
            {"name": "badge.alpha", "kind": "scalar"},
            {"name": "particle.dist", "kind": "array", "len": 14},
            {"name": "particle.angle", "kind": "array", "len": 14},
            {"name": "particle.alpha", "kind": "array", "len": 14},
            {"name": "title.scale", "kind": "scalar"},
            {"name": "title.angle", "kind": "scalar"},
            {"name": "title.x", "kind": "scalar"},
            {"name": "title.alpha", "kind": "scalar"},
            {"name": "letter.y", "kind": "array", "len": 8},
            {"name": "line.length", "kind": "scalar"},
            {"name": "line.angle", "kind": "scalar"},
            {"name": "Curtain", "kind": "scalar"},
            {"name": "closed", "kind": "scalar"},
            {"name": "end.length", "kind": "scalar"},
        ],
        "functions": functions,
        "init": [],
        "frame": frame,
        "costumes": costumes,
        "sounds": [],
    }
    return project, assets, total, letters


def ease(kind, beat, start, length, frm, to, power, speed=1):
    rel = beat - start
    if length == 0:
        t = 0.0 if rel < 0 else 1.0
    else:
        t = rel / length
        t = 0.0 if t < 0 else 1.0 if t > 1 else t

    def pw(a, exp):
        if a <= 0:
            return 0.0
        return math.exp(math.log(a) * exp)

    if kind == "Elastic":
        k = pw(1 - t, power)
        p = max(0.0, rel * 360 * speed)
        return math.cos(math.radians(p)) * (frm - to) * k + to
    if kind == "In":
        e = pw(t, power)
    elif kind == "Out":
        e = 1 - pw(1 - t, power)
    elif kind == "CircIn":
        e = 1 - math.sqrt(max(0.0, 1 - pw(t, power)))
    elif kind == "CircOut":
        e = math.sqrt(max(0.0, 1 - pw(1 - t, power)))
    else:
        raise SystemExit(kind)
    return e * (to - frm) + frm


def storyboard():
    print("拍  線長 線角 幕   題大 題x  粒距 帯1  字y1 札幅 閉  終長 zoom")
    for beat in [0, 0.4, 1, 2, 3, 3.8, 4, 4.6, 5.2, 6.5, 7.5, 8, 8.6, 9.5, 10, 11.5, 14, 15.2, 16, 18, 19, 19.8, 20]:
        vals = [
            ease("Out", beat, 0, 0.75, 0, 250, 4),
            ease("In", beat, 0.7, 1.3, 0, 90, 2),
            ease("Out", beat, 2, 2, 0, 1, 3),
            ease("Elastic", beat, 4, 1.05, 0, 100, 1, 0.5 / 1.05),
            ease("In", beat, 6.4, 1.6, 0, -42, 3),
            ease("Out", beat, 4, 1.15, 136, 255, 2),
            ease("Out", beat, 8, 1.15, -420, 460, 1),
            ease("Out", beat, 10, 0.75, -240, 30, 2),
            ease("Out", beat, 14, 1.25, 0, 168, 2),
            ease("Out", beat, 18, 1.6, 0, 1, 2),
            ease("In", beat, 19.7, 0.3, 250, 0, 2),
            ease("CircIn", beat, 10, 4, 1, 1.08, 2) if beat < 18 else ease("Out", beat, 18, 1.6, 1.08, 0.86, 2),
        ]
        print(f"{beat:4.1f} " + " ".join(f"{v:6.1f}" for v in vals))


def write_1z(path, project, assets):
    path.parent.mkdir(parents=True, exist_ok=True)
    blob = io.BytesIO()
    with zipfile.ZipFile(blob, "w") as archive:
        for name, data in sorted(assets.items()):
            archive.writestr(f"assets/{name}", data, compress_type=zipfile.ZIP_DEFLATED)
        archive.writestr(
            "project.json",
            json.dumps(project, ensure_ascii=False, separators=(",", ":")).encode("utf-8"),
            compress_type=zipfile.ZIP_DEFLATED,
        )
    path.write_bytes(blob.getvalue())


def main():
    if len(sys.argv) != 2:
        raise SystemExit("使い方: python3 tools/make_sample.py 出力.1z")
    project, assets, total, letters = build()
    print(f"blocks {total}")
    print("letters", ", ".join(f"{ch}:{x:.1f}" for ch, x in letters))
    print(
        "wipe",
        f"lead=({_BAND_LEAD[0]:.4f},{_BAND_LEAD[1]:.4f})",
        f"ox={WIPE_OX:.2f} oy={WIPE_OY:.2f}",
    )
    storyboard()
    write_1z(Path(sys.argv[1]), project, assets)
    print(f"wrote {sys.argv[1]}")


if __name__ == "__main__":
    main()
