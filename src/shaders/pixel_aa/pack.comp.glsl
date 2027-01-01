#version 430
// Copia o quadro da textura do Fliperama para o buffer RGBA8 empacotado que a
// rede lê (`Raw`, um pixel por palavra: R nos 8 bits de baixo), com a primeira
// linha no topo. É o envio do quadro do Theme Hospital, feito na placa: a
// textura RGBA8 guarda os mesmos bytes, recuperados exatos com `roundEven`.

layout(local_size_x = 16, local_size_y = 16, local_size_z = 1) in;

layout(std430, binding = 1) writeonly buffer RawBuf { uint Raw[]; };
uniform sampler2D u_src;
// x largura, y altura do quadro, z 1 quando a textura tem a origem embaixo.
uniform uvec4 u_words;

void main()
{
    uint w = u_words.x, h = u_words.y;
    uint x = gl_GlobalInvocationID.x, y = gl_GlobalInvocationID.y;
    if (x >= w || y >= h)
        return;
    uint sy = u_words.z != 0u ? h - 1u - y : y;
    uvec3 c = uvec3(roundEven(clamp(texelFetch(u_src, ivec2(x, sy), 0).rgb, 0.0, 1.0) * 255.0));
    Raw[y * w + x] = c.r | (c.g << 8) | (c.b << 16) | (255u << 24);
}
