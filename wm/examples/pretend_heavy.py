import ctypes
import sys

sdl = ctypes.CDLL("libSDL2-2.0.so.0")
gl = ctypes.CDLL("libGLESv2.so.2")
sdl.SDL_CreateWindow.restype = ctypes.c_void_p
sdl.SDL_CreateWindow.argtypes = [ctypes.c_char_p] + [ctypes.c_int] * 4 + [ctypes.c_uint32]
sdl.SDL_GL_CreateContext.restype = ctypes.c_void_p
sdl.SDL_GL_CreateContext.argtypes = [ctypes.c_void_p]
sdl.SDL_GL_SwapWindow.argtypes = [ctypes.c_void_p]
gl.glUniform1f.argtypes = [ctypes.c_int, ctypes.c_float]

CENTERED = 0x2FFF0000
OPENGL = 2
QUIT = 0x100
PROFILE, MAJOR, ES = 21, 17, 4
VERTEX, FRAGMENT = 0x8B31, 0x8B30
FLOAT, TRIANGLES, SCISSOR = 0x1406, 4, 0x0C11
STRIPS = 60

CORNERS = b"attribute vec2 at; void main() { gl_Position = vec4(at, 0.0, 1.0); }"
WORK = b"""precision highp float;
uniform float turn;
void main() {
    float sum = turn;
    for (int i = 0; i < ROUNDS; i++) sum = fract(sin(sum + gl_FragCoord.x * 0.01) * 43.7 + gl_FragCoord.y);
    gl_FragColor = vec4(sum, 0.4, 0.6, 1.0);
}""".replace(b"ROUNDS", sys.argv[1].encode())

if sdl.SDL_Init(0x20) != 0:
    sys.exit("SDL cannot start")
sdl.SDL_GL_SetAttribute(PROFILE, ES)
sdl.SDL_GL_SetAttribute(MAJOR, 2)
window = sdl.SDL_CreateWindow(b"pretend heavy", CENTERED, CENTERED, 800, 600, OPENGL)
if not sdl.SDL_GL_CreateContext(window):
    sys.exit("no OpenGL")

program = gl.glCreateProgram()
for kind, source in ((VERTEX, CORNERS), (FRAGMENT, WORK)):
    shader = gl.glCreateShader(kind)
    gl.glShaderSource(shader, 1, ctypes.byref(ctypes.c_char_p(source)), None)
    gl.glCompileShader(shader)
    gl.glAttachShader(program, shader)
gl.glBindAttribLocation(program, 0, b"at")
gl.glLinkProgram(program)
gl.glUseProgram(program)
gl.glEnable(SCISSOR)
corners = (ctypes.c_float * 6)(-1, -1, 3, -1, -1, 3)
gl.glEnableVertexAttribArray(0)
gl.glVertexAttribPointer(0, 2, FLOAT, 0, 0, corners)
turn = gl.glGetUniformLocation(program, b"turn")

event = ctypes.create_string_buffer(128)
frame = 0
while True:
    while sdl.SDL_PollEvent(event):
        if int.from_bytes(event.raw[:4], "little") == QUIT:
            sys.exit()
    frame += 1
    gl.glUniform1f(turn, frame * 0.01)
    for strip in range(STRIPS):
        gl.glScissor(0, strip * 600 // STRIPS, 800, 600 // STRIPS)
        gl.glDrawArrays(TRIANGLES, 0, 3)
    sdl.SDL_GL_SwapWindow(window)
