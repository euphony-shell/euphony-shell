import ctypes
import struct
import subprocess
import sys

sdl = ctypes.CDLL("libSDL2-2.0.so.0")
x = ctypes.CDLL("libX11.so.6")
sdl.SDL_SetHint(b"SDL_FRAMEBUFFER_ACCELERATION", b"0")
sdl.SDL_CreateWindow.restype = ctypes.c_void_p
sdl.SDL_GetWindowSurface.restype = ctypes.c_void_p
sdl.SDL_CreateWindow.argtypes = [ctypes.c_char_p] + [ctypes.c_int] * 4 + [ctypes.c_uint32]
for name in ["GetWindowSurface", "UpdateWindowSurface", "ShowWindow"]:
    getattr(sdl, f"SDL_{name}").argtypes = [ctypes.c_void_p]
sdl.SDL_FillRect.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32]
sdl.SDL_GetWindowWMInfo.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
x.XSetTransientForHint.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong]

HIDDEN, BORDERLESS, UTILITY = 0x8, 0x10, 0x20000
CENTERED = 0x2FFF0000
MOVED, EXPOSED = 4, 3
QUIT, WINDOW, KEY_DOWN, MOTION = 0x100, 0x200, 0x300, 0x400
INSET = (100, 80)
LETTER_S = 22

notes = sys.argv[1]
parent = int(sys.argv[2]) if len(sys.argv) > 2 else None
if sdl.SDL_Init(0x20) != 0:
    sys.exit("SDL cannot start")


def names(window):
    info = ctypes.create_string_buffer(128)
    info[0] = 2
    sdl.SDL_GetWindowWMInfo(window, info)
    return struct.unpack_from("PL", info, 8)


def paint():
    surface = sdl.SDL_GetWindowSurface(window)
    sdl.SDL_FillRect(surface, None, 0x305070 if parent else 0x702020)
    sdl.SDL_UpdateWindowSurface(window)


def report():
    with open(notes, "w") as file:
        file.write(f"{keys} {turned}")


game = None
if parent:
    left, top = int(sys.argv[3]) + INSET[0], int(sys.argv[4]) + INSET[1]
    look = HIDDEN | BORDERLESS | UTILITY
    window = sdl.SDL_CreateWindow(b"inlaid game", left, top, 400, 300, look)
    display, name = names(window)
    x.XSetTransientForHint(display, name, parent)
    sdl.SDL_ShowWindow(window)
    sdl.SDL_SetRelativeMouseMode(1)
else:
    window = sdl.SDL_CreateWindow(b"pretend editor", CENTERED, CENTERED, 900, 600, 4)

keys, turned = 0, 0
paint()
report()
event = ctypes.create_string_buffer(128)
while sdl.SDL_WaitEvent(event):
    kind = struct.unpack_from("I", event)[0]
    if kind == QUIT:
        break
    if kind == WINDOW and event.raw[12] == EXPOSED:
        paint()
    if kind == WINDOW and event.raw[12] == MOVED and not parent and not game:
        corner = map(str, struct.unpack_from("ii", event, 16))
        command = [sys.executable, sys.argv[0], f"{notes}.game", str(names(window)[1])]
        game = subprocess.Popen([*command, *corner])
    if kind == MOTION:
        turned += struct.unpack_from("i", event, 28)[0]
        report()
    if kind == KEY_DOWN and struct.unpack_from("i", event, 16)[0] == LETTER_S:
        keys += 1
        report()
