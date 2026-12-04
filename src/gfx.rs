//! Apresentação de vídeo em OpenGL.
//!
//! - Quadros por software (núcleos 2D) são enviados para uma textura.
//! - Núcleos com renderização por hardware (OpenGL) desenham num FBO nosso.
//! - Núcleos Vulkan entregam a imagem lida da GPU (ver `libretro::vulkan`).
//! - O desenho final aplica proporção (letterbox), rotação e filtro de tela.

use glow::HasContext;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Filter {
    /// Pixels nítidos com interpolação só nas bordas (sharp-bilinear).
    #[default]
    Nitido,
    /// Bilinear comum.
    Suave,
    /// Linhas de varredura + máscara (CRT).
    Crt,
    /// Grade de LCD (portáteis).
    Lcd,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Nitido, Filter::Suave, Filter::Crt, Filter::Lcd];
    pub fn label(self) -> &'static str {
        match self {
            Filter::Nitido => "Nítido",
            Filter::Suave => "Suave",
            Filter::Crt => "CRT",
            Filter::Lcd => "LCD",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Scaling {
    /// Mantém a proporção do console, ocupando o máximo da tela.
    #[default]
    Proporcao,
    /// Escala inteira (pixels perfeitos).
    Inteira,
    /// Estica para a tela toda.
    Esticar,
}

impl Scaling {
    pub const ALL: [Scaling; 3] = [Scaling::Proporcao, Scaling::Inteira, Scaling::Esticar];
    pub fn label(self) -> &'static str {
        match self {
            Scaling::Proporcao => "Proporção original",
            Scaling::Inteira => "Escala inteira",
            Scaling::Esticar => "Esticar",
        }
    }
}

/// Enquadramento por jogo. As posições são percentuais da área visível.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Framing {
    pub zoom: i32,
    pub x: i32,
    pub y: i32,
}

impl Default for Framing {
    fn default() -> Self { Self { zoom: 100, x: 0, y: 0 } }
}

impl Framing {
    pub const MIN_ZOOM: i32 = 50;
    pub const MAX_ZOOM: i32 = 300;
    pub const MAX_OFFSET: i32 = 50;

    pub fn bounded(self) -> Self {
        Self {
            zoom: self.zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM),
            x: self.x.clamp(-Self::MAX_OFFSET, Self::MAX_OFFSET),
            y: self.y.clamp(-Self::MAX_OFFSET, Self::MAX_OFFSET),
        }
    }

    fn apply(self, (x, y, w, h): (i32, i32, i32, i32), vw: u32, vh: u32) -> (i32, i32, i32, i32) {
        let f = self.bounded();
        let k = f.zoom as f64 / 100.0;
        let sw = ((w as f64 * k).round() as i32).max(1);
        let sh = ((h as f64 * k).round() as i32).max(1);
        let dx = (vw as f64 * f.x as f64 / 100.0).round() as i32;
        let dy = (vh as f64 * f.y as f64 / 100.0).round() as i32;
        (x + (w - sw) / 2 + dx, y + (h - sh) / 2 - dy, sw, sh)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PixFmt {
    Rgb1555,
    Xrgb8888,
    Rgb565,
}

pub struct HwTarget {
    pub fbo: glow::Framebuffer,
    pub tex: glow::Texture,
    pub depth: Option<glow::Renderbuffer>,
    pub w: u32,
    pub h: u32,
    pub bottom_left: bool,
}

/// Troca entre o contexto GL do núcleo (compartilhado) e o principal.
pub struct SharedCtx {
    pub to_core: Box<dyn Fn()>,
    pub to_main: Box<dyn Fn()>,
}

pub struct Video {
    pub gl: Arc<glow::Context>,
    /// Disponível quando a janela criou um contexto compartilhado.
    pub shared: Option<SharedCtx>,
    /// O núcleo atual roda no contexto compartilhado?
    pub use_shared: bool,
    /// VAO que o núcleo deixou ligado (restaurado antes de cada quadro).
    core_vao: Option<glow::VertexArray>,
    program: glow::Program,
    vao: glow::VertexArray,
    sw_tex: glow::Texture,
    sw_size: (u32, u32),
    pub hw: Option<HwTarget>,
    /// Região válida do último quadro.
    pub frame_w: u32,
    pub frame_h: u32,
    /// O último quadro veio do FBO de hardware?
    pub frame_is_hw: bool,
    pub has_frame: bool,
    pub aspect: f32,
    /// Resolução lógica para escala inteira quando o núcleo entrega vídeo ampliado.
    pub integer_base: Option<(u32, u32)>,
    pub rotation: u32,
    pub filter: Filter,
    pub scaling: Scaling,
    pub framing: Framing,
    u_tex: Option<glow::UniformLocation>,
    u_uvscale: Option<glow::UniformLocation>,
    u_flip: Option<glow::UniformLocation>,
    u_texsize: Option<glow::UniformLocation>,
    u_outsize: Option<glow::UniformLocation>,
    u_mode: Option<glow::UniformLocation>,
    u_rot: Option<glow::UniformLocation>,
    /// Último retângulo de desenho (x, y, w, h) — usado por capturas.
    pub last_rect: (i32, i32, i32, i32),
    /// Framebuffer de destino (None = tela). Usado pelo modo de captura oculto.
    pub target_fbo: Option<glow::Framebuffer>,
}

const VS: &str = r#"#version 330 core
out vec2 v_uv;
uniform vec2 u_uvscale;
uniform int u_flip;
uniform int u_rot;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
    vec2 uv = vec2(p.x, 1.0 - p.y);
    // rotação em passos de 90° (anti-horário, como a libretro)
    for (int i = 0; i < u_rot; i++) { uv = vec2(1.0 - uv.y, uv.x); }
    if (u_flip == 1) uv.y = 1.0 - uv.y;
    v_uv = uv * u_uvscale;
}
"#;

const FS: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 o;
uniform sampler2D u_tex;
uniform vec2 u_texsize;   // tamanho da textura em texels
uniform vec2 u_outsize;   // tamanho do retângulo de saída em pixels
uniform vec2 u_uvscale;
uniform int u_mode;       // 0 nítido, 1 suave, 2 crt, 3 lcd

vec3 fetch_sharp(vec2 uv) {
    vec2 src = u_texsize * u_uvscale;              // tamanho da imagem válida
    vec2 texel = uv * u_texsize;
    vec2 scale = max(floor(u_outsize / src), vec2(1.0));
    vec2 texel_floored = floor(texel);
    vec2 s = fract(texel);
    vec2 region = 0.5 - 0.5 / scale;
    vec2 center_dist = s - 0.5;
    vec2 f = (center_dist - clamp(center_dist, -region, region)) * scale + 0.5;
    vec2 mod_texel = texel_floored + f;
    return texture(u_tex, mod_texel / u_texsize).rgb;
}

void main() {
    vec3 c;
    if (u_mode == 1) {
        c = texture(u_tex, v_uv).rgb;
    } else if (u_mode == 2) {
        // CRT: linhas de varredura suaves + máscara de abertura leve
        vec2 src = u_texsize * u_uvscale;
        vec2 pos = v_uv * u_texsize;
        float y = fract(pos.y);
        vec2 uv = vec2(v_uv.x, (floor(pos.y) + 0.5) / u_texsize.y);
        vec3 a = fetch_sharp(vec2(v_uv.x, v_uv.y));
        vec3 col = pow(a, vec3(2.2));
        float lum = dot(col, vec3(0.3, 0.6, 0.1));
        float beam = mix(0.55, 0.15, clamp(lum, 0.0, 1.0));
        float scan = exp(-pow((y - 0.5) / max(beam, 0.05), 2.0) * 1.1);
        col *= mix(0.35, 1.0, scan) * 1.35;
        float m = mod(gl_FragCoord.x, 3.0);
        vec3 mask = m < 1.0 ? vec3(1.0, 0.82, 0.82) : (m < 2.0 ? vec3(0.82, 1.0, 0.82) : vec3(0.82, 0.82, 1.0));
        if (u_outsize.y / src.y < 2.0) mask = vec3(1.0);
        col *= mask;
        c = pow(clamp(col, 0.0, 1.0), vec3(1.0 / 2.2));
        c = mix(c, c, uv.x * 0.0);
    } else if (u_mode == 3) {
        // LCD: grade entre os pixels
        vec2 pos = v_uv * u_texsize;
        vec2 f = fract(pos);
        vec3 a = fetch_sharp(v_uv);
        vec2 src = u_texsize * u_uvscale;
        float k = clamp((u_outsize.y / src.y - 1.5) / 3.0, 0.0, 1.0);
        float gx = smoothstep(0.0, 0.18, f.x) * smoothstep(1.0, 0.82, f.x);
        float gy = smoothstep(0.0, 0.18, f.y) * smoothstep(1.0, 0.82, f.y);
        c = a * mix(1.0, mix(0.72, 1.0, gx * gy), k) * 1.06;
    } else {
        c = fetch_sharp(v_uv);
    }
    o = vec4(c, 1.0);
}
"#;

unsafe fn compile(gl: &glow::Context) -> glow::Program {
    let program = gl.create_program().expect("programa GL");
    let mut shaders = Vec::new();
    for (ty, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, FS)] {
        let sh = gl.create_shader(ty).expect("shader GL");
        gl.shader_source(sh, src);
        gl.compile_shader(sh);
        if !gl.get_shader_compile_status(sh) {
            panic!("erro no shader: {}", gl.get_shader_info_log(sh));
        }
        gl.attach_shader(program, sh);
        shaders.push(sh);
    }
    gl.link_program(program);
    if !gl.get_program_link_status(program) {
        panic!("erro ao ligar shader: {}", gl.get_program_info_log(program));
    }
    for sh in shaders {
        gl.detach_shader(program, sh);
        gl.delete_shader(sh);
    }
    program
}

impl Video {
    pub fn new(gl: Arc<glow::Context>) -> Video {
        unsafe {
            let program = compile(&gl);
            let vao = gl.create_vertex_array().unwrap();
            let sw_tex = gl.create_texture().unwrap();
            gl.bind_texture(glow::TEXTURE_2D, Some(sw_tex));
            set_tex_params(&gl);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, 4, 4, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&[0u8; 64])));
            let u = |n: &str| gl.get_uniform_location(program, n);
            Video {
                u_tex: u("u_tex"),
                u_uvscale: u("u_uvscale"),
                u_flip: u("u_flip"),
                u_texsize: u("u_texsize"),
                u_outsize: u("u_outsize"),
                u_mode: u("u_mode"),
                u_rot: u("u_rot"),
                gl,
                shared: None,
                use_shared: false,
                core_vao: None,
                program,
                vao,
                sw_tex,
                sw_size: (4, 4),
                hw: None,
                frame_w: 0,
                frame_h: 0,
                frame_is_hw: false,
                has_frame: false,
                aspect: 4.0 / 3.0,
                rotation: 0,
                filter: Filter::Nitido,
                scaling: Scaling::Proporcao,
                framing: Framing::default(),
                integer_base: None,
                last_rect: (0, 0, 0, 0),
                target_fbo: None,
            }
        }
    }

    /// Envia um quadro de software para a textura.
    pub unsafe fn upload_sw(&mut self, data: *const u8, w: u32, h: u32, pitch: usize, fmt: PixFmt) {
        let gl = &self.gl;
        let (bpp, ifmt, efmt, ety) = match fmt {
            PixFmt::Xrgb8888 => (4, glow::RGBA8, glow::BGRA, glow::UNSIGNED_INT_8_8_8_8_REV),
            PixFmt::Rgb565 => (2, glow::RGB8, glow::RGB, glow::UNSIGNED_SHORT_5_6_5),
            PixFmt::Rgb1555 => (2, glow::RGB5_A1, glow::BGRA, glow::UNSIGNED_SHORT_1_5_5_5_REV),
        };
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.sw_tex));
        if self.sw_size.0 < w || self.sw_size.1 < h {
            let nw = w.next_power_of_two().max(256);
            let nh = h.next_power_of_two().max(256);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, ifmt as i32, nw as i32, nh as i32, 0, efmt, ety, glow::PixelUnpackData::Slice(None));
            self.sw_size = (nw, nh);
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, if bpp == 4 { 4 } else { 2 });
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, (pitch / bpp) as i32);
        let len = pitch * (h as usize - 1) + w as usize * bpp;
        let slice = std::slice::from_raw_parts(data, len);
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w as i32, h as i32, efmt, ety, glow::PixelUnpackData::Slice(Some(slice)));
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        self.frame_w = w;
        self.frame_h = h;
        self.frame_is_hw = false;
        self.has_frame = true;
    }

    /// Envia um quadro RGBA8 já pronto (usado pela ponte Vulkan).
    pub unsafe fn upload_rgba(&mut self, data: &[u8], w: u32, h: u32, flip: bool) {
        let gl = &self.gl;
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.sw_tex));
        if self.sw_size.0 < w || self.sw_size.1 < h {
            let nw = w.next_power_of_two().max(256);
            let nh = h.next_power_of_two().max(256);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, nw as i32, nh as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            self.sw_size = (nw, nh);
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(data)));
        self.frame_w = w;
        self.frame_h = h;
        self.frame_is_hw = false;
        self.has_frame = true;
        let _ = flip;
    }

    /// Cria (ou recria) o FBO onde núcleos OpenGL desenham.
    pub unsafe fn setup_hw(&mut self, w: u32, h: u32, depth: bool, stencil: bool, bottom_left: bool) {
        if self.use_shared {
            if let Some(s) = &self.shared {
                (s.to_core)();
            }
        }
        self.setup_hw_inner(w, h, depth, stencil, bottom_left);
        if self.use_shared {
            if let Some(s) = &self.shared {
                self.gl.flush();
                (s.to_main)();
            }
        }
    }

    unsafe fn setup_hw_inner(&mut self, w: u32, h: u32, depth: bool, stencil: bool, bottom_left: bool) {
        let gl = &self.gl;
        if let Some(old) = self.hw.take() {
            gl.delete_framebuffer(old.fbo);
            gl.delete_texture(old.tex);
            if let Some(d) = old.depth {
                gl.delete_renderbuffer(d);
            }
        }
        let w = w.max(16);
        let h = h.max(16);
        let tex = gl.create_texture().unwrap();
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        set_tex_params(gl);
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        let fbo = gl.create_framebuffer().unwrap();
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        let depth_rb = if depth || stencil {
            let rb = gl.create_renderbuffer().unwrap();
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(rb));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH24_STENCIL8, w as i32, h as i32);
            let att = if stencil { glow::DEPTH_STENCIL_ATTACHMENT } else { glow::DEPTH_ATTACHMENT };
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, att, glow::RENDERBUFFER, Some(rb));
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            Some(rb)
        } else {
            None
        };
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT | glow::STENCIL_BUFFER_BIT);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        self.hw = Some(HwTarget { fbo, tex, depth: depth_rb, w, h, bottom_left });
    }

    pub fn hw_fbo_id(&self) -> usize {
        self.hw.as_ref().map(|h| h.fbo.0.get() as usize).unwrap_or(0)
    }

    pub fn hw_frame(&mut self, w: u32, h: u32) {
        self.frame_w = w;
        self.frame_h = h;
        self.frame_is_hw = true;
        self.has_frame = true;
    }

    /// Antes de devolver o controle ao núcleo.
    pub unsafe fn before_core(&self) {
        if self.use_shared {
            // contexto próprio do núcleo: estado dele fica intacto entre quadros
            if let Some(s) = &self.shared {
                (s.to_core)();
            }
            return;
        }
        let gl = &self.gl;
        gl.bind_vertex_array(self.core_vao);
        gl.use_program(None);
        if let Some(hw) = &self.hw {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(hw.fbo));
            gl.viewport(0, 0, hw.w as i32, hw.h as i32);
        }
    }

    /// Depois do quadro do núcleo: volta ao contexto principal e limpa o estado.
    pub unsafe fn after_core(&mut self) {
        if self.use_shared {
            if let Some(s) = &self.shared {
                let fence = self.gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0).ok();
                self.gl.flush();
                (s.to_main)();
                if let Some(f) = fence {
                    self.gl.wait_sync(f, 0, glow::TIMEOUT_IGNORED);
                    self.gl.delete_sync(f);
                }
            }
        } else if self.hw.is_some() {
            let v = self.gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING);
            self.core_vao = std::num::NonZeroU32::new(v as u32).map(glow::NativeVertexArray);
        }
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_vertex_array(None);
        gl.use_program(None);
        gl.active_texture(glow::TEXTURE0);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::FRAMEBUFFER_SRGB);
        gl.disable(glow::PRIMITIVE_RESTART);
        gl.color_mask(true, true, true, true);
        gl.depth_mask(true);
        gl.stencil_mask(0xFF);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
        gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
    }

    /// Retângulo (x, y, w, h) da imagem dentro de uma área de `vw x vh`.
    pub fn compute_rect(&self, vw: u32, vh: u32) -> (i32, i32, i32, i32) {
        if self.frame_w == 0 || self.frame_h == 0 {
            return (0, 0, vw as i32, vh as i32);
        }
        let rotated = self.rotation % 2 == 1;
        let mut aspect = if self.aspect > 0.0 { self.aspect } else { self.frame_w as f32 / self.frame_h as f32 };
        if rotated {
            aspect = 1.0 / aspect;
        }
        let rect = match self.scaling {
            Scaling::Esticar => (0, 0, vw as i32, vh as i32),
            Scaling::Proporcao | Scaling::Inteira => {
                let (fw, fh) = (vw as f32, vh as f32);
                let (mut w, mut h) = if fw / fh > aspect { (fh * aspect, fh) } else { (fw, fw / aspect) };
                if self.scaling == Scaling::Inteira {
                    let (base_w, base_h) = self.integer_base.unwrap_or((self.frame_w, self.frame_h));
                    let src_h = if rotated { base_w } else { base_h } as f32;
                    let k = (h / src_h).floor().max(1.0);
                    h = src_h * k;
                    w = h * aspect;
                    if w > fw {
                        w = fw;
                    }
                }
                let x = ((fw - w) / 2.0).round() as i32;
                let y = ((fh - h) / 2.0).round() as i32;
                (x, y, w.round() as i32, h.round() as i32)
            }
        };
        self.framing.apply(rect, vw, vh)
    }

    /// Desenha o quadro atual na tela (framebuffer 0), com letterbox preto.
    pub unsafe fn draw(&mut self, vw: u32, vh: u32) {
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, self.target_fbo);
        gl.viewport(0, 0, vw as i32, vh as i32);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        if !self.has_frame {
            return;
        }
        let (x, y, w, h) = self.compute_rect(vw, vh);
        self.last_rect = (x, y, w, h);
        gl.viewport(x, y, w, h);
        let (tex, tw, th, flip) = match (&self.hw, self.frame_is_hw) {
            (Some(hw), true) => (hw.tex, hw.w, hw.h, hw.bottom_left),
            _ => (self.sw_tex, self.sw_size.0, self.sw_size.1, false),
        };
        gl.use_program(Some(self.program));
        gl.bind_vertex_array(Some(self.vao));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        let linear = !matches!(self.filter, Filter::Nitido) || true;
        let f = if linear { glow::LINEAR } else { glow::NEAREST } as i32;
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, f);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, f);
        let us = (self.frame_w as f32 / tw as f32, self.frame_h as f32 / th as f32);
        gl.uniform_1_i32(self.u_tex.as_ref(), 0);
        gl.uniform_2_f32(self.u_uvscale.as_ref(), us.0, us.1);
        gl.uniform_1_i32(self.u_flip.as_ref(), flip as i32);
        gl.uniform_1_i32(self.u_rot.as_ref(), (self.rotation % 4) as i32);
        gl.uniform_2_f32(self.u_texsize.as_ref(), tw as f32, th as f32);
        let (ow, oh) = if self.rotation % 2 == 1 { (h, w) } else { (w, h) };
        gl.uniform_2_f32(self.u_outsize.as_ref(), ow as f32, oh as f32);
        let mode = match self.filter {
            Filter::Nitido => 0,
            Filter::Suave => 1,
            Filter::Crt => 2,
            Filter::Lcd => 3,
        };
        gl.uniform_1_i32(self.u_mode.as_ref(), mode);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.bind_vertex_array(None);
        gl.use_program(None);
        gl.viewport(0, 0, vw as i32, vh as i32);
    }

    /// Lê o quadro atual (sem filtro) como RGBA — miniaturas de save state e testes.
    pub unsafe fn capture(&self, max_w: u32) -> Option<(u32, u32, Vec<u8>)> {
        if !self.has_frame || self.frame_w == 0 {
            return None;
        }
        let gl = &self.gl;
        let (tex, flip) = match (&self.hw, self.frame_is_hw) {
            (Some(hw), true) => (hw.tex, hw.bottom_left),
            _ => (self.sw_tex, false),
        };
        let fbo = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::READ_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        let (w, h) = (self.frame_w, self.frame_h);
        let mut px = vec![0u8; (w * h * 4) as usize];
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(0, 0, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        gl.delete_framebuffer(fbo);
        if flip {
            let row = (w * 4) as usize;
            for y in 0..(h as usize / 2) {
                let (a, b) = px.split_at_mut((h as usize - 1 - y) * row);
                a[y * row..y * row + row].swap_with_slice(&mut b[..row]);
            }
        }
        for p in px.chunks_exact_mut(4) {
            p[3] = 255;
        }
        // reduz para miniatura
        if w > max_w {
            let k = (w as f32 / max_w as f32).ceil() as u32;
            let (nw, nh) = (w / k, h / k);
            let mut out = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    let s = (((y * k) * w + x * k) * 4) as usize;
                    let d = ((y * nw + x) * 4) as usize;
                    out[d..d + 4].copy_from_slice(&px[s..s + 4]);
                }
            }
            return Some((nw, nh, out));
        }
        Some((w, h, px))
    }
}

unsafe fn set_tex_params(gl: &glow::Context) {
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
}
