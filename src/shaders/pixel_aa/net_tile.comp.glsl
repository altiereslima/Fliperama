// Rede Theme HD: uma convolução 3x3 com borda replicada, até 4 * QUADS canais
// de entrada e de saída, um bloco de 16x16 pixels por grupo.
//
// Porte para GLSL de `net_tile.comp.hlsl` (e de `net_tile24.comp.hlsl`, que é
// este arquivo com QUADS 6 e HALF) do Theme Hospital, com as mesmas contas:
// o bloco e a borda de um pixel vão para a memória do grupo uma vez (os canais
// de cada pixel de quatro em quatro, ou o RGBA8 empacotado na primeira
// camada), e os nove vizinhos de cada pixel são lidos de lá. Pesos como
// `W[tap * 4 * QUADS * QUADS + in * QUADS + out / 4][out % 4]`, os vieses
// depois das nove posições. Com HALF os canais entre as camadas ficam em
// float de 16 bits (na memória e no grupo), e as somas continuam em 32 bits.
//
// O Rust põe antes deste texto a linha `#version 430` e os `#define` de
// QUADS e, se for o caso, de HALF.

#define TAPS (4 * QUADS * QUADS)
#define SIDE 18

layout(local_size_x = 16, local_size_y = 16, local_size_z = 1) in;

#ifdef HALF
#define CELL uvec2
#else
#define CELL vec4
#endif

layout(std430, binding = 0) readonly buffer SrcBuf { CELL Src[]; };
layout(std430, binding = 1) readonly buffer RawBuf { uint Raw[]; };
layout(std430, binding = 2) writeonly buffer DstBuf { CELL Dst[]; };
layout(std430, binding = 3) readonly buffer WeightBuf { vec4 W[]; };

// x largura, y altura, z ReLU, w a origem é o RGBA8 do quadro.
uniform uvec4 u_words;

shared CELL T[SIDE * SIDE * QUADS];

#ifdef HALF
// Quatro canais de 16 bits em duas palavras (f16tof32 / f32tof16 do HLSL).
vec4 Unpack(uvec2 v) { return vec4(unpackHalf2x16(v.x), unpackHalf2x16(v.y)); }
uvec2 Pack(vec4 v) { return uvec2(packHalf2x16(v.xy), packHalf2x16(v.zw)); }
#else
vec4 Unpack(vec4 v) { return v; }
#endif

void main()
{
    uvec3 g = gl_WorkGroupID;
    uvec3 t = gl_LocalInvocationID;
    uint w = u_words.x, h = u_words.y;
    bool raw = u_words.w != 0u;
    int ox = int(g.x) * 16 - 1, oy = int(g.y) * 16 - 1;
    uint me = t.y * 16u + t.x;
    for (uint k = me; k < uint(SIDE * SIDE); k += 256u)
    {
        uint sx = uint(clamp(ox + int(k % uint(SIDE)), 0, int(w) - 1));
        uint sy = uint(clamp(oy + int(k / uint(SIDE)), 0, int(h) - 1));
        if (raw)
        {
            uint p = Raw[sy * w + sx];
            vec4 c = vec4(float(p & 0xffu), float((p >> 8) & 0xffu), float((p >> 16) & 0xffu), 0.0) / 255.0;
#ifdef HALF
            T[k * uint(QUADS)] = Pack(c);
#else
            T[k * uint(QUADS)] = c;
#endif
        }
        else
        {
            uint at = (sy * w + sx) * uint(QUADS);
            for (uint cq = 0u; cq < uint(QUADS); cq++)
                T[k * uint(QUADS) + cq] = Src[at + cq];
        }
    }
    memoryBarrierShared();
    barrier();
    uint x = g.x * 16u + t.x, y = g.y * 16u + t.y;
    if (x >= w || y >= h)
        return;
    vec4 acc[QUADS];
    for (uint q = 0u; q < uint(QUADS); q++)
        acc[q] = W[9u * uint(TAPS) + q];
    for (uint ky = 0u; ky < 3u; ky++)
    {
        for (uint kx = 0u; kx < 3u; kx++)
        {
            uint at = ((t.y + ky) * uint(SIDE) + t.x + kx) * uint(QUADS);
            uint tap = (ky * 3u + kx) * uint(TAPS);
            if (raw)
            {
                vec4 v = Unpack(T[at]);
                for (uint c = 0u; c < 3u; c++)
                    for (uint q = 0u; q < uint(QUADS); q++)
                        acc[q] += v[c] * W[tap + c * uint(QUADS) + q];
            }
            else
            {
                for (uint cq = 0u; cq < uint(QUADS); cq++)
                {
                    vec4 v = Unpack(T[at + cq]);
                    for (uint j = 0u; j < 4u; j++)
                        for (uint q = 0u; q < uint(QUADS); q++)
                            acc[q] += v[j] * W[tap + (cq * 4u + j) * uint(QUADS) + q];
                }
            }
        }
    }
    bool relu = u_words.z != 0u;
    uint i = y * w + x;
    for (uint q = 0u; q < uint(QUADS); q++)
    {
        vec4 r = relu ? max(acc[q], 0.0) : acc[q];
#ifdef HALF
        Dst[i * uint(QUADS) + q] = Pack(r);
#else
        Dst[i * uint(QUADS) + q] = r;
#endif
    }
}
