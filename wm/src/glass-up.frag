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
    vec4 sum = at(place + vec2(near.x * 2.0, 0.0)) + at(place - vec2(near.x * 2.0, 0.0));
    sum += at(place + vec2(0.0, near.y * 2.0)) + at(place - vec2(0.0, near.y * 2.0));
    sum += 2.0 * (at(place - near) + at(place + near));
    sum += 2.0 * (at(place + vec2(near.x, -near.y)) + at(place + vec2(-near.x, near.y)));
    color = sum / 12.0;
}
