import shutil, os

base = os.path.dirname(os.path.abspath(__file__))
parent = os.path.dirname(base)

files = ["app.ico", "pin.bmp", "bullseye.cur", "placepin.cur", "removepin.cur"]
for f in files:
    src = os.path.join(parent, "res", f)
    dst = os.path.join(base, "resources", f)
    shutil.copy2(src, dst)
    print(f"copied {f}")
