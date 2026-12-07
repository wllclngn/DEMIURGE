#version 100

// DSR's downscale where a [[display]] entry asks for `filter = "nearest"`:
// Each of the panel's pixels takes the one rendered texel its center falls
// in, read at that texel's own center so the texture's filter blends
// nothing into it.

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

// The source texture's size in texels.
uniform vec2 size;

void main() {
    // At an even multiplier a pixel's center lies on the line between two
    // texels, where the rounding of each triangle's interpolation would
    // pick now one and now the other: A sixteenth of a texel past it, the
    // same one is taken throughout.
    vec4 color = texture2D(tex, (floor(v_coords * size + 0.0625) + 0.5) / size);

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
