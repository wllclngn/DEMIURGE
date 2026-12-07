#version 100

// DSR's downscale, one axis per pass: Lanczos-3, its kernel stretched by
// the pass's ratio so it filters what the smaller image cannot hold. The
// first pass narrows the offscreen scene to the panel's width, the second
// shortens that to its height.

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// The source texture's size in texels, the axis this pass filters, and how
// many source texels each output pixel spans along it.
uniform vec2 size;
uniform vec2 axis;
uniform float ratio;

const float PI = 3.14159265358979;
// Lanczos-3 at a ratio of up to 4 spans 24 texels.
const int TAPS = 25;

float lanczos3(float x) {
    if (abs(x) < 1e-4) {
        return 1.0;
    }
    if (abs(x) >= 3.0) {
        return 0.0;
    }
    float p = PI * x;
    return 3.0 * sin(p) * sin(p / 3.0) / (p * p);
}

void main() {
    float stretch = max(ratio, 1.0);
    // The output pixel's center, in source texels along the axis.
    float at = dot(v_coords * size, axis) - 0.5;
    float reach = 3.0 * stretch;
    float first = floor(at - reach) + 1.0;
    vec2 texel_step = axis / size;
    // A tap past the texture's edge reads the edge's own texel: The texture
    // repeats, and would hand it the far edge's.
    float last = dot(size, axis) - 1.0;

    vec4 sum = vec4(0.0);
    float weights = 0.0;
    for (int i = 0; i < TAPS; i++) {
        float texel = first + float(i);
        if (texel > at + reach) {
            break;
        }
        float w = lanczos3((at - texel) / stretch);
        sum += w * texture2D(tex, v_coords + texel_step * (clamp(texel, 0.0, last) - at));
        weights += w;
    }
    // The lobes below zero overshoot an edge; what overshoots past black or
    // white is clipped.
    vec4 color = clamp(sum / weights, 0.0, 1.0);

#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0) * alpha;
#else
    color = color * alpha;
#endif

#if defined(DEBUG_FLAGS)
    if (tint == 1.0) {
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
    }
#endif

    gl_FragColor = color;
}
