#version 330 core
// Pixel AA, em GLSL para o Fliperama.
//
// De "Pixel AA" v1.10 por fishku, Copyright (C) 2023-2025, domínio público
// (CC0): libretro/glsl-shaders, revisão
// a1d856bfb3ce11d281540fd0729efb205ed9d161,
// pixel-art-scaling/shaders/pixel_aa/pixel_aa_single_pass.glsl.
// Inspirado em https://www.shadertoy.com/view/MlB3D3 de d7samurai e
// https://www.youtube.com/watch?v=d6tp43wZqps de t3ssel8r.
//
// Mesmas contas do porte em HLSL do Theme Hospital (`pixel_aa.frag.hlsl`):
// as somas da parte de vértices ficam aqui, a partir dos tamanhos dados como
// uniformes; só o caminho comum (o de subpixel vem desligado); os texels são
// lidos com texelFetch, presos à imagem, como as amostras nos centros dos
// texels do original os leem. `lerp` como o DXC o calcula: x + s * (y - x).

in vec2 v_uv;
out vec4 o;

uniform sampler2D u_tex;
// O tamanho da imagem em texels e o tamanho em que ela é desenhada em pixels.
uniform vec2 texture_size;
uniform vec2 output_size;
// PIX_AA_SHARP: 1.5 por padrão.
uniform float sharpness;
// 1 quando a textura guarda a imagem com a primeira linha embaixo.
uniform int u_rows_flipped;

// Como smoothstep, com uma inclinação escolhida em x = 0.5.
vec2 slopestep(vec2 edge0, vec2 edge1, vec2 x, float slope) {
    x = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    vec2 s = sign(x - 0.5);
    vec2 o = (1.0 + s) * 0.5;
    return o - 0.5 * s * pow(2.0 * (o - s * x), vec2(slope));
}

vec3 to_lin(vec3 x) { return pow(x, vec3(2.2)); }
vec3 to_srgb(vec3 x) { return pow(x, vec3(1.0 / 2.2)); }
vec3 lerp3(vec3 a, vec3 b, float s) { return a + s * (b - a); }

vec3 texel(vec2 at) {
    ivec2 last = ivec2(texture_size) - 1;
    ivec2 p = clamp(ivec2(floor(at)), ivec2(0, 0), last);
    if (u_rows_flipped == 1) p.y = last.y - p.y;
    return texelFetch(u_tex, p, 0).rgb;
}

void main() {
    // calculate_pixel_aa_params.
    vec2 tx_per_px = texture_size / output_size;
    float sharpness_upper = min(1.0, sharpness);
    vec2 trans_lb = sharpness_upper * (0.5 - 0.5 * tx_per_px);
    vec2 trans_ub = 1.0 - sharpness_upper * (1.0 - (0.5 + 0.5 * tx_per_px));
    float trans_slope = max(1.0, sharpness);

    // pixel_aa_gamma.
    vec2 tx_coord = v_uv * texture_size;
    vec2 period = floor(tx_coord - 0.5);
    vec2 phase = tx_coord - 0.5 - period;
    vec2 offset = slopestep(trans_lb, trans_ub, phase, trans_slope);
    vec3 colour = to_srgb(lerp3(
        lerp3(to_lin(texel(period + 0.5)), to_lin(texel(period + vec2(1.5, 0.5))), offset.x),
        lerp3(to_lin(texel(period + vec2(0.5, 1.5))), to_lin(texel(period + 1.5)), offset.x),
        offset.y));
    o = vec4(colour, 1.0);
}
