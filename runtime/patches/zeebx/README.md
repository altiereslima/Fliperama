# Zeebx para o Fliperama

Base: branch `development` do [Zeebx](https://github.com/ZeebxTeam/zeebx-emu),
commit upstream `8c560f39e5b4d08b3dec8517f71125bc083342d3` (depois da 0.8.0).

Aplique o patch a essa revisão e compile no Windows x64:

```powershell
git apply fliperama.patch
cargo build --release --locked -p zeebx-libretro
python tools/verify_core.py target/release/zeebx_libretro.dll
```

O patch reúne os ajustes do Fliperama no núcleo libretro:

- apresenta as superfícies escaladas por `EGL_QUALCOMM_surface_scale` no tamanho anunciado ao frontend (enquadramento do Quake com OpenGL);
- descarta o silêncio de preenchimento dos buffers de efeito do Quake, liberando os canais para os disparos seguidos soarem;
- reduz o quadro renderizado em alta resolução ao tamanho anunciado, preservando o enquadramento, e entrega a resolução ampliada aos frontends que aceitam o quadro maior;
- reinicia a referência de tempo ao retomar a emulação.

Antes de publicar a DLL, os caminhos locais de compilação embutidos nela são trocados por
`C:\build_…` do mesmo tamanho.

A DLL fica em `runtime/cores`. Os avisos e a licença ficam em `runtime/licenses/zeebx`.
