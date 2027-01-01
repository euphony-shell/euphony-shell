precision highp float;

uniform sampler2D clear;
uniform sampler2D soft;
uniform vec4 area;
uniform vec2 grow;
uniform vec2 most;
uniform vec4 boxes[4];
uniform float bends[4];
uniform int count;
uniform float unit;
uniform float liquid;
uniform float alpha;
uniform vec3 base;
uniform sampler2D mask;
uniform vec4 seat;
uniform float full;
out vec4 color;

float box(vec2 place, int index) {
    vec2 middle = boxes[index].zw * 0.5;
    vec2 beyond = abs(place - boxes[index].xy - middle) - middle + bends[index];
    return min(max(beyond.x, beyond.y), 0.0) + length(max(beyond, 0.0)) - bends[index];
}

float edge(vec2 place) {
    float nearest = box(place, 0);
    for (int index = 1; index < count; index++)
        nearest = min(nearest, box(place, index));
    return nearest;
}

float thickness(vec2 place) {
    float nearest = box(place, 0);
    vec2 size = boxes[0].zw;
    for (int index = 1; index < count; index++) {
        float other = box(place, index);
        if (other < nearest) {
            nearest = other;
            size = boxes[index].zw;
        }
    }
    return min(size.x, size.y) * 0.5;
}

float ink(vec2 place) {
    return min(texture(mask, (place - seat.xy) / seat.zw).a * full, 1.0);
}

vec3 behind(sampler2D picture, vec2 place) {
    return texture(picture, clamp((place - area.xy) * grow, vec2(0.0), most)).rgb;
}

void main() {
    vec2 place = gl_FragCoord.xy;
#ifdef DRAWN
    float shown = ink(place) * clamp(0.5 - edge(place), 0.0, 1.0);
    if (shown <= 0.0)
        discard;

    vec2 lean = vec2(0.0);
    float around_it = 0.0;
    float rim_ink = 0.0;
    for (int step = 0; step < 8; step++) {
        float turn = float(step) * 0.785398;
        vec2 way = vec2(cos(turn), sin(turn));
        float close = ink(place + way * 1.6 * unit);
        float middle = ink(place + way * 6.0 * unit);
        float wide = ink(place + way * 13.0 * unit);
        lean -= way * (close + middle + wide);
        around_it += middle + wide;
        rim_ink += close;
    }
    lean /= max(length(lean), 0.0001);
    float near = clamp(2.0 - around_it / 8.0, 0.0, 1.0);
    float line = clamp(2.0 - rim_ink / 4.0, 0.0, 1.0);
    float bend = (1.0 - sqrt(max(1.0 - near * near, 0.0))) * liquid;
    vec2 away = lean * bend * 56.0 * unit;
#else
    float depth = edge(place);
    float shown = clamp(0.5 - depth, 0.0, 1.0);
#ifdef FADED
    shown *= ink(place);
#endif
    if (shown <= 0.0)
        discard;

    vec2 lean = vec2(edge(place + vec2(1.0, 0.0)) - edge(place - vec2(1.0, 0.0)),
                     edge(place + vec2(0.0, 1.0)) - edge(place - vec2(0.0, 1.0)));
    lean /= max(length(lean), 0.0001);
    float small = thickness(place);
    float rim = min(46.0 * unit, small * 0.95);
    float near = clamp(1.0 + depth / rim, 0.0, 1.0);
    float bend = (1.0 - sqrt(max(1.0 - near * near, 0.0))) * liquid;
    vec2 away = lean * bend * min(120.0 * unit, small * 1.7);
    float line = smoothstep(-1.6 * unit, -0.4 * unit, depth);
#endif

    vec3 seen = vec3(0.0);
    if (liquid < 1.0)
        seen += behind(soft, place) * (1.0 - liquid);
    if (liquid > 0.0)
        seen += liquid * vec3(behind(clear, place - away * 1.05).r,
                              behind(clear, place - away).g,
                              behind(clear, place - away * 0.95).b);

    float light = dot(seen, vec3(0.299, 0.587, 0.114));
    seen = clamp(mix(vec3(light), seen, mix(1.45, 1.22, liquid)), 0.0, 1.0);
    bool dark = dot(base, vec3(0.299, 0.587, 0.114)) < 0.5;
    float against = dark ? light : 1.0 - light;
    float calm = mix(smoothstep(0.45, 0.95, against) * 0.4,
                     smoothstep(0.6, 1.0, against) * 0.3, liquid);
    seen = mix(seen, base, calm);

    if (liquid > 0.0) {
        vec3 around = behind(clear, place + lean * 22.0 * unit);
        vec3 caught = around * (line * 0.55 + near * near * near * near * 0.16) * liquid;
        seen = 1.0 - (1.0 - seen) * (1.0 - caught);
    }
    color = vec4(seen, 1.0) * shown * alpha;
}
