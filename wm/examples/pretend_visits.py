import ctypes
import subprocess
import sys
import time

SECONDS = 11
GAP = 0.05


def visit():
    x = ctypes.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = ctypes.c_void_p
    end = time.monotonic() + SECONDS
    while time.monotonic() < end:
        display = ctypes.c_void_p(x.XOpenDisplay(None))
        if not display:
            sys.exit(1)
        x.XSync(display, 0)
        x.XCloseDisplay(display)
        time.sleep(GAP)


if sys.argv[1] == "visit":
    visit()
else:
    result = subprocess.run([sys.executable, __file__, "visit"])
    with open(sys.argv[1], "w") as report:
        report.write(str(result.returncode))
