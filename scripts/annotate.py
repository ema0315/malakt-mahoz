#!/usr/bin/env python3
"""docs/ のスクリーンショットに赤丸・矢印・説明を描き、WebP で保存する。

使い方: python3 scripts/annotate.py 撮った.png 注釈.json docs/images/出力.webp

注釈の JSON（座標は撮った PNG のピクセル）:
{
  "crop": [x, y, w, h],          # 省略すると全体
  "pad": [左, 上, 右, 下],        # 切り出した外に余白を足す（札を置く場所。省略で 0）
  "width": 1200,                  # 出力の幅の上限（省略で 1200）
  "items": [
    {"circle": [x, y, w, h]},                      # 赤い楕円で囲む
    {"box": [x, y, w, h]},                         # 赤い角丸の四角で囲む
    {"arrow": [[x1, y1], [x2, y2]]},               # 1 から 2 へ向かう矢印
    {"label": [x, y], "text": "説明", "n": 1}      # 赤い札に白い文字。n で番号の丸を付ける
  ]
}
"""
import json
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

RED = (229, 32, 32)
WHITE = (255, 255, 255)
PAD = (226, 228, 233)
FONT = Path(__file__).resolve().parent.parent / "crates/app/assets/fonts/LINESeedJP-Bold.ttf"
SS = 2  # なめらかに描くため、2 倍で描いて縮める


def font(size):
    return ImageFont.truetype(str(FONT), size * SS)


def shape(f, c):
    im = Image.new("L", (f.size * 2, f.size * 2))
    ImageDraw.Draw(im).text((0, 0), c, font=f, fill=255)
    return im.tobytes()


def has_glyph(f, c):
    # フォントにない字は .notdef（豆腐）と同じ形になる
    return shape(f, c) != shape(f, "\U0010fffd")


def s(v):
    return [c * SS for c in v]


def arrow(d, a, b, width):
    (x1, y1), (x2, y2) = s(a), s(b)
    ang = math.atan2(y2 - y1, x2 - x1)
    head = 16 * SS
    # 線は矢じりの手前で止める
    bx, by = x2 - math.cos(ang) * head * 0.8, y2 - math.sin(ang) * head * 0.8
    d.line([(x1, y1), (bx, by)], fill=RED, width=width * SS)
    left = (x2 - head * math.cos(ang - 0.45), y2 - head * math.sin(ang - 0.45))
    right = (x2 - head * math.cos(ang + 0.45), y2 - head * math.sin(ang + 0.45))
    d.polygon([(x2, y2), left, right], fill=RED)


def label(d, pos, text, n, size, bounds):
    f = font(size)
    x, y = s(pos)
    pad = 7 * SS
    lines = text.split("\n")
    missing = sorted({c for c in text if not c.isspace() and not has_glyph(f, c)})
    if missing:
        sys.exit(f"札の文字のうち、フォントにない字: {' '.join(missing)}（記号や絵文字は言葉にする）")
    lh = int(size * SS * 1.35)
    tw = max(d.textbbox((0, 0), ln, font=f)[2] for ln in lines) + 2 * pad
    th = lh * len(lines) + 2 * pad - (lh - size * SS)
    r = (size + 6) * SS // 2
    full = tw + (2 * r + 6 * SS if n is not None else 0)
    # 画像の外にはみ出すときは内側へ寄せる
    x = max(4 * SS, min(x, bounds[0] - full - 4 * SS))
    y = max(4 * SS, min(y, bounds[1] - max(th, 2 * r) - 4 * SS))
    x0 = x + 2 * r + 6 * SS if n is not None else x
    top = d.textbbox((0, 0), "あ", font=f)[1]
    d.rounded_rectangle([x0, y, x0 + tw, y + th], radius=8 * SS, fill=RED, outline=WHITE, width=2 * SS)
    for i, ln in enumerate(lines):
        d.text((x0 + pad, y + pad + i * lh - top), ln, font=f, fill=WHITE)
    if n is not None:
        # 番号の丸は札の縦の真ん中に置く
        cy = y + th / 2
        d.ellipse([x, cy - r, x + 2 * r, cy + r], fill=RED, outline=WHITE, width=2 * SS)
        nb = d.textbbox((0, 0), str(n), font=f)
        d.text((x + r - (nb[2] - nb[0]) / 2 - nb[0], cy - (nb[3] - nb[1]) / 2 - nb[1]), str(n), font=f, fill=WHITE)


def main(src, spec_path, out):
    spec = json.loads(Path(spec_path).read_text(encoding="utf-8"))
    img = Image.open(src).convert("RGB")
    if "crop" in spec:
        x, y, w, h = spec["crop"]
        img = img.crop((x, y, x + w, y + h))
        dx, dy = x, y
    else:
        dx = dy = 0
    if "pad" in spec:
        # 小さいウィンドウの外に札を置くための余白。座標は撮った PNG のまま書ける
        left, top, right, bottom = spec["pad"]
        canvas = Image.new("RGB", (img.width + left + right, img.height + top + bottom), PAD)
        canvas.paste(img, (left, top))
        img = canvas
        dx, dy = dx - left, dy - top

    def m(p):
        return [p[0] - dx, p[1] - dy]

    over = Image.new("RGBA", (img.width * SS, img.height * SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(over)
    width = spec.get("line", 4)
    size = spec.get("font", 18)
    for it in spec["items"]:
        if "circle" in it:
            x, y, w, h = it["circle"]
            x, y = m([x, y])
            d.ellipse(s([x, y, x + w, y + h]), outline=RED, width=width * SS)
        elif "box" in it:
            x, y, w, h = it["box"]
            x, y = m([x, y])
            d.rounded_rectangle(s([x, y, x + w, y + h]), radius=8 * SS, outline=RED, width=width * SS)
        elif "arrow" in it:
            a, b = it["arrow"]
            arrow(d, m(a), m(b), width)
        elif "label" in it:
            label(d, m(it["label"]), it["text"], it.get("n"), size, over.size)
        else:
            sys.exit(f"知らない注釈: {it}")
    over = over.resize(img.size, Image.LANCZOS)
    img = Image.alpha_composite(img.convert("RGBA"), over).convert("RGB")
    limit = spec.get("width", 1200)
    if img.width > limit:
        img = img.resize((limit, round(img.height * limit / img.width)), Image.LANCZOS)
    Path(out).parent.mkdir(parents=True, exist_ok=True)
    img.save(out, "WEBP", quality=82, method=6)
    print(f"{out}: {img.width}x{img.height} {Path(out).stat().st_size // 1024} KB")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
