"""Convert SVG resources to Windows formats (.bmp, .cur, .ico).
Requires: resvg (cargo install resvg), Pillow (pip install pillow)
"""
import struct
import io
import subprocess
import os
from PIL import Image

RES = os.path.dirname(os.path.abspath(__file__))

def svg_to_png(svg_path: str, size: int) -> Image.Image:
    """Render SVG to PNG at given size using resvg."""
    import tempfile
    with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tf:
        png_path = tf.name
    try:
        subprocess.run([
            "resvg", svg_path, png_path,
            "--width", str(size), "--height", str(size),
        ], check=True)
        with open(png_path, "rb") as f:
            data = f.read()
        return Image.open(io.BytesIO(data))
    finally:
        os.unlink(png_path)

def img_to_bmp_4bit(img: Image.Image, out_path: str):
    """
    Convert RGBA image to 4-bit indexed BMP with a fixed palette.
    Transparent pixels (alpha < 128) become magenta (the key colour).
    White/silver/gray are mapped to palette entries 0/1/2.
    All other colours are quantised to the nearest palette entry.
    """
    img = img.convert("RGBA")
    pixels = img.load()
    w, h = img.size
    
    # Create palette (16 colors × 4 bytes BGRA)
    palette = bytearray(16 * 4)
    palette[0:4]   = bytes([255, 255, 255, 0])  # 0: white
    palette[4:8]   = bytes([192, 192, 192, 0])  # 1: silver
    palette[8:12]  = bytes([128, 128, 128, 0])  # 2: gray
    palette[12:16] = bytes([255, 0, 255, 0])    # 3: magenta (transparency)
    
    # Build indexed pixel data
    indexed = bytearray(w * h)
    for y in range(h):
        for x in range(w):
            r, g, b, a = pixels[x, y]
            if a < 128:
                idx = 3  # magenta / transparent
            else:
                dists = [
                    (r-255)**2 + (g-255)**2 + (b-255)**2,  # white
                    (r-192)**2 + (g-192)**2 + (b-192)**2,  # silver
                    (r-128)**2 + (g-128)**2 + (b-128)**2,  # gray
                ]
                idx = dists.index(min(dists))
            indexed[y * w + x] = idx
    
    # Pack to 4-bit rows (padded to 4-byte boundary)
    row_bytes = ((w * 4 + 31) // 32) * 4
    pixel_data = bytearray(row_bytes * h)
    for y in range(h):
        for x in range(0, w, 2):
            hi = indexed[y * w + x]
            lo = indexed[y * w + x + 1] if x + 1 < w else 0
            pixel_data[y * row_bytes + x // 2] = (hi << 4) | lo
    
    # Write BMP file
    palette_size = 64
    pixel_offset = 14 + 40 + palette_size  # 118
    pixel_size = len(pixel_data)
    file_size = pixel_offset + pixel_size
    
    with open(out_path, "wb") as f:
        # BITMAPFILEHEADER
        f.write(struct.pack("<2sIHHI",
            b"BM", file_size, 0, 0, pixel_offset
        ))
        # BITMAPINFOHEADER
        f.write(struct.pack("<IIIHHIIIIII",
            40,       # biSize
            w, h,     # biWidth, biHeight (bottom-up)
            1,        # biPlanes
            4,        # biBitCount (4-bit)
            0,        # biCompression = BI_RGB
            0,        # biSizeImage (0 OK for uncompressed)
            0, 0,     # biXPelsPerMeter, biYPelsPerMeter
            16, 0,    # biClrUsed = 16, biClrImportant = 0
        ))
        f.write(palette)
        f.write(pixel_data)
    
    print(f"  BMP: {os.path.basename(out_path)} ({w}x{h}, {file_size} bytes)")

def img_to_cur(img: Image.Image, out_path: str, hotspot_x: int, hotspot_y: int):
    """Convert RGBA image to .cur file (32-bit RGBA with PNG data)."""
    img = img.convert("RGBA")
    w, h = img.size
    assert w <= 256 and h <= 256
    
    png_buf = io.BytesIO()
    img.save(png_buf, format="PNG")
    png_data = png_buf.getvalue()
    
    # CUR header (6 bytes) + entry (16 bytes) + PNG
    entry_size = 16
    data_offset = 6 + entry_size
    
    with open(out_path, "wb") as f:
        # CUR header
        f.write(struct.pack("<HHH", 0, 2, 1))  # reserved, type=CURSOR, count=1
        # Entry
        f.write(struct.pack("<BBBBHHII",
            w if w < 256 else 0,  # width
            h if h < 256 else 0,  # height
            0,    # color count (0 = no palette / true color)
            0,    # reserved
            hotspot_x, hotspot_y,
            len(png_data),
            data_offset,
        ))
        f.write(png_data)
    
    print(f"  CUR: {os.path.basename(out_path)} ({w}x{h}, hotspot=({hotspot_x},{hotspot_y}), {len(png_data)} bytes)")

def img_to_ico(img: Image.Image, out_path: str, sizes=[16, 32, 48, 256]):
    """Convert RGBA image to multi-resolution .ico file."""
    png_blobs = []
    
    for s in sizes:
        resized = img.resize((s, s), Image.LANCZOS)
        buf = io.BytesIO()
        resized.save(buf, format="PNG")
        png_blobs.append(buf.getvalue())
    
    header_size = 6
    entry_size = 16
    data_start = header_size + len(sizes) * entry_size
    
    with open(out_path, "wb") as f:
        # ICO header
        f.write(struct.pack("<HHH", 0, 1, len(sizes)))  # reserved, type=ICON, count
        # Entries
        offset = data_start
        for i, (s, blob) in enumerate(zip(sizes, png_blobs)):
            f.write(struct.pack("<BBBBHHII",
                s if s < 256 else 0,  # width
                s if s < 256 else 0,  # height
                0, 0,    # no palette
                1,       # hotspot (ignored for ICO)
                32,      # bits per pixel
                len(blob),
                offset,
            ))
            offset += len(blob)
        # PNG data
        for blob in png_blobs:
            f.write(blob)
    
    print(f"  ICO: {os.path.basename(out_path)} (sizes: {sizes}, {offset} bytes)")

def main():
    print("Converting SVGs to Windows resources using resvg + Pillow...")
    
    # --- pin.bmp (32x32, 4-bit indexed) ---
    print("\n[pin.bmp]")
    img = svg_to_png(f"{RES}/pin.svg", 32)
    img_to_bmp_4bit(img, f"{RES}/pin.bmp")
    
    # --- placepin.cur (32x32, hotspot at needle tip) ---
    print("\n[placepin.cur]")
    img = svg_to_png(f"{RES}/placepin.svg", 32)
    img_to_cur(img, f"{RES}/placepin.cur", hotspot_x=18, hotspot_y=31)
    
    # --- removepin.cur (32x32, hotspot at needle tip) ---
    print("\n[removepin.cur]")
    img = svg_to_png(f"{RES}/removepin.svg", 32)
    img_to_cur(img, f"{RES}/removepin.cur", hotspot_x=18, hotspot_y=31)
    
    # --- app.ico (multi-resolution) ---
    print("\n[app.ico]")
    img = svg_to_png(f"{RES}/app.svg", 256)
    img_to_ico(img, f"{RES}/app.ico", sizes=[16, 32, 48, 256])
    
    # --- bullseye.cur ---
    print("\n[bullseye.cur] (keeping existing, OK)")
    
    print("\nDone!")

if __name__ == "__main__":
    main()
