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
uniform vec4 clip;
uniform float radius;
uniform float line;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif

    vec2 middle = clip.zw * 0.5;
    vec2 beyond = abs(gl_FragCoord.xy - clip.xy - middle) - middle + radius;
    float edge = min(max(beyond.x, beyond.y), 0.0) + length(max(beyond, 0.0)) - radius;
    float shown = clamp(0.5 - edge, 0.0, 1.0);
    if (line > 0.0)
        shown *= clamp(edge + line + 0.5, 0.0, 1.0);

    gl_FragColor = color * alpha * shown;
}
