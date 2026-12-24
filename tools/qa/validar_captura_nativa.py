"""Verifica os pixels entregues por um núcleo libretro de teste criado localmente."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import mkdtemp
import zlib

import numpy as np
from PIL import Image


def run_shot(exe, output, rom, *script, video_config='filter = "Suave"\n'):
    output.mkdir(parents=True)
    env = os.environ.copy()
    env.pop("FLIPERAMA_CORE", None)
    env["APPDATA"] = str(output / "roaming")
    env["LOCALAPPDATA"] = str(output / "local")
    config = output / "roaming/Fliperama"
    config.mkdir(parents=True)
    (config / "config.toml").write_text("seed_version = 3\n" + video_config, encoding="utf-8")
    with (output / "execucao.log").open("wb") as log:
        subprocess.run(
            [exe, "--shot", output / "capturas", f"launch:{rom}", *script],
            cwd=exe.parent, env=env, stdout=log, stderr=subprocess.STDOUT,
            creationflags=subprocess.CREATE_NO_WINDOW, check=True, timeout=60,
        )


def load_capture(run, label, filter_name="Suave"):
    (bundle,) = (run / "capturas/nes").glob(f"{label}-[0-9]*")
    meta = json.loads((bundle / "quadro.json").read_text(encoding="utf-8"))
    with Image.open(bundle / meta["image"]["file"]) as png:
        assert png.mode == "RGBA" and png.format == "PNG"
        pixels = np.array(png)
    assert pixels.shape == (meta["frame"]["height"], meta["frame"]["width"], 4)
    assert np.all(pixels[:, :, 3] == 255)
    assert f"{zlib.crc32(pixels.tobytes()):08x}" == meta["image"]["rgba_crc32"]
    assert meta["system"]["id"] == "nes" and meta["core"]["name"] == "Video Fixture"
    assert meta["core_options"]["last_queried"]["fixture_internal_resolution"] == "1x"
    assert meta["last_presentation"]["filter"] == filter_name
    assert meta["last_presentation"]["target_size"] == [1920, 1080]
    return meta, pixels


def validate_software(run):
    codes = np.arange(65536, dtype=np.uint32).reshape((256, 256))
    tests = (("rgb1555", "0RGB1555", 515, 5), ("rgb565", "RGB565", 516, 6),
             ("xrgb8888", "XRGB8888", 1027, 8))
    for label, pixel_format, pitch, green_bits in tests:
        final, pixels = load_capture(run, label)
        frame = final["frame"]
        assert frame["source"] == {"backend": "software", "pixel_format": pixel_format, "pitch_bytes": pitch}
        assert frame["texture_allocation"] == [256, 256]
        if green_bits == 8:
            original = np.stack(((codes * 37 + 31) & 255, (codes >> 8) & 255, codes & 255), axis=-1)
            maxima = np.array([255, 255, 255])
        else:
            green_max = (1 << green_bits) - 1
            original = np.stack(((codes >> (5 + green_bits)) & 31, (codes >> 5) & green_max, codes & 31), axis=-1)
            maxima = np.array([31, green_max, 31])
        rgb = pixels[:, :, :3].astype(np.int32)
        recovered = (rgb * maxima + 127) // 255
        errors = int(np.count_nonzero(np.any(original != recovered, axis=-1)))
        normalized = (original * 255 + maxima // 2) // maxima
        max_error = int(np.abs(normalized - rgb).max())
        assert errors == 0, (pixel_format, errors)
        assert max_error <= int(green_bits != 8), (pixel_format, max_error)
        print(f"{pixel_format}: 65.536 pixels, {errors} divergências nos bits originais, delta RGBA8 {max_error}, pitch {pitch} B")

    last = final["frame"]
    for label in ("duplicado", "pitch-invalido"):
        meta, after = load_capture(run, label)
        assert np.array_equal(after, pixels)
        assert meta["frame"]["source"] == last["source"]
        for name in ("submission", "retro_run_index"):
            assert meta["frame"][name] == last[name]
        assert meta["frame"]["retro_runs_completed"] > last["retro_runs_completed"]
    print("Callback nulo e pitch inválido preservam pixels, formato e identificação do último quadro válido")


def validate_gl(run):
    normal, pixels = load_capture(run, "opengl")
    rotated, after = load_capture(run, "opengl-rotacao")
    source = normal["frame"]["source"]
    assert source == {"backend": "open_gl", "pixel_format": "GL_RGBA8", "allocation": [32, 32], "bottom_left_origin": True}
    assert normal["frame"]["source_origin"] == "bottom_left"
    assert normal["core_geometry"]["base_resolution"] == [17, 13]
    assert normal["core_geometry"]["maximum_resolution"] == [32, 32]
    assert normal["last_presentation"]["rotation_quarter_turns"] == 0
    assert rotated["last_presentation"]["rotation_quarter_turns"] == 1
    assert normal["last_presentation"]["viewport"] != rotated["last_presentation"]["viewport"]
    expected = np.full((13, 17, 4), 255, dtype=np.uint8)
    expected[:7, :8, :3] = (255, 0, 0)
    expected[:7, 8:, :3] = (0, 255, 0)
    expected[7:, :8, :3] = (0, 0, 255)
    expected[7:, 8:, :3] = (255, 255, 0)
    assert np.array_equal(expected, pixels) and np.array_equal(expected, after)
    with Image.open(run / "capturas/compatibilidade.png") as legacy:
        assert np.array_equal(expected, np.array(legacy))
    screenshots = run.parent / "Screenshots/nes"
    assert len(list(screenshots.glob("*/quadro.png"))) == 2
    (saved,) = screenshots.glob("17x13 - */quadro.png")
    with Image.open(saved) as screenshot:
        assert np.array_equal(expected, np.array(screenshot))
    menu_meta = json.loads(saved.with_suffix(".json").read_text(encoding="utf-8"))
    paused, _ = load_capture(run, "pausa")
    assert menu_meta["frame"] == paused["frame"]
    assert menu_meta["image"]["resolution"] == "native"
    (screen,) = screenshots.glob("1920x1080 - */quadro.png")
    screen_meta = json.loads(screen.with_suffix(".json").read_text(encoding="utf-8"))
    assert screen_meta["frame"] == paused["frame"]
    assert screen_meta["image"]["resolution"] == "screen"
    assert [screen_meta["image"][key] for key in ("width", "height")] == [1920, 1080]
    with Image.open(run / "capturas/interface.png") as composed, Image.open(screen) as screenshot:
        assert composed.size == screenshot.size == (1920, 1080)
        assert screenshot.convert("RGB").getbbox() is not None
        assert np.array_equal(np.array(screenshot), np.array(composed))
    print("Menu de pausa: original e tela idênticas às referências, sem sobreposição e sem avançar o jogo")
    print("OpenGL: 221 pixels exatos, leitura com PACK alterado, área ativa e orientação verificadas antes e depois da rotação")


def validate_sharp(run):
    meta, native = load_capture(run, "entrada-nitido", "Nítido")
    x, y, w, h = meta["last_presentation"]["viewport"]
    assert (w, h) == (1024, 1024)
    with Image.open(run / "capturas/nitido.png") as shot:
        composed = np.array(shot.crop((x, shot.height - y - h, x + w, shot.height - y)))
    assert np.array_equal(composed, native.repeat(4, axis=0).repeat(4, axis=1))
    print("Nítido no executável: 1.048.576 pixels de saída em escala 4× correspondem à repetição exata do PNG nativo")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path, help="Executável do build Rust sem core.bin embutido")
    parser.add_argument("libretro_header", type=Path, help="Caminho para o libretro.h oficial")
    parser.add_argument("output", type=Path)
    parser.add_argument("--cc", default="x86_64-w64-mingw32-gcc")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    run = Path(mkdtemp(prefix="captura-nativa-", dir=args.output.resolve()))
    print(run, flush=True)
    exe = run / "Fliperama.exe"
    shutil.copyfile(args.exe, exe)
    cores = run / "cores"
    cores.mkdir()
    subprocess.run(
        [args.cc, "-std=c11", "-O2", "-Wall", "-Wextra", "-shared",
         "-I", args.libretro_header.resolve().parent, Path(__file__).with_name("video_fixture.c"),
         "-o", cores / "mesen_libretro.dll", "-lopengl32"],
        check=True, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    rom_data = b"NES\x1a" + bytes([1]) + bytes(11 + 16384)
    software, hardware = run / "fixture-software.nes", run / "fixture-opengl.nes"
    software.write_bytes(rom_data)
    hardware.write_bytes(rom_data)
    sw_run, gl_run = run / "software", run / "opengl"
    run_shot(exe, sw_run, software, "native:rgb1555", "pad:A", "native:rgb565",
             "pad:X", "native:xrgb8888", "pad:B", "native:duplicado", "pad:Y", "native:pitch-invalido")
    validate_software(sw_run)
    run_shot(exe, gl_run, hardware, "native:opengl", "pad:Select", "native:opengl-rotacao",
             "raw:compatibilidade", "wait:130", "shot:interface", "nav:Menu", "native:pausa",
             "nav:Down", "nav:Down", "nav:Down", "nav:A", "nav:Right", "nav:A")
    validate_gl(gl_run)
    sharp_run = run / "nitido"
    run_shot(exe, sharp_run, software, "wait:130", "native:entrada-nitido", "shot:nitido",
             video_config='filter = "Nitido"\nscaling = "Inteira"\n')
    validate_sharp(sharp_run)


if __name__ == "__main__":
    main()
