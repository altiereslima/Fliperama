# Zeebx para o Fliperama

Base [Zeebx 0.7.0](https://github.com/ZeebxTeam/zeebx-emu/releases/tag/v0.7.0),
commit upstream `8a802c3087970b58db8a44a6a1224685fb43bc27`.

Aplique os patches a essa revisão e compile no Windows x64:

```powershell
git apply 01-present-stretched-surfaces.patch
git apply 02-finish-padded-quake-effects.patch
git apply 03-resolve-supersampling-before-presentation.patch
git apply 04-publish-hd-frames-and-synchronize-pacing.patch
cargo build --release --locked -p zeebx-libretro
python tools/verify_core.py target/release/zeebx_libretro.dll
```

O primeiro patch corrige o enquadramento do Quake com OpenGL ao apresentar as superfícies
escaladas por `EGL_QUALCOMM_surface_scale` no tamanho anunciado ao frontend. O segundo
libera os canais de efeitos do Quake quando termina a parte audível dos buffers PCM. O
terceiro reduz o quadro renderizado em alta resolução ao tamanho anunciado ao frontend,
preservando o enquadramento. O quarto entrega a resolução ampliada aos frontends que
aceitam o quadro maior e reinicia a referência de tempo ao retomar a emulação.

A DLL fica em `runtime/cores`. Os avisos e a licença ficam em `runtime/licenses/zeebx`.
