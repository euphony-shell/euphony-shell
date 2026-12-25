import ctypes
import sys
import time

x = ctypes.CDLL("libX11.so.6")
x.XOpenDisplay.restype = ctypes.c_void_p
x.XInternAtom.restype = ctypes.c_ulong
x.XDefaultRootWindow.restype = ctypes.c_ulong
x.XCreateSimpleWindow.restype = ctypes.c_ulong


class Attributes(ctypes.Structure):
    _fields_ = [
        ("before", ctypes.c_ulong * 11),
        ("override", ctypes.c_int),
        ("after", ctypes.c_ulong * 2),
    ]


class Event(ctypes.Union):
    _fields_ = [("kind", ctypes.c_int), ("longs", ctypes.c_long * 24)]


OVERRIDE = 1 << 9
STRUCTURE = 1 << 17
CONFIGURED = 22
SCREEN = (1920, 1080)

display = ctypes.c_void_p(x.XOpenDisplay(None))
root = ctypes.c_ulong(x.XDefaultRootWindow(display))
kind = sys.argv[1]


def atom(name):
    return ctypes.c_ulong(x.XInternAtom(display, name.encode(), 0))


def put(name, form, values):
    data = (ctypes.c_long * len(values))(*values)
    x.XChangeProperty(display, window, atom(name), atom(form), 32, 0, data, len(values))


def override(on):
    attributes = Attributes(override=int(on))
    x.XChangeWindowAttributes(
        display, window, ctypes.c_ulong(OVERRIDE), ctypes.byref(attributes)
    )


place = {"game": (0, 0, *SCREEN), "note": (10, 10, 50, 50), "late": (0, 0, 300, 200)}
window = ctypes.c_ulong(
    x.XCreateSimpleWindow(
        display, root, *place[kind], 0, ctypes.c_ulong(0), ctypes.c_ulong(0x305070)
    )
)
x.XStoreName(display, window, kind.encode())
x.XSelectInput(display, window, ctypes.c_long(STRUCTURE))
put("_MOTIF_WM_HINTS", "_MOTIF_WM_HINTS", [2, 0, 0, 0, 0])

if kind == "note":
    note = atom("_NET_WM_WINDOW_TYPE_UTILITY").value
    put("_NET_WM_WINDOW_TYPE", "ATOM", [note])
    x.XMoveWindow(display, window, 2200, 700)
    x.XResizeWindow(display, window, 283, 90)
    x.XMapWindow(display, window)
    x.XFlush(display)
    time.sleep(2)
    sys.exit()

if kind == "late":
    override(True)
    x.XMapWindow(display, window)
    x.XSync(display, 0)
    time.sleep(0.3)
    x.XWithdrawWindow(display, window, 0)
    override(False)
    x.XMoveResizeWindow(display, window, 0, 0, *SCREEN)
    x.XSync(display, 0)
    time.sleep(0.3)

x.XMapWindow(display, window)
x.XFlush(display)
event = Event()
managed = True
while True:
    x.XNextEvent(display, ctypes.byref(event))
    if event.kind != CONFIGURED or kind != "game" or not managed:
        continue
    size = ctypes.cast(ctypes.byref(event), ctypes.POINTER(ctypes.c_int))[14:16]
    if tuple(size) != SCREEN:
        managed = False
        x.XWithdrawWindow(display, window, 0)
        override(True)
        x.XMapWindow(display, window)
        x.XFlush(display)
