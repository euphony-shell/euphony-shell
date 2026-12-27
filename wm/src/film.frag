#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
uniform vec2 corner;
uniform vec2 screen;
uniform float height;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

vec3 seen(vec2 place) {
    return texture2D(tex, (corner + place) / screen).rgb;
}

float light(vec3 color) {
    return dot(color, vec3(0.2126, 0.7152, 0.0722));
}

float bright(vec2 place) {
    return (16.0 + 219.0 * light(seen(place))) / 255.0;
}

vec2 hue(vec2 place) {
    vec3 color = seen(place);
    vec2 away = (color.br - light(color)) / vec2(1.8556, 1.5748);
    return (128.0 + 224.0 * away) / 255.0;
}

void main() {
    vec2 spot = floor(gl_FragCoord.xy);
    float left = spot.x * 4.0;
    if (spot.y < height) {
        float middle = spot.y + 0.5;
        gl_FragColor = vec4(
            bright(vec2(left + 0.5, middle)),
            bright(vec2(left + 1.5, middle)),
            bright(vec2(left + 2.5, middle)),
            bright(vec2(left + 3.5, middle)));
    } else {
        float middle = (spot.y - height) * 2.0 + 1.0;
        gl_FragColor = vec4(
            hue(vec2(left + 1.0, middle)),
            hue(vec2(left + 3.0, middle)));
    }
}
