//! Prova de que o Pixel AA do Fliperama dá a mesma imagem que o do Theme
//! Hospital: `Fliperama.exe --teste-pixel-aa <referências> <saída>`, numa
//! janela oculta.
//!
//! As referências (`tests/pixel_aa/`) foram geradas pelo próprio código do
//! Theme Hospital: `in_<nome>.png` é o quadro; `red<k>_<nome>.png` é o que
//! `ThemeHdNet::reduce` faz dele com a rede `k` (0 a v50.4, 1 a primeira);
//! `paa_<nome>_<L>x<A>.png` é o filtro Pixel AA inteiro como a janela do jogo
//! o desenha naquele tamanho. Cada saída tem de bater dentro de 1/255 por
//! canal, pelos três caminhos de vídeo (software, FBO de núcleo OpenGL e
//! imagem de núcleo Vulkan). Também confere a escada e mede o tempo das
//! redes em tamanhos comuns de quadro.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use glow::HasContext;

use super::{PixelAa, Source};
use crate::gfx::{FrameSource, PixFmt, Scaling, Video};

type Image = (u32, u32, Vec<u8>);

fn load(path: &Path) -> Result<Image, String> {
    let img = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgba8();
    let (w, h) = img.dimensions();
    Ok((w, h, img.into_raw()))
}

fn save(path: &Path, (w, h, px): &Image) {
    let _ = image::save_buffer(path, px, *w, *h, image::ExtendedColorType::Rgba8);
}

/// A maior diferença por canal (RGB) e quantos pixels diferem.
fn diff(a: &[u8], b: &[u8]) -> (u8, usize) {
    let mut worst = 0u8;
    let mut count = 0usize;
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        worst = worst.max(d);
        count += usize::from(d > 0);
    }
    (worst, count)
}

unsafe fn texture(gl: &glow::Context, (w, h, px): &Image) -> glow::Texture {
    let tex = gl.create_texture().unwrap();
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, *w as i32, *h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(px)));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
    tex
}

/// As linhas de baixo para cima, como um FBO de núcleo OpenGL guarda.
fn flipped((w, h, px): &Image) -> Image {
    let row = *w as usize * 4;
    let rows: Vec<u8> = px.chunks_exact(row).rev().flatten().copied().collect();
    (*w, *h, rows)
}

/// Lê uma textura com a linha 0 primeiro.
unsafe fn read(gl: &glow::Context, tex: glow::Texture, w: u32, h: u32) -> Vec<u8> {
    let fbo = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::READ_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    let px = crate::gfx::read_rgba(gl, w, h, false).unwrap_or_default();
    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
    gl.delete_framebuffer(fbo);
    px
}

/// Pixel AA como o shader original calcula (`pixel_aa_single_pass.glsl`, o
/// caminho comum), na CPU em precisão dupla: a cor do pixel `(x, y)` de uma
/// imagem de `size` desenhada em `out`, antes de arredondar. É a referência
/// dos testes do Theme Hospital (`tests/gpu_renderer.rs`).
fn pixel_aa_reference(frame: &[u8], size: (u32, u32), out: (u32, u32), x: u32, y: u32) -> [f64; 3] {
    let sharpness = f64::from(super::SHARPNESS);
    let texel = |tx: f64, ty: f64, channel: usize| {
        let cx = (tx.floor() as i64).clamp(0, i64::from(size.0) - 1) as usize;
        let cy = (ty.floor() as i64).clamp(0, i64::from(size.1) - 1) as usize;
        f64::from(frame[(cy * size.0 as usize + cx) * 4 + channel]) / 255.0
    };
    let mut colour = [0.0; 3];
    let per_px = [f64::from(size.0) / f64::from(out.0), f64::from(size.1) / f64::from(out.1)];
    let upper = sharpness.min(1.0);
    let slope = sharpness.max(1.0);
    let uv = [(f64::from(x) + 0.5) / f64::from(out.0), (f64::from(y) + 0.5) / f64::from(out.1)];
    let mut period = [0.0; 2];
    let mut offset = [0.0; 2];
    for a in 0..2 {
        let tx = uv[a] * f64::from(if a == 0 { size.0 } else { size.1 });
        period[a] = (tx - 0.5).floor();
        let phase = tx - 0.5 - period[a];
        let lb = upper * (0.5 - 0.5 * per_px[a]);
        let ub = 1.0 - upper * (1.0 - (0.5 + 0.5 * per_px[a]));
        let v = ((phase - lb) / (ub - lb)).clamp(0.0, 1.0);
        let s = if v == 0.5 { 0.0 } else { (v - 0.5).signum() };
        let o = (1.0 + s) * 0.5;
        offset[a] = o - 0.5 * s * (2.0 * (o - s * v)).powf(slope);
    }
    for (c, value) in colour.iter_mut().enumerate() {
        let lin = |dx: f64, dy: f64| texel(period[0] + dx, period[1] + dy, c).powf(2.2);
        let top = lin(0.5, 0.5) + (lin(1.5, 0.5) - lin(0.5, 0.5)) * offset[0];
        let bottom = lin(0.5, 1.5) + (lin(1.5, 1.5) - lin(0.5, 1.5)) * offset[0];
        *value = (top + (bottom - top) * offset[1]).powf(1.0 / 2.2) * 255.0;
    }
    colour
}

/// A maior distância entre o desenhado e as somas do shader original.
fn off_reference(drawn: &[u8], source: &Image, out: (u32, u32)) -> f64 {
    let mut worst = 0.0f64;
    for y in 0..out.1 {
        for x in 0..out.0 {
            let want = pixel_aa_reference(&source.2, (source.0, source.1), out, x, y);
            let at = ((y * out.0 + x) * 4) as usize;
            for c in 0..3 {
                let d = (f64::from(drawn[at + c]) - want[c]).abs();
                // Um NaN não pode passar por acerto.
                worst = if d.is_nan() { f64::INFINITY } else { worst.max(d) };
            }
        }
    }
    worst
}

#[derive(Clone, Copy, Debug)]
enum Path3 {
    Software,
    OpenGl,
    Vulkan,
}

/// Um `Video` com o quadro entregue pelo caminho `path`.
unsafe fn video_with(gl: &Arc<glow::Context>, frame: &Image, path: Path3) -> Video {
    let (w, h, px) = frame;
    let mut video = Video::new(gl.clone());
    video.filter = crate::gfx::Filter::PixelAa;
    video.scaling = Scaling::Esticar;
    match path {
        Path3::Software => {
            // XRGB8888: B, G, R, X na memória.
            let bgra: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            assert!(video.upload_sw(bgra.as_ptr(), *w, *h, *w as usize * 4, PixFmt::Xrgb8888));
        }
        Path3::Vulkan => {
            let source = FrameSource::Vulkan {
                pixel_format: "VK_FORMAT_R8G8B8A8_UNORM",
                transfer_pitch_bytes: *w as usize * 4,
                mip_level: 0,
                array_layer: 0,
                components: ["r", "g", "b", "a"],
            };
            assert!(video.upload_rgba(px, *w, *h, source));
        }
        Path3::OpenGl => {
            video.setup_hw(*w, *h, false, false, true);
            let up = flipped(frame);
            let tex = video.hw.as_ref().unwrap().tex;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, *w as i32, *h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&up.2)));
            assert!(video.hw_frame(*w, *h));
        }
    }
    video
}

/// O filtro desenhado por `video` em `out`, lido com a linha de cima primeiro.
unsafe fn drawn(gl: &glow::Context, video: &mut Video, out: (u32, u32)) -> Vec<u8> {
    let tex = gl.create_texture().unwrap();
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, out.0 as i32, out.1 as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
    let fbo = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    video.target_fbo = Some(fbo);
    video.draw(out.0, out.1);
    assert_eq!(video.last_rect, (0, 0, out.0 as i32, out.1 as i32));
    let px = crate::gfx::read_screen(gl, Some(fbo), out.0, out.1).unwrap_or_default();
    video.target_fbo = None;
    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    gl.delete_framebuffer(fbo);
    gl.delete_texture(tex);
    px
}

/// Um quadro de `w`x`h` feito de cópias de `tile`.
fn tiled(tile: &Image, w: u32, h: u32) -> Image {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let at = (((y % tile.1) * tile.0 + x % tile.0) * 4) as usize;
            px.extend_from_slice(&tile.2[at..at + 4]);
        }
    }
    (w, h, px)
}

/// Roda a prova. Verdadeiro se tudo bateu.
pub fn run(gl: &Arc<glow::Context>, refs: &Path, out: &Path) -> Result<bool, String> {
    let _ = std::fs::create_dir_all(out);
    let mut ok = true;
    let mut names: Vec<String> = std::fs::read_dir(refs)
        .map_err(|e| format!("{}: {e}", refs.display()))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    let frames: Vec<(String, Image)> = names
        .iter()
        .filter_map(|n| n.strip_prefix("in_")?.strip_suffix(".png").map(str::to_string))
        .map(|name| load(&refs.join(format!("in_{name}.png"))).map(|img| (name, img)))
        .collect::<Result<_, _>>()?;
    if frames.is_empty() {
        return Err(format!("nenhum in_*.png em {}", refs.display()));
    }
    unsafe {
        let v = gl.version();
        println!("OpenGL {}.{} {}", v.major, v.minor, gl.get_parameter_string(glow::RENDERER));
        let mut pa = PixelAa::new(gl.clone(), crate::gfx::VS)?;
        println!("redes aceitas pela placa: {}", pa.networks());
        if pa.networks() < 2 {
            println!("FALHA: a placa precisa aceitar as duas redes");
            return Ok(false);
        }

        // 1. A rede reduzida, contra `ThemeHdNet::reduce`, com o quadro de
        // cima para baixo e de baixo para cima.
        println!("\n1. Rede + redução 2x2 (contra ThemeHdNet::reduce do Theme Hospital)");
        for (name, frame) in &frames {
            for k in 0..2 {
                let want = load(&refs.join(format!("red{k}_{name}.png")))?;
                for bottom_left in [false, true] {
                    let up = if bottom_left { flipped(frame) } else { frame.clone() };
                    let tex = texture(gl, &up);
                    let src = Source { tex, w: frame.0, h: frame.1, bottom_left };
                    let small = pa.reduce_with(k, src).ok_or("a rede não rodou")?;
                    let got = read(gl, small, frame.0, frame.1);
                    gl.delete_texture(tex);
                    let (worst, count) = diff(&got, &want.2);
                    let pass = worst <= 1;
                    ok &= pass;
                    println!(
                        "  {} rede {k} {name} {}x{}{}: diferença máx {worst}/255, {count} de {} pixels diferentes",
                        if pass { "ok   " } else { "FALHA" },
                        frame.0,
                        frame.1,
                        if bottom_left { " (origem embaixo)" } else { "" },
                        frame.0 * frame.1
                    );
                    if !bottom_left {
                        save(&out.join(format!("red{k}_{name}.png")), &(frame.0, frame.1, got));
                    }
                }
            }
        }

        // 2. O filtro inteiro, contra a janela do Theme Hospital, pelos três
        // caminhos de vídeo.
        println!("\n2. Filtro inteiro (contra Sdl3Platform::capture do Theme Hospital)");
        for n in names.iter().filter(|n| n.starts_with("paa_")) {
            let stem = n.trim_start_matches("paa_").trim_end_matches(".png");
            let Some((name, _)) = stem.rsplit_once('_') else { continue };
            let Some((frame_name, frame)) = frames.iter().find(|(f, _)| f == name) else { continue };
            let want = load(&refs.join(n))?;
            for path in [Path3::Software, Path3::OpenGl, Path3::Vulkan] {
                let mut video = video_with(gl, frame, path);
                let got = drawn(gl, &mut video, (want.0, want.1));
                let chosen = video.pixel_aa.as_ref().and_then(|p| p.chosen());
                let (worst, count) = diff(&got, &want.2);
                let pass = worst <= 1 && chosen == Some(0);
                ok &= pass;
                println!(
                    "  {} {frame_name} -> {size_txt} {path:?}: rede {chosen:?}, diferença máx {worst}/255, {count} pixels diferentes",
                    if pass { "ok   " } else { "FALHA" },
                    size_txt = format!("{}x{}", want.0, want.1),
                );
                if matches!(path, Path3::Software) {
                    save(&out.join(n), &(want.0, want.1, got));
                }
            }
        }

        // 3. A escada.
        println!("\n3. Escada");
        let (name, frame) = frames.iter().find(|(n, _)| n == "scene").unwrap_or(&frames[0]);
        // Fora de um múltiplo inteiro, onde o Pixel AA interpola de fato.
        let out_size = (frame.0 * 4 + 7, frame.1 * 3 + 5);
        let red = |k: usize| load(&refs.join(format!("red{k}_{name}.png")));
        let timings: Vec<Option<Duration>> = {
            let tex = texture(gl, frame);
            let src = Source { tex, w: frame.0, h: frame.1, bottom_left: false };
            let t = (0..2).map(|k| pa.measure(k, src)).collect();
            gl.delete_texture(tex);
            t
        };
        println!("  tempos medidos no {}x{}: {timings:?}", frame.0, frame.1);
        // Sem orçamento nenhuma rede cabe: o Pixel AA vai direto sobre o quadro.
        let cases: Vec<(&str, Duration, Option<usize>, Image)> = {
            let mut c = vec![("orçamento de 10 ms", super::BUDGET, Some(0), red(0)?), ("orçamento zero", Duration::ZERO, None, frame.clone())];
            if let [Some(t0), Some(t1)] = timings[..] {
                if t1 < t0 {
                    c.push(("orçamento entre as duas redes", t1 + (t0 - t1) / 2, Some(1), red(1)?));
                }
            }
            c
        };
        for (label, budget, want, source) in cases {
            let mut video = video_with(gl, frame, Path3::Software);
            video.draw(1, 1);
            if let Some(p) = video.pixel_aa.as_mut() {
                p.budget = budget;
                p.forget();
            }
            let got = drawn(gl, &mut video, out_size);
            let chosen = video.pixel_aa.as_ref().and_then(|p| p.chosen());
            let off = off_reference(&got, &source, out_size);
            let pass = chosen == want && off <= 1.5;
            ok &= pass;
            println!(
                "  {} {label}: rede {chosen:?} (esperada {want:?}), Pixel AA a {off:.2}/255 das somas do original",
                if pass { "ok   " } else { "FALHA" }
            );
        }

        // 4. O mesmo quadro não roda a rede de novo.
        let mut video = video_with(gl, frame, Path3::Software);
        let a = drawn(gl, &mut video, out_size);
        let small = video.pixel_aa.as_ref().and_then(|p| p.nets[0].sized.as_ref().map(|s| s.small));
        if let Some(tex) = small {
            // Apaga a imagem reduzida: se a rede não rodar de novo, o desenho fica preto.
            let fbo = gl.create_framebuffer().unwrap();
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.delete_framebuffer(fbo);
        }
        let b = drawn(gl, &mut video, out_size);
        let same_frame_reused = a != b;
        assert!(video.upload_rgba(&frame.2, frame.0, frame.1, FrameSource::Software { pixel_format: PixFmt::Xrgb8888, pitch_bytes: frame.0 as usize * 4 }));
        let c = drawn(gl, &mut video, out_size);
        let pass = same_frame_reused && a == c;
        ok &= pass;
        println!(
            "  {} quadro repetido reaproveita a imagem da rede; quadro novo roda de novo",
            if pass { "ok   " } else { "FALHA" }
        );

        // 5. Tempos em tamanhos comuns de quadro.
        println!("\n4. Tempo por quadro (rede + redução, 16 quadros seguidos)");
        for (label, w, h) in [
            ("SNES 256x224", 256, 224),
            ("Mega Drive / arcade 320x224", 320, 224),
            ("PlayStation 320x240", 320, 240),
            ("CPS 384x224", 384, 224),
            ("PlayStation / N64 640x480", 640, 480),
        ] {
            let img = tiled(frame, w, h);
            let tex = texture(gl, &img);
            let src = Source { tex, w, h, bottom_left: false };
            let t0 = pa.measure(0, src);
            let t1 = pa.measure(1, src);
            gl.delete_texture(tex);
            let ms = |t: Option<Duration>| t.map(|t| format!("{:.2} ms", t.as_secs_f64() * 1000.0)).unwrap_or("-".into());
            println!("  {label:<30} v50.4 (24 canais): {:>9}   primeira (16 canais): {:>9}", ms(t0), ms(t1));
        }
    }
    println!("\n{}", if ok { "TUDO OK" } else { "HOUVE FALHAS" });
    Ok(ok)
}
