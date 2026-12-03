//! Ícones em pixel art (atlas 21x28 de células 32x32, sem fundo) usados nos
//! cartões de sistema, na tela de carregamento e no mosaico retrô do fundo.

use crate::systems::System;
use egui::{pos2, vec2, Color32, Painter, Rect, TextureHandle};

pub const CELL: f32 = 32.0;
const COLS: usize = 21;
/// 28 linhas do atlas original + 1 linha de ícones próprios (ex.: Amiga recolorido).
const ROWS: usize = 29;
const ZEEBO_CELL: (u8, u8) = (23, 20);
const ZEEBO_IN_CONSOLES: (u32, u32) = (742, 877);

pub struct Sprites {
    pub tex: TextureHandle,
    /// Células que têm desenho (para o mosaico).
    pub cells: Vec<(u8, u8)>,
}

impl Sprites {
    pub fn load(ctx: &egui::Context, zeebo_sheet: Option<&std::path::Path>) -> Option<Sprites> {
        let mut img = image::load_from_memory(include_bytes!("../../assets/sprites.png")).ok()?.into_rgba8();
        if let Some(sheet) = zeebo_sheet {
            load_zeebo_icon(&mut img, sheet);
        }
        let (w, h) = img.dimensions();
        let mut cells = Vec::new();
        // a linha de ícones próprios não entra no mosaico (tem tamanhos livres)
        for r in 0..ROWS - 1 {
            for c in 0..COLS {
                let mut n = 0;
                for y in 0..32 {
                    for x in 0..32 {
                        if img.get_pixel((c * 32 + x) as u32, (r * 32 + y) as u32)[3] > 0 {
                            n += 1;
                        }
                    }
                }
                if n > 120 {
                    cells.push((r as u8, c as u8));
                }
            }
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
        let tex = ctx.load_texture("sprites", ci, egui::TextureOptions::NEAREST);
        Some(Sprites { tex, cells })
    }

    fn uv(&self, cell: (u8, u8)) -> Rect {
        let (x, y, w, h) = icon_px(cell);
        let (aw, ah) = (COLS as f32 * CELL, ROWS as f32 * CELL);
        Rect::from_min_max(pos2(x / aw, y / ah), pos2((x + w) / aw, (y + h) / ah))
    }

    /// Desenha a célula em `rect` (use tamanhos múltiplos de 32 px para nitidez).
    /// Ícones próprios com tamanho diferente de 32x32 mantêm a proporção e a
    /// mesma escala inteira dos demais, centralizados no quadrado.
    pub fn draw(&self, p: &Painter, rect: Rect, cell: (u8, u8), tint: Color32) {
        let (_, _, w, h) = icon_px(cell);
        let k = rect.width() / CELL;
        let dst = Rect::from_center_size(rect.center(), vec2(w * k, h * k));
        p.image(self.tex.id(), dst, self.uv(cell), tint);
    }

    /// Desenha com sombra projetada "de pixel" (deslocada), estilo 16 bits.
    pub fn draw_shadowed(&self, p: &Painter, rect: Rect, cell: (u8, u8), px: f32) {
        self.draw(p, rect.translate(vec2(px, px)), cell, Color32::from_black_alpha(110));
        self.draw(p, rect, cell, Color32::WHITE);
    }
}

fn load_zeebo_icon(atlas: &mut image::RgbaImage, sheet: &std::path::Path) {
    let Ok(sheet) = image::open(sheet).map(|img| img.into_rgba8()) else { return };
    let (x, y) = ZEEBO_IN_CONSOLES;
    const SIZE: u32 = CELL as u32;
    if x + SIZE > sheet.width() || y + SIZE > sheet.height() {
        return;
    }
    let mut sprite = image::imageops::crop_imm(&sheet, x, y, SIZE, SIZE).to_image();
    for px in sprite.pixels_mut() {
        if *px == image::Rgba([192, 192, 192, 255]) {
            px.0[3] = 0;
        }
    }
    if sprite.pixels().any(|p| p.0[3] != 0) {
        let (row, col) = ZEEBO_CELL;
        image::imageops::replace(atlas, &sprite, i64::from(col) * i64::from(SIZE), i64::from(row) * i64::from(SIZE));
    }
}

/// Ícone do Amiga 500 (35x24) usado na célula 6,18 da
/// folha original — ele passa da grade de 32 px, então fica guardado inteiro
/// na linha extra do atlas para não ser cortado.
pub const AMIGA_500: (u8, u8) = (28, 0);

/// Retângulo do ícone no atlas, em pixels (x, y, largura, altura).
pub(crate) fn icon_px(cell: (u8, u8)) -> (f32, f32, f32, f32) {
    if cell == AMIGA_500 {
        return (0.0, 28.0 * CELL + 4.0, 35.0, 24.0);
    }
    (cell.1 as f32 * CELL, cell.0 as f32 * CELL, CELL, CELL)
}

/// Escala inteira (em pixels físicos) mais próxima de `target` para uma célula de 32 px.
pub fn snap(target: f32) -> f32 {
    (target / CELL).round().max(1.0) * CELL
}

pub fn system_icon(s: System) -> (u8, u8) {
    use System::*;
    match s {
        Nes => (18, 11),
        MasterSystem => (12, 18),
        MegaDrive => (10, 20),
        Snes => (18, 18),
        GameBoy => (18, 5),
        GameBoyColor => (9, 8),
        GameBoyAdvance => (24, 7),
        Sega32x => (0, 10),
        SegaCd => (5, 10),
        NeoGeo => (9, 11),
        NeoGeoCd => (11, 11),
        Jaguar => (2, 9),
        Panasonic3do => (0, 0),
        Playstation => (4, 15),
        Saturn => (22, 18),
        N64 => (0, 11),
        Dreamcast => (18, 20),
        Playstation2 => (6, 15),
        Psp => (28, 2),
        NeoGeoPocket => (28, 3),
        NeoGeoPocketColor => (28, 4),
        PhilipsCdI => (28, 5),
        GameCube => (28, 6),
        Amiga => AMIGA_500,
        Msx => (1, 17),
        Msx2 => (21, 20),
        GameGear => (19, 5),
        Dos => (22, 20),
        Arcade => (4, 0),
        Xbox => (12, 20),
        Xbox360 => (15, 20),
        Zeebo => ZEEBO_CELL,
        PcEngine | PcEngineCd => (9, 19),
        Atari2600 => (5, 0),
    }
}

pub const ARCADE_CABINET: (u8, u8) = (4, 0);

/// Mosaico retrô: ícones espalhados, rolando devagar na diagonal, bem sutis.
pub fn mosaic(p: &Painter, screen: Rect, sprites: &Sprites, u: f32, t: f64, alpha: f32) {
    if sprites.cells.is_empty() {
        return;
    }
    let size = snap(64.0 * u);
    let step = size * 1.75;
    let speed = 14.0 * u as f64;
    let off = (t * speed) as f32 % step;
    let base = (t * speed / step as f64).floor() as i64;
    let cols = (screen.width() / step).ceil() as i64 + 2;
    let rows = (screen.height() / step).ceil() as i64 + 2;
    let tint = Color32::from_white_alpha((alpha * 255.0) as u8);
    for j in -1..rows {
        for i in -1..cols {
            // linhas alternadas deslocadas (padrão em tijolo)
            let stagger = if j.rem_euclid(2) == 1 { step * 0.5 } else { 0.0 };
            let x = screen.left() + i as f32 * step + stagger - off;
            let y = screen.top() + j as f32 * step - off;
            // célula estável por posição no "mundo" (não troca enquanto rola)
            let (wi, wj) = (i + base, j + base);
            let h = (wi.wrapping_mul(73856093) ^ wj.wrapping_mul(19349663)) as u64;
            let h = h ^ (h >> 13);
            let cell = sprites.cells[(h as usize) % sprites.cells.len()];
            sprites.draw(p, Rect::from_min_size(pos2(x, y), vec2(size, size)), cell, tint);
        }
    }
}

/// Linhas de varredura horizontais (efeito de TV de tubo) — sutis.
pub fn scanlines(p: &Painter, screen: Rect, u: f32, alpha: f32) {
    let gap = (3.0 * u).round().max(2.0);
    let h = (gap / 3.0).max(1.0);
    let color = Color32::from_black_alpha((alpha * 255.0) as u8);
    let mut mesh = egui::epaint::Mesh::default();
    let mut y = screen.top();
    while y < screen.bottom() {
        let r = Rect::from_min_size(pos2(screen.left(), y), vec2(screen.width(), h));
        mesh.add_colored_rect(r, color);
        y += gap;
    }
    p.add(egui::Shape::mesh(mesh));
}
