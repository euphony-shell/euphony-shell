#version 300 es
precision highp float;

uniform sampler2D tex;
uniform vec2 grow;
uniform vec2 most;
uniform vec2 near;
out vec4 color;

vec4 at(vec2 place) {
    return texture(tex, min(place, most));
}

void main() {
    vec2 place = gl_FragCoord.xy * grow;
    vec4 sum = at(place) * 4.0;
    sum += at(place - near) + at(place + near);
    sum += at(place + vec2(near.x, -near.y)) + at(place + vec2(-near.x, near.y));
    color = sum / 8.0;
}
