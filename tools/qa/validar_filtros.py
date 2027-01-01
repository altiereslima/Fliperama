"""Compara a amostragem dos shaders anteriores e atuais em um contexto GL oculto."""

import argparse
import csv
from pathlib import Path
import re
import subprocess

import moderngl
import numpy as np
from PIL import Image, ImageDraw


def shaders(gfx):
    vertex = re.search(r'const VS: &str = r#"(.*?)"#;', gfx, re.S)[1]
    fragment = re.search(r'const FS: &str = r#"(.*?)"#;', gfx, re.S)[1]
    return vertex, fragment


def render(ctx, vao, pixels, active, size, mode, rotation=0, flip=False, sampling=moderngl.LINEAR):
    h, w = pixels.shape[:2]
    texture = ctx.texture((w, h), 3, pixels.tobytes(), alignment=1)
    target = ctx.simple_framebuffer(size, components=3)
    try:
        texture.repeat_x = texture.repeat_y = False
        texture.filter = (sampling, sampling)
        texture.use(0)
        target.use()
        program = vao.program
        program["u_tex"].value = 0
        program["u_texsize"].value = (w, h)
        program["u_uvscale"].value = (active[0] / w, active[1] / h)
        program["u_mode"].value = mode
        output_axes = size[::-1] if rotation % 2 else size
        program["u_outsize"].value = output_axes
        if "u_sharp_scale" in program:
            program["u_sharp_scale"].value = tuple(max(n // d, 1) for n, d in zip(output_axes, active))
        program["u_rot"].value = rotation
        program["u_flip"].value = int(flip)
        vao.render(vertices=3)
        return np.frombuffer(target.read(components=3, alignment=1), dtype=np.uint8).reshape(size[1], size[0], 3)[::-1]
    finally:
        texture.release()
        target.release()


def diff(reference, result):
    delta = np.abs(reference.astype(np.int16) - result)
    return int(np.count_nonzero(delta.max(axis=-1))), int(delta.max())


def save_detail(path, title, panels):
    chart = Image.new("RGB", (650, 252), "#161923")
    draw = ImageDraw.Draw(chart)
    draw.text((16, 12), title, fill="white")
    for i, (label, pixels) in enumerate(panels):
        x = 16 + 214 * i
        crop = Image.fromarray(pixels[-14:, -18:]).resize((198, 154), Image.Resampling.NEAREST)
        chart.paste(crop, (x, 51))
        draw.text((x, 217), label, fill="white")
    chart.save(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", help="Revisão Git de referência para src/gfx.rs")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    repo = Path(__file__).resolve().parents[2]
    current = shaders((repo / "src/gfx.rs").read_text(encoding="utf-8"))
    original = subprocess.check_output(
        ["git", "show", "--end-of-options", f"{args.baseline}:src/gfx.rs"],
        cwd=repo, encoding="utf-8",
    )
    previous = shaders(original)

    ctx = moderngl.create_standalone_context(require=330)
    print(ctx.info["GL_RENDERER"], ctx.info["GL_VERSION"], flush=True)
    old_gl, new_gl = (ctx.program(vertex_shader=vs, fragment_shader=fs) for vs, fs in (previous, current))
    old_vao, new_vao = (ctx.vertex_array(program, []) for program in (old_gl, new_gl))
    w, h = 37, 29
    y, x = np.indices((h, w))
    active = np.stack((24 + ((x // 3 + y // 4) % 2) * 180, (7 * x + 5 * y) % 231, 68 + (y // 3) * 15), axis=-1).astype(np.uint8)
    padded = np.full((64, 64, 3), (255, 0, 255), dtype=np.uint8)
    padded[:h, :w] = active

    cases = (((w, h), 0, False), ((56, 44), 0, False), ((2 * w, 2 * h), 0, False),
             ((53, 79), 1, True), ((117, 97), 2, False))
    rows = []
    for mode, label in enumerate(("Nítido", "Suave", "CRT", "LCD")):
        for size, rotation, flip in cases:
            flags = dict(rotation=rotation, flip=flip)
            baseline = render(ctx, old_vao, active, (w, h), size, mode, **flags)
            reference = render(ctx, new_vao, active, (w, h), size, mode, **flags)
            before = render(ctx, old_vao, padded, (w, h), size, mode, **flags)
            after = render(ctx, new_vao, padded, (w, h), size, mode, **flags)
            visual = diff(baseline, reference)
            padding_before = diff(baseline, before)
            padding_after = diff(reference, after)
            integer_fix = size == (2 * w, 2 * h) and mode in (0, 2, 3)
            if not integer_fix:
                assert visual[1] <= 1, (label, size, "quadro sem preenchimento", visual)
            assert padding_after[1] <= 1, (label, size, "preenchimento", padding_after)
            rows.append((label, *size, rotation * 90, flip, *visual, *padding_before, *padding_after))
            if mode == 1 and size == (56, 44):
                save_detail(args.output / "comparacao-borda.png", "Borda da área ativa · Suave 1,5×", (
                    ("Textura sem preenchimento", reference),
                    ("Antes · preenchimento magenta", before),
                    ("Depois · preenchimento magenta", after),
                ))

    assert any(row[8] > 1 for row in rows if row[0] == "Suave"), "O teste precisa reproduzir a amostragem antiga"
    for scale in (1, 2, 3):
        size = (w * scale, h * scale)
        sharp = render(ctx, new_vao, padded, (w, h), size, 0)
        expected = active.repeat(scale, axis=0).repeat(scale, axis=1)
        assert np.array_equal(sharp, expected), (scale, diff(expected, sharp))
        old_sharp = render(ctx, old_vao, active, (w, h), size, 0)
        count, delta = diff(expected, old_sharp)
        print(f"Nítido {scale}×: antes {count} diferenças de até {delta}/255, depois 0")
        if scale == 2:
            save_detail(args.output / "comparacao-nitido.png", "Escala inteira · Nítido 2×", (
                ("Referência · repetição de pixels", expected),
                ("Antes · escala aproximada", old_sharp),
                ("Depois · escala inteira", sharp),
            ))
    linear = render(ctx, new_vao, padded, (w, h), (117, 97), 0)
    nearest = render(ctx, new_vao, padded, (w, h), (117, 97), 0, sampling=moderngl.NEAREST)
    count, delta = diff(linear, nearest)
    assert count > 0
    print(f"Nítido em 117×97, GL_LINEAR vs GL_NEAREST: {count} pixels diferentes, delta máximo {delta}/255")

    with (args.output / "filtros.csv").open("w", encoding="utf-8", newline="") as file:
        report = csv.writer(file)
        report.writerow(("filtro", "largura", "altura", "rotacao_graus", "inversao",
                         "sem_preenchimento_pixels", "sem_preenchimento_delta_max",
                         "antes_pixels", "antes_delta_max", "depois_pixels", "depois_delta_max"))
        report.writerows(rows)
    print(f"{len(rows)} comparações, efeito do preenchimento antes até {max(row[8] for row in rows)}/255, "
          f"depois até {max(row[10] for row in rows)}/255")


if __name__ == "__main__":
    main()
