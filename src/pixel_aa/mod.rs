//! Filtro Pixel AA com a rede Theme HD, portado do Theme Hospital
//! (`crates/th-platform/src/theme_hd/net.rs` e `sdl3_backend.rs`) com as
//! mesmas contas:
//!
//! 1. a rede (camadas de convolução 3x3 no tamanho do quadro, a última com os
//!    4 subpixels RGB de cada pixel) monta a imagem 2x: a ampliação bilinear
//!    corrigida pela rede e presa ao intervalo local da fonte;
//! 2. cada 2x2 dessa imagem volta a ser um pixel (a média arredondada);
//! 3. o resultado passa pelo Pixel AA v1.10 de fishku (CC0).
//!
//! A escada: no primeiro quadro de cada tamanho a rede v50.4 (24 canais) é
//! medida; se passar de 10 ms por quadro entra a primeira rede (16 canais); se
//! nenhuma couber, o Pixel AA vai direto sobre o quadro. Sem OpenGL 4.3 (sem
//! compute shaders) também vai direto. Um quadro que o núcleo não renovou não
//! roda a rede de novo.
//!
//! Os pesos foram treinados com telas do Theme Hospital: em outros jogos a
//! qualidade pode variar.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glow::HasContext;

/// O afiamento do Pixel AA, o padrão do próprio shader (`PIX_AA_SHARP`).
pub const SHARPNESS: f32 = 1.5;

/// O máximo que uma rede pode levar por quadro nesta placa.
pub const BUDGET: Duration = Duration::from_millis(10);

/// Os pesos treinados, embutidos, o visual mais próximo primeiro.
const WEIGHTS: [&[u8]; 2] = [
    include_bytes!("../../assets/pixel_aa/theme_hd_net_v50.bin"),
    include_bytes!("../../assets/pixel_aa/theme_hd_net.bin"),
];

const TILE: &str = include_str!("../shaders/pixel_aa/net_tile.comp.glsl");
const BOX: &str = include_str!("../shaders/pixel_aa/net_box.comp.glsl");
const PACK: &str = include_str!("../shaders/pixel_aa/pack.comp.glsl");
const FRAG: &str = include_str!("../shaders/pixel_aa/pixel_aa.frag.glsl");

/// Uma camada: canais de entrada e de saída, e se termina em ReLU.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub cin: u32,
    pub cout: u32,
    pub relu: bool,
}

/// As camadas e seus pesos como o PyTorch os guarda: os `[cout][cin][3][3]`
/// pesos de cada camada, depois os seus `cout` vieses.
pub struct Weights {
    pub layers: Vec<Layer>,
    pub values: Vec<f32>,
}

impl Weights {
    /// Lê o arquivo que o treino grava: `u32` com o número de camadas, depois
    /// `cin`, `cout`, `relu` de cada uma, depois todos os valores em `f32`
    /// little-endian.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let word = |i: usize| bytes.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let n = word(0)? as usize;
        let mut layers = Vec::with_capacity(n);
        for k in 0..n {
            layers.push(Layer { cin: word(1 + k * 3)?, cout: word(2 + k * 3)?, relu: word(3 + k * 3)? != 0 });
        }
        let start = (1 + n * 3) * 4;
        let values: Vec<f32> = bytes.get(start..)?.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let want: usize = layers.iter().map(|l| (l.cout * l.cin * 9 + l.cout) as usize).sum();
        (values.len() == want && layers.last()?.cout == 12 && layers.iter().all(|l| l.cout <= 24 && l.cin <= 24)).then_some(Self { layers, values })
    }

    /// Grupos de quatro canais que cada pixel guarda: 4 quando nenhuma camada
    /// passa de 16 canais, senão 6 (e então em float de 16 bits).
    pub fn quads(&self) -> usize {
        if self.layers.iter().all(|l| l.cout <= 16 && l.cin <= 16) { 4 } else { 6 }
    }

    /// Os pesos de cada camada como `net_tile.comp.glsl` os lê: por posição,
    /// entrada e um `vec4` por grupo de quatro saídas, depois os vieses.
    fn per_layer(&self) -> Vec<Vec<f32>> {
        let quads = self.quads();
        let mut out = Vec::new();
        let mut at = 0usize;
        for l in &self.layers {
            let (cin, cout) = (l.cin as usize, l.cout as usize);
            let taps = 4 * quads * quads;
            let mut u = vec![0f32; (9 * taps + quads) * 4];
            for o in 0..cout {
                for c in 0..cin {
                    for tap in 0..9 {
                        u[(tap * taps + c * quads + o / 4) * 4 + o % 4] = self.values[at + o * cin * 9 + c * 9 + tap];
                    }
                }
                u[9 * taps * 4 + o] = self.values[at + cout * cin * 9 + o];
            }
            at += cout * cin * 9 + cout;
            out.push(u);
        }
        out
    }
}

unsafe fn program(gl: &glow::Context, stages: &[(u32, &str)]) -> Result<glow::Program, String> {
    let program = gl.create_program()?;
    let mut shaders = Vec::new();
    let mut error = None;
    for &(ty, src) in stages {
        let sh = gl.create_shader(ty)?;
        gl.shader_source(sh, src);
        gl.compile_shader(sh);
        if !gl.get_shader_compile_status(sh) {
            error = Some(gl.get_shader_info_log(sh));
        }
        gl.attach_shader(program, sh);
        shaders.push(sh);
    }
    if error.is_none() {
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            error = Some(gl.get_program_info_log(program));
        }
    }
    for sh in shaders {
        gl.detach_shader(program, sh);
        gl.delete_shader(sh);
    }
    match error {
        Some(e) => {
            gl.delete_program(program);
            Err(e)
        }
        None => Ok(program),
    }
}

/// Os buffers e a textura de um tamanho de quadro.
struct Sized {
    w: u32,
    h: u32,
    /// O quadro em RGBA8 empacotado, uma palavra por pixel.
    raw: glow::Buffer,
    feats: [glow::Buffer; 2],
    /// A imagem 2x reduzida de volta ao tamanho do quadro.
    small: glow::Texture,
}

/// Uma rede na placa.
struct Net {
    quads: usize,
    layers: Vec<Layer>,
    tile: glow::Program,
    tile_words: Option<glow::UniformLocation>,
    reduce: glow::Program,
    reduce_words: Option<glow::UniformLocation>,
    /// Os pesos de cada camada (`Weights::per_layer`).
    weights: Vec<glow::Buffer>,
    sized: Option<Sized>,
}

impl Net {
    unsafe fn new(gl: &glow::Context, weights: &Weights) -> Result<Net, String> {
        let quads = weights.quads();
        let defines = format!("#version 430\n#define QUADS {quads}\n{}", if quads == 6 { "#define HALF\n" } else { "" });
        let tile = program(gl, &[(glow::COMPUTE_SHADER, &format!("{defines}{TILE}"))])?;
        let reduce = program(gl, &[(glow::COMPUTE_SHADER, &format!("{defines}{BOX}"))])?;
        let mut buffers = Vec::new();
        for u in weights.per_layer() {
            let b = gl.create_buffer()?;
            gl.bind_buffer(glow::SHADER_STORAGE_BUFFER, Some(b));
            let bytes: Vec<u8> = u.iter().flat_map(|v| v.to_le_bytes()).collect();
            gl.buffer_data_u8_slice(glow::SHADER_STORAGE_BUFFER, &bytes, glow::STATIC_DRAW);
            buffers.push(b);
        }
        gl.bind_buffer(glow::SHADER_STORAGE_BUFFER, None);
        Ok(Net {
            quads,
            layers: weights.layers.clone(),
            tile_words: gl.get_uniform_location(tile, "u_words"),
            reduce_words: gl.get_uniform_location(reduce, "u_words"),
            tile,
            reduce,
            weights: buffers,
            sized: None,
        })
    }

    unsafe fn release_sized(&mut self, gl: &glow::Context) {
        if let Some(s) = self.sized.take() {
            for b in [s.raw, s.feats[0], s.feats[1]] {
                gl.delete_buffer(b);
            }
            gl.delete_texture(s.small);
        }
    }

    unsafe fn prepare(&mut self, gl: &glow::Context, w: u32, h: u32) -> Result<(), String> {
        if self.sized.as_ref().is_some_and(|s| (s.w, s.h) == (w, h)) {
            return Ok(());
        }
        self.release_sized(gl);
        // Cada pixel guarda espaço para os canais da camada mais larga: floats
        // de 32 bits para 16 canais, de 16 bits para 24 (`HALF`).
        let pixel_bytes = if self.quads == 4 { 16 * 4 } else { self.quads * 4 * 2 };
        let n = w as usize * h as usize;
        let buffer = |bytes: usize| -> Result<glow::Buffer, String> {
            let b = gl.create_buffer()?;
            gl.bind_buffer(glow::SHADER_STORAGE_BUFFER, Some(b));
            gl.buffer_data_size(glow::SHADER_STORAGE_BUFFER, bytes.max(16) as i32, glow::DYNAMIC_COPY);
            Ok(b)
        };
        let raw = buffer(n * 4)?;
        let feats = [buffer(n * pixel_bytes)?, buffer(n * pixel_bytes)?];
        gl.bind_buffer(glow::SHADER_STORAGE_BUFFER, None);
        let small = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(small));
        gl.tex_storage_2d(glow::TEXTURE_2D, 1, glow::RGBA8, w as i32, h as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);
        self.sized = Some(Sized { w, h, raw, feats, small });
        Ok(())
    }

    /// As camadas e a redução, sobre o quadro já empacotado em `raw`.
    unsafe fn record(&self, gl: &glow::Context) {
        let s = self.sized.as_ref().expect("preparada");
        for (k, l) in self.layers.iter().enumerate() {
            let (from, to) = (s.feats[k % 2], s.feats[(k + 1) % 2]);
            gl.use_program(Some(self.tile));
            gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 0, Some(from));
            gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 1, Some(s.raw));
            gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 2, Some(to));
            gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 3, Some(self.weights[k]));
            gl.uniform_4_u32(self.tile_words.as_ref(), s.w, s.h, u32::from(l.relu), u32::from(k == 0));
            gl.dispatch_compute(s.w.div_ceil(16), s.h.div_ceil(16), 1);
            gl.memory_barrier(glow::SHADER_STORAGE_BARRIER_BIT);
        }
        let res = s.feats[self.layers.len() % 2];
        gl.use_program(Some(self.reduce));
        gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 0, Some(res));
        gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 1, Some(s.raw));
        gl.bind_image_texture(0, Some(s.small), 0, false, 0, glow::WRITE_ONLY, glow::RGBA8);
        gl.uniform_4_u32(self.reduce_words.as_ref(), s.w, s.h, 0, 0);
        gl.dispatch_compute(s.w.div_ceil(16), s.h.div_ceil(16), 1);
        gl.memory_barrier(glow::TEXTURE_FETCH_BARRIER_BIT | glow::SHADER_IMAGE_ACCESS_BARRIER_BIT | glow::FRAMEBUFFER_BARRIER_BIT);
        for i in 0..4 {
            gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, i, None);
        }
        gl.bind_image_texture(0, None, 0, false, 0, glow::WRITE_ONLY, glow::RGBA8);
        gl.use_program(None);
    }

    unsafe fn delete(&mut self, gl: &glow::Context) {
        self.release_sized(gl);
        gl.delete_program(self.tile);
        gl.delete_program(self.reduce);
        for b in self.weights.drain(..) {
            gl.delete_buffer(b);
        }
    }
}

/// O quadro de onde o filtro lê: a textura, o tamanho válido e se a primeira
/// linha fica embaixo (FBO de núcleo OpenGL).
#[derive(Clone, Copy)]
pub struct Source {
    pub tex: glow::Texture,
    pub w: u32,
    pub h: u32,
    pub bottom_left: bool,
}

/// O filtro numa janela: as redes, a escolha da escada e o shader Pixel AA.
pub struct PixelAa {
    gl: Arc<glow::Context>,
    nets: Vec<Net>,
    pack: Option<(glow::Program, Option<glow::UniformLocation>, Option<glow::UniformLocation>)>,
    shader: glow::Program,
    u: [Option<glow::UniformLocation>; 10],
    /// A rede escolhida para o último tamanho de quadro: `nets.len()` quando
    /// nenhuma cabe no orçamento.
    chosen: Option<((u32, u32), usize)>,
    /// O último quadro que passou pela rede (número do quadro, tamanho e rede).
    last: Option<(u64, (u32, u32), usize)>,
    /// O orçamento da escada (os testes mudam).
    pub budget: Duration,
    /// O tempo medido de cada rede no último tamanho, para o relatório.
    pub timings: Vec<Option<Duration>>,
}

impl PixelAa {
    /// O filtro sobre o contexto atual. As redes só existem com OpenGL 4.3;
    /// sem elas, ou se o driver recusar os shaders, fica só o Pixel AA.
    pub fn new(gl: Arc<glow::Context>, vertex: &str) -> Result<PixelAa, String> {
        unsafe {
            let shader = program(&gl, &[(glow::VERTEX_SHADER, vertex), (glow::FRAGMENT_SHADER, FRAG)])?;
            let names = ["u_tex", "u_uvscale", "u_flip", "u_rot", "texture_size", "output_size", "sharpness", "u_rows_flipped", "", ""];
            let u = names.map(|n| if n.is_empty() { None } else { gl.get_uniform_location(shader, n) });
            let v = gl.version();
            let mut nets = Vec::new();
            let mut pack = None;
            if !v.is_embedded && (v.major, v.minor) >= (4, 3) {
                match program(&gl, &[(glow::COMPUTE_SHADER, PACK)]) {
                    Ok(p) => {
                        pack = Some((p, gl.get_uniform_location(p, "u_words"), gl.get_uniform_location(p, "u_src")));
                        for bytes in WEIGHTS {
                            let Some(weights) = Weights::read(bytes) else { continue };
                            match Net::new(&gl, &weights) {
                                Ok(net) => nets.push(net),
                                Err(e) => log::warn!("Pixel AA: rede recusada pelo driver: {e}"),
                            }
                        }
                    }
                    Err(e) => log::warn!("Pixel AA: compute shader recusado: {e}"),
                }
            } else {
                log::info!("Pixel AA sem a rede: OpenGL {}.{} (a rede pede 4.3)", v.major, v.minor);
            }
            let timings = vec![None; nets.len()];
            Ok(PixelAa { gl, nets, pack, shader, u, chosen: None, last: None, budget: BUDGET, timings })
        }
    }

    /// Quantas redes a placa aceitou.
    pub fn networks(&self) -> usize {
        self.nets.len()
    }

    /// A rede escolhida para o último tamanho: 0 a v50.4, 1 a primeira,
    /// `None` antes de um quadro ou quando nenhuma cabe.
    pub fn chosen(&self) -> Option<usize> {
        self.chosen.and_then(|(_, k)| (k < self.nets.len()).then_some(k))
    }

    /// Esquece a escolha da escada (os testes medem de novo).
    pub fn forget(&mut self) {
        self.chosen = None;
        self.last = None;
    }

    unsafe fn pack(&self, src: Source, net: usize) {
        let gl = &self.gl;
        let (p, words, sampler) = self.pack.as_ref().expect("com redes");
        let s = self.nets[net].sized.as_ref().expect("preparada");
        gl.use_program(Some(*p));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(src.tex));
        gl.uniform_1_i32(sampler.as_ref(), 0);
        gl.uniform_4_u32(words.as_ref(), src.w, src.h, u32::from(src.bottom_left), 0);
        gl.bind_buffer_base(glow::SHADER_STORAGE_BUFFER, 1, Some(s.raw));
        gl.dispatch_compute(src.w.div_ceil(16), src.h.div_ceil(16), 1);
        gl.memory_barrier(glow::SHADER_STORAGE_BARRIER_BIT);
    }

    /// Roda a rede `k` sobre o quadro e devolve a imagem reduzida.
    unsafe fn run(&mut self, k: usize, src: Source) -> Option<glow::Texture> {
        if let Err(e) = self.nets[k].prepare(&self.gl, src.w, src.h) {
            log::warn!("Pixel AA: sem memória para a rede: {e}");
            return None;
        }
        self.pack(src, k);
        self.nets[k].record(&self.gl);
        self.nets[k].sized.as_ref().map(|s| s.small)
    }

    /// O tempo por quadro da rede `k`: alguns quadros para a placa se
    /// assentar, depois 16 seguidos, esperando só o último, como no Theme
    /// Hospital.
    unsafe fn time(&mut self, k: usize, src: Source) -> Option<Duration> {
        for _ in 0..4 {
            self.run(k, src)?;
        }
        self.gl.finish();
        let start = Instant::now();
        for _ in 0..16 {
            self.run(k, src)?;
        }
        self.gl.finish();
        Some(start.elapsed() / 16)
    }

    /// A rede para quadros deste tamanho: no primeiro quadro de um tamanho
    /// cada uma é medida, o visual mais próximo primeiro, e fica a primeira
    /// que cabe no orçamento.
    unsafe fn pick(&mut self, src: Source) -> Option<usize> {
        if let Some((size, k)) = self.chosen {
            if size == (src.w, src.h) {
                return (k < self.nets.len()).then_some(k);
            }
        }
        let mut chosen = self.nets.len();
        self.timings = vec![None; self.nets.len()];
        for k in 0..self.nets.len() {
            let t = self.time(k, src);
            self.timings[k] = t;
            if t.is_some_and(|t| t <= self.budget) {
                chosen = k;
                break;
            }
        }
        log::info!("Pixel AA {}x{}: rede {:?}, tempos {:?}", src.w, src.h, (chosen < self.nets.len()).then_some(chosen), self.timings);
        self.chosen = Some(((src.w, src.h), chosen));
        self.last = None;
        (chosen < self.nets.len()).then_some(chosen)
    }

    /// A imagem da rede reduzida ao tamanho do quadro, ou `None` quando a
    /// rede não roda (e o Pixel AA vai direto sobre o quadro). `serial` muda
    /// a cada quadro novo do núcleo: o mesmo quadro não roda a rede de novo.
    pub unsafe fn reduced(&mut self, src: Source, serial: u64) -> Option<glow::Texture> {
        if self.nets.is_empty() || src.w == 0 || src.h == 0 {
            return None;
        }
        if let Some((was, size, k)) = self.last {
            if was == serial && size == (src.w, src.h) {
                return self.nets[k].sized.as_ref().map(|s| s.small);
            }
        }
        let k = self.pick(src)?;
        let out = self.run(k, src);
        self.last = out.map(|_| (serial, (src.w, src.h), k));
        out
    }

    /// Desenha o Pixel AA de `picture` (do tamanho do quadro) no viewport
    /// atual, com o VAO vazio já ligado: `output` em pixels, na orientação
    /// da imagem, e a rotação em passos de 90°.
    pub unsafe fn draw(&self, picture: Source, output: (f32, f32), rotation: u32) {
        let gl = &self.gl;
        let [tex, uvscale, flip, rot, tsize, osize, sharp, rows, _, _] = &self.u;
        gl.use_program(Some(self.shader));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(picture.tex));
        gl.uniform_1_i32(tex.as_ref(), 0);
        gl.uniform_2_f32(uvscale.as_ref(), 1.0, 1.0);
        gl.uniform_1_i32(flip.as_ref(), 0);
        gl.uniform_1_i32(rot.as_ref(), (rotation % 4) as i32);
        gl.uniform_2_f32(tsize.as_ref(), picture.w as f32, picture.h as f32);
        gl.uniform_2_f32(osize.as_ref(), output.0.max(1.0), output.1.max(1.0));
        gl.uniform_1_f32(sharp.as_ref(), SHARPNESS);
        gl.uniform_1_i32(rows.as_ref(), i32::from(picture.bottom_left));
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.use_program(None);
    }
}

impl Drop for PixelAa {
    fn drop(&mut self) {
        let gl = self.gl.clone();
        unsafe {
            for net in &mut self.nets {
                net.delete(&gl);
            }
            if let Some((p, _, _)) = self.pack.take() {
                gl.delete_program(p);
            }
            gl.delete_program(self.shader);
        }
    }
}

impl PixelAa {
    /// A imagem reduzida da rede `k`, fora da escada (para o teste).
    pub unsafe fn reduce_with(&mut self, k: usize, src: Source) -> Option<glow::Texture> {
        (k < self.nets.len()).then(|| self.run(k, src)).flatten()
    }

    /// O tempo por quadro da rede `k` (para o relatório).
    pub unsafe fn measure(&mut self, k: usize, src: Source) -> Option<Duration> {
        (k < self.nets.len()).then(|| self.time(k, src)).flatten()
    }
}

pub mod check;
