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
uniform float frost;
uniform vec2 ears[4];
out vec4 color;

float away_from(vec2 place, vec4 shape, float turn) {
    vec2 middle = shape.zw * 0.5;
    vec2 beyond = abs(place - shape.xy - middle) - middle + turn;
    return min(max(beyond.x, beyond.y), 0.0) + length(max(beyond, 0.0)) - turn;
}

float flowing(vec2 place, int index, float away) {
    float turn = ears[index].x;
    if (turn <= 0.0)
        return away;
    vec4 shape = boxes[index];
    float under = place.y - ears[index].y;
    float aside = abs(place.x - shape.x - shape.z * 0.5) - shape.z * 0.5 - turn;
    float both = max(turn, min(away, under)) - length(max(turn - vec2(away, under), 0.0));
    return min(away, max(both, aside));
}

float edge(vec2 place) {
    float nearest = flowing(place, 0, away_from(place, boxes[0], bends[0]));
    for (int index = 1; index < count; index++)
        nearest = min(nearest, flowing(place, index, away_from(place, boxes[index], bends[index])));
    return nearest;
}

vec2 part(vec2 place, int index) {
    vec4 shape = boxes[index];
    float small = min(shape.z, shape.w) * 0.5;
    if (shape.y <= 0.0)
        shape += vec4(0.0, -shape.w, 0.0, shape.w);
    return vec2(flowing(place, index, away_from(place, shape, bends[index])), small);
}

float stillness(vec2 place) {
    float still = 1.0;
    for (int index = 0; index < count; index++) {
        float turn = ears[index].x;
        if (turn <= 0.0)
            continue;
        vec4 shape = boxes[index];
        vec2 corner = vec2(abs(place.x - shape.x - shape.z * 0.5) - shape.z * 0.5,
                           place.y - ears[index].y);
        still *= smoothstep(turn, turn * 3.0, length(corner));
    }
    return still;
}

vec2 join(vec2 one, vec2 other) {
    if (max(one.x, other.x) >= 0.0)
        return one.x < other.x ? one : other;
    vec2 deep = vec2(one.x * one.x, other.x * other.x);
    float both = deep.x + deep.y;
    return vec2(-sqrt(both), (one.y * deep.x + other.y * deep.y) / both);
}

vec2 body(vec2 place) {
    vec2 joined = part(place, 0);
    for (int index = 1; index < count; index++)
        joined = join(joined, part(place, index));
    return joined;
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
    float shown = clamp(0.5 - edge(place), 0.0, 1.0);
#ifdef FADED
    shown *= ink(place);
#endif
    if (shown <= 0.0)
        discard;

    vec2 lean = vec2(0.0);
    vec2 away = vec2(0.0);
    float near = 0.0;
    float line = 0.0;
    if (liquid > 0.0) {
        lean = vec2(body(place + vec2(1.0, 0.0)).x - body(place - vec2(1.0, 0.0)).x,
                    body(place + vec2(0.0, 1.0)).x - body(place - vec2(0.0, 1.0)).x);
        lean /= max(length(lean), 0.0001);
        vec2 within = body(place);
        float depth = within.x;
        float small = within.y;
        float rim = min(46.0 * unit, small * 0.95);
        near = clamp(1.0 + depth / rim, 0.0, 1.0) * stillness(place);
        float bend = (1.0 - sqrt(max(1.0 - near * near, 0.0))) * liquid;
        away = lean * bend * min(120.0 * unit, small * 1.7);
        line = smoothstep(-1.6 * unit, -0.4 * unit, depth);
    }
#endif

    vec3 seen = vec3(0.0);
    float crisp = liquid * (1.0 - frost * (1.0 - near * near * near * near));
    if (crisp < 1.0)
        seen += behind(soft, place - away) * (1.0 - crisp);
    if (crisp > 0.0)
        seen += crisp * vec3(behind(clear, place - away * 1.05).r,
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
