// Rede Theme HD, a imagem 2x reduzida de volta ao tamanho do quadro, para o
// Pixel AA.
//
// Porte para GLSL de `net_out.comp.hlsl` com BOX (`net_box.comp.hlsl` e
// `net_box24.comp.hlsl`) do Theme Hospital, com as mesmas contas: cada pixel
// da imagem 2x é a ampliação bilinear (centros de meio pixel) mais a correção
// da rede para aquele subpixel (pixel shuffle de 12 canais), presa entre os
// 2x2 pixels da fonte em volta dele e arredondada para 8 bits; cada pixel da
// saída é a média dos seus quatro, arredondada (`(soma + 2) / 4`).
//
// O Rust põe antes deste texto a linha `#version 430` e os `#define` de
// QUADS e, se for o caso, de HALF.

layout(local_size_x = 16, local_size_y = 16, local_size_z = 1) in;

layout(std430, binding = 1) readonly buffer RawBuf { uint Raw[]; };
#ifdef HALF
// Os canais em float de 16 bits, dois por palavra (`net_tile.comp.glsl`).
layout(std430, binding = 0) readonly buffer ResBuf { uint Res[]; };
float Channel(uint c) { uint v = Res[c >> 1]; return unpackHalf2x16((c & 1u) != 0u ? v >> 16 : v).x; }
#else
layout(std430, binding = 0) readonly buffer ResBuf { float Res[]; };
float Channel(uint c) { return Res[c]; }
#endif
layout(rgba8, binding = 0) writeonly uniform image2D Out;

// x largura, y altura do quadro.
uniform uvec4 u_words;

// `lerp` do HLSL, como o DXC o calcula: x + s * (y - x).
vec3 Lerp(vec3 a, vec3 b, float s) { return a + s * (b - a); }

vec3 Px(int x, int y, uint w, uint h)
{
    uint p = Raw[uint(clamp(y, 0, int(h) - 1)) * w + uint(clamp(x, 0, int(w) - 1))];
    return vec3(float(p & 0xffu), float((p >> 8) & 0xffu), float((p >> 16) & 0xffu)) / 255.0;
}

// Um pixel (X, Y) da imagem 2x, em passos de 8 bits (0..255).
vec3 Sub(uint X, uint Y, uint w, uint h)
{
    uint x = X >> 1, y = Y >> 1, a = X & 1u, b = Y & 1u;
    float fx = (float(X) + 0.5) * 0.5 - 0.5, fy = (float(Y) + 0.5) * 0.5 - 0.5;
    int x0 = int(floor(fx)), y0 = int(floor(fy));
    float u = fx - float(x0), v = fy - float(y0);
    vec3 p00 = Px(x0, y0, w, h), p10 = Px(x0 + 1, y0, w, h);
    vec3 p01 = Px(x0, y0 + 1, w, h), p11 = Px(x0 + 1, y0 + 1, w, h);
    vec3 up = Lerp(Lerp(p00, p10, u), Lerp(p01, p11, u), v);
    // A janela 2x2 da fonte: linhas y-1+b..y+b, colunas x-1+a..x+a.
    int cx = int(x) - 1 + int(a), cy = int(y) - 1 + int(b);
    vec3 q00 = Px(cx, cy, w, h), q10 = Px(cx + 1, cy, w, h), q01 = Px(cx, cy + 1, w, h), q11 = Px(cx + 1, cy + 1, w, h);
    vec3 lo = min(min(q00, q10), min(q01, q11)), hi = max(max(q00, q10), max(q01, q11));
    // Os 12 primeiros canais do espaço do pixel.
    uint base = (y * w + x) * uint(QUADS) * 4u + b * 2u + a;
    vec3 r = vec3(Channel(base), Channel(base + 4u), Channel(base + 8u));
    vec3 z = clamp(up + r, lo, hi);
    // `round` do HLSL arredonda o meio para o par.
    return roundEven(clamp(z, 0.0, 1.0) * 255.0);
}

void main()
{
    uint w = u_words.x, h = u_words.y;
    uint x = gl_GlobalInvocationID.x, y = gl_GlobalInvocationID.y;
    if (x >= w || y >= h)
        return;
    vec3 s = Sub(2u * x, 2u * y, w, h) + Sub(2u * x + 1u, 2u * y, w, h) + Sub(2u * x, 2u * y + 1u, w, h) + Sub(2u * x + 1u, 2u * y + 1u, w, h);
    imageStore(Out, ivec2(x, y), vec4(floor((s + 2.0) * 0.25) / 255.0, 1.0));
}
