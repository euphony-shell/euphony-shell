import ctypes
import struct
import sys

sdl = ctypes.CDLL("libSDL2-2.0.so.0")
sdl.SDL_CreateWindow.restype = ctypes.c_void_p
sdl.SDL_GetWindowSurface.restype = ctypes.c_void_p
sdl.SDL_CreateWindow.argtypes = [ctypes.c_char_p] + [ctypes.c_int] * 4 + [ctypes.c_uint32]
sdl.SDL_GetWindowSurface.argtypes = [ctypes.c_void_p]
sdl.SDL_FillRect.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32]
sdl.SDL_UpdateWindowSurface.argtypes = [ctypes.c_void_p]
sdl.SDL_SetWindowMouseGrab.argtypes = [ctypes.c_void_p, ctypes.c_int]

CENTERED = 0x2FFF0000
EXPOSED = 3
QUIT, WINDOW, KEY_DOWN, MOTION = 0x100, 0x200, 0x300, 0x400

if sdl.SDL_Init(0x20) != 0:
    sys.exit("SDL cannot start")
window = sdl.SDL_CreateWindow(b"pretend game", CENTERED, CENTERED, 640, 480, 4)


def paint():
    surface = sdl.SDL_GetWindowSurface(window)
    sdl.SDL_FillRect(surface, None, 0x305070)
    sdl.SDL_UpdateWindowSurface(window)


def report():
    with open(sys.argv[1], "w") as file:
        file.write(f"{mode} {turned}")


mode, turned = 0, 0
paint()
sdl.SDL_SetRelativeMouseMode(1)
report()
event = ctypes.create_string_buffer(128)
while sdl.SDL_WaitEvent(event):
    kind = struct.unpack_from("I", event)[0]
    if kind == QUIT:
        break
    if kind == WINDOW and event.raw[12] == EXPOSED:
        paint()
    if kind == MOTION:
        turned += struct.unpack_from("i", event, 28)[0]
        report()
    if kind == KEY_DOWN:
        mode += 1
        sdl.SDL_SetRelativeMouseMode(0)
        sdl.SDL_SetWindowMouseGrab(window, int(mode == 1))
        report()
