# Zeebx para o Fliperama

Base [Zeebx 0.7.0](https://github.com/ZeebxTeam/zeebx-emu/releases/tag/v0.7.0),
commit upstream `8a802c3087970b58db8a44a6a1224685fb43bc27`.

Aplique `01-present-stretched-surfaces.patch` a essa revisão e compile no Windows x64:

```powershell
git apply 01-present-stretched-surfaces.patch
cargo build --release --locked -p zeebx-libretro
python tools/verify_core.py target/release/zeebx_libretro.dll
```

O patch apresenta as superfícies escaladas por `EGL_QUALCOMM_surface_scale` no tamanho
anunciado ao frontend. Ele corrige o enquadramento do Quake com OpenGL.

A DLL fica em `runtime/cores`. Os avisos e a licença ficam em `runtime/licenses/zeebx`.
