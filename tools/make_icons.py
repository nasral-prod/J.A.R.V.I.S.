"""Генерация авторских иконок J.A.R.V.I.S. by Heyxi (без внешних ассетов)."""
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from pathlib import Path
import base64

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
UI = ROOT / "ui"
INSTALLER = ROOT / "installer"
for d in (ASSETS, UI, INSTALLER):
    d.mkdir(parents=True, exist_ok=True)

S = 1024


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def make_master(accent=(0, 240, 200), accent2=(47, 212, 255), badge=False, dim=False):
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # фон: скруглённый квадрат с вертикальным градиентом
    grad = Image.new("RGBA", (1, S))
    for y in range(S):
        t = y / (S - 1)
        c = lerp((10, 22, 35), (3, 7, 12), t)
        grad.putpixel((0, y), c + (255,))
    grad = grad.resize((S, S))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle((24, 24, S - 24, S - 24), radius=232, fill=255)
    bg = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    bg.paste(grad, (0, 0), mask)

    # цветные блики
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse((S * 0.02, -S * 0.28, S * 0.78, S * 0.55), fill=accent + (70 if not dim else 35,))
    gd.ellipse((S * 0.42, S * 0.55, S * 1.12, S * 1.18), fill=accent2 + (45 if not dim else 22,))
    glow = glow.filter(ImageFilter.GaussianBlur(150))
    bg.alpha_composite(Image.composite(glow, Image.new("RGBA", (S, S), (0, 0, 0, 0)), mask))
    img.alpha_composite(bg)

    # кольца реактора
    ring = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    rd = ImageDraw.Draw(ring)
    for k in range(36):
        a0 = k * 10
        rd.arc((118, 118, S - 118, S - 118), start=a0, end=a0 + 5.5, fill=accent + (130 if not dim else 70,), width=6)
    rd.ellipse((168, 168, S - 168, S - 168), outline=accent + (235 if not dim else 150,), width=10)
    rd.arc((190, 190, S - 190, S - 190), start=-62, end=28, fill=accent2 + (255,), width=18)
    rd.arc((190, 190, S - 190, S - 190), start=118, end=208, fill=accent + (255,), width=18)
    rd.ellipse((262, 262, S - 262, S - 262), outline=(255, 255, 255, 36), width=4)

    # лёгкая «стеклянная» дуга сверху
    rd.arc((60, 60, S - 60, S - 60), start=205, end=250, fill=(255, 255, 255, 34), width=8)

    ring_glow = ring.filter(ImageFilter.GaussianBlur(26))
    img.alpha_composite(ring_glow)
    img.alpha_composite(ring_glow)
    img.alpha_composite(ring)

    # микрофон
    glyph = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    g = ImageDraw.Draw(glyph)
    col = accent + (255,)
    g.rounded_rectangle((452, 340, 572, 560), radius=60, fill=col)
    g.arc((390, 430, 634, 664), start=0, end=180, fill=col, width=34)
    g.rounded_rectangle((495, 640, 529, 704), radius=17, fill=col)
    g.rounded_rectangle((436, 690, 588, 722), radius=16, fill=col)

    hl = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    hd = ImageDraw.Draw(hl)
    hd.rounded_rectangle((470, 356, 490, 472), radius=10, fill=(255, 255, 255, 115))
    glyph.alpha_composite(hl)

    glyph_glow = glyph.filter(ImageFilter.GaussianBlur(30))
    img.alpha_composite(glyph_glow)
    img.alpha_composite(glyph)

    # внутренняя обводка
    border = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(border).rounded_rectangle((30, 30, S - 30, S - 30), radius=226, outline=accent + (110,), width=5)
    img.alpha_composite(border)

    if badge:
        b = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        d = ImageDraw.Draw(b)
        d.ellipse((748, 748, 908, 908), fill=(255, 72, 96, 255))
        d.ellipse((748, 748, 908, 908), outline=(255, 255, 255, 235), width=16)
        img.alpha_composite(b.filter(ImageFilter.GaussianBlur(6)))
        img.alpha_composite(b)
    return img


def save_png(img, name, size=None):
    out = img if size is None else img.resize((size, size), Image.LANCZOS)
    out.save(ASSETS / name)
    return out


def font(size, bold=True):
    candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf" if bold else r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
    ]
    for c in candidates:
        if Path(c).exists():
            try:
                return ImageFont.truetype(c, size)
            except Exception:
                pass
    return ImageFont.load_default()


def make_wizard_images(master):
    # Маленькая картинка мастера установки (110x110, PNG)
    small = master.resize((110, 110), Image.LANCZOS)
    small.save(INSTALLER / "wizard-small.png")

    # Боковая панель (164x314 BMP) — классический стиль
    W, H = 164, 314
    panel = Image.new("RGB", (W, H), (5, 9, 15))
    px = panel.load()
    for y in range(H):
        t = y / (H - 1)
        c = lerp((10, 22, 34), (3, 7, 12), t)
        for x in range(W):
            px[x, y] = c
    glow = Image.new("RGB", (W, H), (5, 9, 15))
    gd = ImageDraw.Draw(glow)
    gd.ellipse((-60, -70, 170, 130), fill=(0, 90, 78))
    glow = glow.filter(ImageFilter.GaussianBlur(60))
    panel = Image.blend(panel, glow, 0.45)
    icon = master.resize((96, 96), Image.LANCZOS)
    panel.paste(icon, ((W - 96) // 2, 42), icon)
    d = ImageDraw.Draw(panel)
    f_title = font(21)
    f_sub = font(12, bold=False)
    f_small = font(10, bold=False)
    title = "J.A.R.V.I.S."
    tw = d.textlength(title, font=f_title)
    d.text(((W - tw) / 2, 152), title, font=f_title, fill=(0, 240, 200))
    sub = "by Heyxi"
    sw = d.textlength(sub, font=f_sub)
    d.text(((W - sw) / 2, 182), sub, font=f_sub, fill=(160, 220, 230))
    line = "Голосовой ассистент"
    lw = d.textlength(line, font=f_small)
    d.text(((W - lw) / 2, 206), line, font=f_small, fill=(126, 150, 168))
    d.rounded_rectangle((44, 236, W - 44, 237), fill=(0, 120, 100))
    v = "v2.0.0"
    vw = d.textlength(v, font=f_small)
    d.text(((W - vw) / 2, 250), v, font=f_small, fill=(126, 150, 168))
    panel.save(INSTALLER / "wizard-image.bmp")


def make_logo_data_uri(master):
    logo = master.resize((128, 128), Image.LANCZOS)
    logo_path = ASSETS / "icon-128.png"
    logo.save(logo_path)
    b64 = base64.b64encode(logo_path.read_bytes()).decode("ascii")
    (UI / "logo.txt").write_text("data:image/png;base64," + b64, encoding="utf-8")


def main():
    master = make_master()
    master.save(ASSETS / "icon-1024.png")
    master.save(ASSETS / "jarvis.ico", format="ICO", sizes=[(256, 256), (128, 128), (64, 64), (48, 48), (32, 32), (24, 24), (16, 16)])
    for sz in (256, 64, 32):
        save_png(master, f"icon-{sz}.png", sz)
    make_logo_data_uri(master)

    # Иконки трея для разных состояний
    variants = {
        "tray-idle.png": make_master(accent=(0, 205, 175), dim=True),
        "tray-listening.png": make_master(accent=(0, 255, 210), badge=True),
        "tray-speaking.png": make_master(accent=(47, 212, 255), accent2=(0, 240, 200)),
        "tray-ai.png": make_master(accent=(167, 139, 250), accent2=(47, 212, 255)),
    }
    for name, im in variants.items():
        save_png(im, name, 32)

    make_wizard_images(master)
    print("icons generated:", sorted(p.name for p in ASSETS.glob("*")))


if __name__ == "__main__":
    main()
