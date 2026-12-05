"""Convert the SVG sources in `resources/` to the Windows formats the app embeds.

Requires: resvg (cargo install resvg), Pillow (pip install pillow)

The outputs are read by `src/pin.rs` and `src/overlay.rs`, which treat them in
specific ways -- read `docs/asset-prompts.md` before changing the artwork:

* `pin.bmp` is 64x64, 4-bit, bottom-up.  `src/pin.rs` recolours every palette
  entry by hue so the artwork keeps its shading while following the user's pin
  colour; slot 15 is magenta, the transparency key.  The pin window is shaped
  from those same indexed pixels and drawn at 32 DIPs scaled by the display
  DPI, so the bitmap is the artwork, not the final size.
* `placepin.cur` / `removepin.cur` are 32x32 RGB cursors; the hotspot is the
  needle tip (or the arrow point) written below.
* `app.ico` carries 16/32/48/256 px PNG entries; every detail has to survive
  the 16 px downsample.
"""
import io
import os
import struct
import subprocess
import tempfile

from PIL import Image

RES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "resources")

def svg_to_png(svg_path: str, size: int) -> Image.Image:
    """Render SVG to PNG at given size using resvg."""
    fd, png_path = tempfile.mkstemp(suffix=".png")
    os.close(fd)
    try:
        subprocess.run(
            ["resvg", svg_path, png_path, "--width", str(size), "--height", str(size)],
            check=True,
        )
        return Image.open(png_path).convert("RGBA").copy()
    finally:
        os.unlink(png_path)


def img_to_bmp_4bit(img: Image.Image, out_path: str):
    """Write a 4-bit indexed BMP of the pin artwork with a magenta key.

    Slots 0..14 hold an adaptive palette and slot 15 is magenta, the
    transparency key.  `src/pin.rs` recolours the palette by hue at load time,
    so the artwork keeps its own shading while following the pin colour.
    BMP rows are stored bottom-up, hence the reversed row loop.
    """
    img = img.convert("RGBA")
    w, h = img.size
    assert w % 2 == 0

    alpha = img.getchannel("A").point(lambda a: 255 if a >= 128 else 0)
    opaque = Image.new("RGB", (w, h), (0, 0, 0))
    opaque.paste(img.convert("RGB"), mask=alpha)
    paletted = opaque.quantize(colors=15, method=Image.MEDIANCUT, dither=Image.NONE)
    source_palette = paletted.getpalette()[: 15 * 3]

    palette = bytearray(16 * 4)
    for i in range(15):
        r, g, b = source_palette[i * 3:i * 3 + 3]
        palette[i * 4:i * 4 + 4] = bytes([b, g, r, 0])
    palette[15 * 4:15 * 4 + 4] = bytes([255, 0, 255, 0])  # magenta key (BGR)

    indexed = [[0] * w for _ in range(h)]
    pix, mask = paletted.load(), alpha.load()
    for y in range(h):
        for x in range(w):
            indexed[y][x] = 15 if mask[x, y] == 0 else pix[x, y]

    # Pack the rows bottom-up, padded to a 4-byte boundary.
    row_bytes = ((w * 4 + 31) // 32) * 4
    pixel_data = bytearray(row_bytes * h)
    for y in range(h):
        src_y = h - 1 - y
        for x in range(0, w, 2):
            pixel_data[y * row_bytes + x // 2] = (indexed[src_y][x] << 4) | indexed[src_y][x + 1]

    pixel_offset = 14 + 40 + len(palette)
    file_size = pixel_offset + len(pixel_data)

    with open(out_path, "wb") as f:
        f.write(struct.pack("<2sIHHI", b"BM", file_size, 0, 0, pixel_offset))
        f.write(struct.pack(
            "<IIIHHIIIIII",
            40,       # biSize
            w, h,     # biWidth, biHeight (positive -> bottom-up)
            1,        # biPlanes
            4,        # biBitCount
            0,        # biCompression = BI_RGB
            0,        # biSizeImage (0 is fine for uncompressed)
            0, 0,     # biXPelsPerMeter, biYPelsPerMeter
            16, 0,    # biClrUsed, biClrImportant
        ))
        f.write(palette)
        f.write(pixel_data)

    print(f"  BMP: {os.path.basename(out_path)} ({w}x{h}, {file_size} bytes)")


def img_to_cur(img: Image.Image, out_path: str, hotspot_x: int, hotspot_y: int):
    """Write a 32-bit .cur file (PNG data inside the CUR container)."""
    img = img.convert("RGBA")
    w, h = img.size
    assert w <= 256 and h <= 256

    png_buf = io.BytesIO()
    img.save(png_buf, format="PNG")
    png_data = png_buf.getvalue()

    with open(out_path, "wb") as f:
        f.write(struct.pack("<HHH", 0, 2, 1))  # reserved, type=CURSOR, count=1
        f.write(struct.pack(
            "<BBBBHHII",
            w if w < 256 else 0,  # width
            h if h < 256 else 0,  # height
            0,                    # colour count (0 = no palette)
            0,                    # reserved
            hotspot_x, hotspot_y,
            len(png_data),
            6 + 16,               # data offset
        ))
        f.write(png_data)

    print(f"  CUR: {os.path.basename(out_path)} ({w}x{h}, hotspot=({hotspot_x},{hotspot_y}), {len(png_data)} bytes)")


def img_to_ico(img: Image.Image, out_path: str, sizes=(16, 32, 48, 256)):
    """Write a multi-resolution .ico file with PNG entries."""
    blobs = []
    for s in sizes:
        buf = io.BytesIO()
        img.resize((s, s), Image.LANCZOS).save(buf, format="PNG")
        blobs.append(buf.getvalue())

    data_start = 6 + len(sizes) * 16
    with open(out_path, "wb") as f:
        f.write(struct.pack("<HHH", 0, 1, len(sizes)))
        offset = data_start
        for s, blob in zip(sizes, blobs):
            f.write(struct.pack(
                "<BBBBHHII",
                s if s < 256 else 0,
                s if s < 256 else 0,
                0, 0,     # palette, reserved
                1,        # hotspot (ignored for icons)
                32,       # bits per pixel
                len(blob),
                offset,
            ))
            offset += len(blob)
        for blob in blobs:
            f.write(blob)

    print(f"  ICO: {os.path.basename(out_path)} (sizes: {list(sizes)}, {offset} bytes)")


def main():
    print("Converting resources/*.svg to Windows resources...")

    # --- pin.bmp (64x64, 4-bit indexed, recoloured by hue at run time) ---
    print("\n[pin.bmp]")
    img = svg_to_png(f"{RES}/pin.svg", 64)
    img_to_bmp_4bit(img, f"{RES}/pin.bmp")

    # --- placepin.cur (32x32, hotspot on the needle tip) ---
    print("\n[placepin.cur]")
    img = svg_to_png(f"{RES}/placepin.svg", 32)
    img_to_cur(img, f"{RES}/placepin.cur", hotspot_x=6, hotspot_y=26)

    # --- removepin.cur (32x32, hotspot on the arrow point) ---
    print("\n[removepin.cur]")
    img = svg_to_png(f"{RES}/removepin.svg", 32)
    img_to_cur(img, f"{RES}/removepin.cur", hotspot_x=3, hotspot_y=2)

    # --- app.ico (multi-resolution) ---
    print("\n[app.ico]")
    img = svg_to_png(f"{RES}/app.svg", 256)
    img_to_ico(img, f"{RES}/app.ico", sizes=(16, 32, 48, 256))

    print("\n[bullseye.cur] untouched (upstream asset)")

    print("\nDone!")


if __name__ == "__main__":
    main()
