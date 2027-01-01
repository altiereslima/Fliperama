//! Primitivas de desenho da interface "de sofá" (10-foot UI).

use super::theme::*;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

/// Escala da interface: 1.0 = tela 1080p.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub u: f32,
    pub screen: Rect,
}

impl Metrics {
    pub fn new(screen: Rect) -> Metrics {
        Metrics { u: (screen.height() / 1080.0).max(0.5), screen }
    }
    #[inline]
    pub fn px(&self, v: f32) -> f32 {
        v * self.u
    }
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_array();
    let [br, bg, bb, ba] = b.to_array();
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_premultiplied(l(ar, br), l(ag, bg), l(ab, bb), l(aa, ba))
}

/// Retângulo com gradiente vertical (topo -> base).
pub fn vgradient(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    let i = m.vertices.len() as u32;
    m.vertices.push(Vertex { pos: r.left_top(), uv: WHITE_UV, color: top });
    m.vertices.push(Vertex { pos: r.right_top(), uv: WHITE_UV, color: top });
    m.vertices.push(Vertex { pos: r.right_bottom(), uv: WHITE_UV, color: bottom });
    m.vertices.push(Vertex { pos: r.left_bottom(), uv: WHITE_UV, color: bottom });
    m.add_triangle(i, i + 1, i + 2);
    m.add_triangle(i, i + 2, i + 3);
    p.add(Shape::mesh(m));
}

/// Retângulo arredondado com gradiente vertical — cantos `[nw, ne, se, sw]`.
/// Usado por cima de cartões arredondados (um gradiente reto deixaria os
/// cantos quadrados aparecendo).
pub fn rounded_vgradient(p: &Painter, r: Rect, rad: [f32; 4], top: Color32, bottom: Color32) {
    use std::f32::consts::PI;
    let maxr = r.width().min(r.height()) / 2.0;
    let rad = rad.map(|x| x.clamp(0.0, maxr));
    let corners = [
        (pos2(r.left() + rad[0], r.top() + rad[0]), rad[0], PI, 1.5 * PI),
        (pos2(r.right() - rad[1], r.top() + rad[1]), rad[1], 1.5 * PI, 2.0 * PI),
        (pos2(r.right() - rad[2], r.bottom() - rad[2]), rad[2], 0.0, 0.5 * PI),
        (pos2(r.left() + rad[3], r.bottom() - rad[3]), rad[3], 0.5 * PI, PI),
    ];
    let col = |y: f32| lerp_color(top, bottom, (y - r.top()) / r.height().max(1.0));
    let mut m = Mesh::default();
    let c = r.center();
    m.vertices.push(Vertex { pos: c, uv: WHITE_UV, color: col(c.y) });
    let seg = 10;
    for (cc, rr, a0, a1) in corners {
        for k in 0..=seg {
            let a = a0 + (a1 - a0) * k as f32 / seg as f32;
            let pt = pos2(cc.x + rr * a.cos(), cc.y + rr * a.sin());
            m.vertices.push(Vertex { pos: pt, uv: WHITE_UV, color: col(pt.y) });
        }
    }
    let n = m.vertices.len() as u32 - 1;
    for k in 1..=n {
        m.add_triangle(0, k, if k == n { 1 } else { k + 1 });
    }
    p.add(Shape::mesh(m));
}

/// Retângulo com gradiente horizontal (esquerda -> direita).
pub fn hgradient(p: &Painter, r: Rect, left: Color32, right: Color32) {
    let mut m = Mesh::default();
    m.vertices.push(Vertex { pos: r.left_top(), uv: WHITE_UV, color: left });
    m.vertices.push(Vertex { pos: r.right_top(), uv: WHITE_UV, color: right });
    m.vertices.push(Vertex { pos: r.right_bottom(), uv: WHITE_UV, color: right });
    m.vertices.push(Vertex { pos: r.left_bottom(), uv: WHITE_UV, color: left });
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// Brilho radial suave (centro colorido -> borda transparente).
pub fn glow(p: &Painter, center: Pos2, radius: Vec2Like, color: Color32) {
    let (rx, ry) = radius;
    let mut m = Mesh::default();
    m.vertices.push(Vertex { pos: center, uv: WHITE_UV, color });
    let n = 64;
    let edge = with_alpha(color, 0.0);
    for k in 0..=n {
        let a = k as f32 / n as f32 * std::f32::consts::TAU;
        m.vertices.push(Vertex { pos: pos2(center.x + a.cos() * rx, center.y + a.sin() * ry), uv: WHITE_UV, color: edge });
    }
    for k in 1..=n as u32 {
        m.add_triangle(0, k, k + 1);
    }
    p.add(Shape::mesh(m));
}
pub type Vec2Like = (f32, f32);

/// Fundo da aplicação com brilho na cor do sistema em foco.
pub fn background(p: &Painter, m: &Metrics, tint: Color32, tint2: Color32, t: f64) {
    let r = m.screen;
    vgradient(p, r, Color32::from_rgb(10, 11, 18), Color32::from_rgb(4, 4, 8));
    let wob = (t * 0.25).sin() as f32;
    glow(p, pos2(r.left() + r.width() * (0.22 + 0.03 * wob), r.top() + r.height() * 0.18), (r.width() * 0.6, r.height() * 0.65), with_alpha(tint, 0.30));
    glow(p, pos2(r.right() - r.width() * (0.15 - 0.02 * wob), r.bottom() - r.height() * 0.1), (r.width() * 0.5, r.height() * 0.55), with_alpha(tint2, 0.22));
    // vinheta inferior
    vgradient(p, Rect::from_min_max(pos2(r.left(), r.bottom() - m.px(220.0)), r.max), Color32::TRANSPARENT, Color32::from_black_alpha(170));
}

/// Sombra suave (várias camadas translúcidas).
pub fn shadow(p: &Painter, r: Rect, radius: f32, spread: f32, alpha: f32) {
    let layers = 6;
    for i in 0..layers {
        let k = (i + 1) as f32 / layers as f32;
        let rr = r.expand(spread * k).translate(vec2(0.0, spread * 0.35 * k));
        p.rect_filled(rr, CornerRadius::from(radius + spread * k), Color32::from_black_alpha((alpha * 255.0 / layers as f32 * (1.2 - k)) as u8));
    }
}

/// Cartão: retângulo arredondado com anel de foco animado (`f` = 0..1).
pub fn card(p: &Painter, m: &Metrics, r: Rect, fill: Color32, f: f32) -> Rect {
    let r = scale_rect(r, 1.0 + 0.06 * f);
    let rad = m.px(18.0);
    shadow(p, r, rad, m.px(10.0 + 18.0 * f), 0.55 + 0.25 * f);
    p.rect_filled(r, CornerRadius::from(rad), fill);
    if f > 0.01 {
        p.rect_stroke(r.expand(m.px(3.0)), CornerRadius::from(rad + m.px(3.0)), Stroke::new(m.px(3.5), with_alpha(Color32::WHITE, 0.92 * f)), StrokeKind::Outside);
        p.rect_stroke(r.expand(m.px(9.0)), CornerRadius::from(rad + m.px(9.0)), Stroke::new(m.px(6.0), with_alpha(ACCENT, 0.28 * f)), StrokeKind::Outside);
    } else {
        p.rect_stroke(r, CornerRadius::from(rad), Stroke::new(m.px(1.0), Color32::from_white_alpha(18)), StrokeKind::Inside);
    }
    r
}

pub fn scale_rect(r: Rect, s: f32) -> Rect {
    Rect::from_center_size(r.center(), r.size() * s)
}

/// Texto numa linha, cortado com "…" se passar da largura.
pub fn text_fit(p: &Painter, pos: Pos2, anchor: Align2, text: &str, font: egui::FontId, color: Color32, max_w: f32) -> Rect {
    let mut s = text.to_string();
    let mut g = p.layout_no_wrap(s.clone(), font.clone(), color);
    if g.size().x > max_w {
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let t: String = chars[..mid].iter().collect::<String>() + "…";
            if p.layout_no_wrap(t, font.clone(), color).size().x <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        s = chars[..lo].iter().collect::<String>().trim_end().to_string() + "…";
        g = p.layout_no_wrap(s, font, color);
    }
    let rect = anchor.anchor_size(pos, g.size());
    p.galley(rect.min, g, color);
    rect
}

/// Texto com quebra de linha, limitado a `max_lines`.
pub fn text_wrap(p: &Painter, pos: Pos2, text: &str, font: egui::FontId, color: Color32, width: f32, max_lines: usize) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, width);
    job.wrap.max_rows = max_lines;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('…');
    let g = p.fonts_mut(|f| f.layout_job(job));
    let h = g.size().y;
    p.galley(pos, g, color);
    h
}

/// Indica quando as dicas devem mostrar teclas.
pub static KEYBOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn keyboard_mode() -> bool {
    KEYBOARD.load(std::sync::atomic::Ordering::Relaxed)
}

/// Tecla equivalente a cada botão das dicas.
fn key_for(label: &str) -> &str {
    match label {
        "A" => "Enter",
        "B" => "Esc",
        "X" => "A",
        "Y" => "S",
        "LB" => "Q",
        "RB" => "W",
        "START" => "Tab",
        "SELECT" => "Shift dir.",
        "‹ ›" => "← →",
        other => other,
    }
}

/// Tecla desenhada como "tecla de teclado" (cantos pouco arredondados).
fn key_glyph(p: &Painter, m: &Metrics, center: Pos2, label: &str) -> f32 {
    let h = m.px(32.0);
    let g = p.layout_no_wrap(label.to_string(), bold(m.px(16.0)), Color32::from_rgb(30, 32, 40));
    let w = (g.size().x + m.px(18.0)).max(h);
    let rr = Rect::from_min_size(pos2(center.x - h / 2.0, center.y - h / 2.0), vec2(w, h));
    p.rect_filled(rr.translate(vec2(0.0, m.px(3.0))), CornerRadius::from(m.px(6.0)), Color32::from_rgb(120, 124, 140));
    p.rect_filled(rr, CornerRadius::from(m.px(6.0)), Color32::from_rgb(226, 228, 236));
    p.galley(rr.center() - g.size() / 2.0, g, Color32::from_rgb(30, 32, 40));
    w
}

fn glyph_width(p: &Painter, m: &Metrics, btn: &str) -> f32 {
    if keyboard_mode() {
        let g = p.layout_no_wrap(key_for(btn).to_string(), bold(m.px(16.0)), Color32::WHITE);
        (g.size().x + m.px(18.0)).max(m.px(32.0))
    } else if btn.len() <= 1 {
        m.px(34.0)
    } else {
        p.layout_no_wrap(btn.to_string(), bold(m.px(15.0)), Color32::WHITE).size().x + m.px(20.0)
    }
}

/// Botão do controle (estilo Xbox) desenhado como círculo colorido.
pub fn button_glyph(p: &Painter, m: &Metrics, center: Pos2, label: &str) -> f32 {
    if keyboard_mode() {
        return key_glyph(p, m, center, key_for(label));
    }
    let (bg, fg) = match label {
        "A" => (Color32::from_rgb(76, 175, 80), Color32::WHITE),
        "B" => (Color32::from_rgb(229, 57, 53), Color32::WHITE),
        "X" => (Color32::from_rgb(30, 136, 229), Color32::WHITE),
        "Y" => (Color32::from_rgb(253, 216, 53), Color32::from_rgb(40, 30, 0)),
        _ => (Color32::from_rgb(70, 74, 90), Color32::WHITE),
    };
    let r = m.px(17.0);
    if label.len() <= 1 {
        p.circle_filled(center, r, bg);
        p.text(center, Align2::CENTER_CENTER, label, bold(m.px(19.0)), fg);
        r * 2.0
    } else {
        let g = p.layout_no_wrap(label.to_string(), bold(m.px(15.0)), fg);
        let w = g.size().x + m.px(20.0);
        let rr = Rect::from_center_size(center + vec2(w / 2.0 - r, 0.0), vec2(w, r * 2.0));
        p.rect_filled(rr, CornerRadius::from(r), bg);
        p.galley(rr.center() - g.size() / 2.0, g, fg);
        w
    }
}

/// Barra de dicas no rodapé: [(botão, ação)].
pub fn hints(p: &Painter, m: &Metrics, items: &[(&str, &str)]) {
    let y = m.screen.bottom() - m.px(46.0);
    let mut x = m.screen.right() - m.px(60.0);
    for (btn, label) in items.iter().rev() {
        let g = p.layout_no_wrap(label.to_string(), regular(m.px(21.0)), MUTED);
        x -= g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, MUTED);
        x -= m.px(12.0);
        let w = glyph_width(p, m, btn);
        button_glyph(p, m, pos2(x - w + m.px(17.0), y), btn);
        x -= w + m.px(34.0);
    }
}

/// Item de lista em tela cheia (menus, opções). Retorna o retângulo desenhado.
pub fn list_row(p: &Painter, m: &Metrics, r: Rect, label: &str, value: Option<&str>, focus: f32, icon: Option<&str>) {
    list_row_ex(p, m, r, label, value, focus, icon, false)
}

/// Linha com valor ajustável (mostra ‹ › quando em foco).
pub fn list_row_edit(p: &Painter, m: &Metrics, r: Rect, label: &str, value: Option<&str>, focus: f32, icon: Option<&str>) {
    list_row_ex(p, m, r, label, value, focus, icon, true)
}

#[allow(clippy::too_many_arguments)]
fn list_row_ex(p: &Painter, m: &Metrics, r: Rect, label: &str, value: Option<&str>, focus: f32, icon: Option<&str>, arrows: bool) {
    if focus > 0.01 {
        let rr = r.expand2(vec2(m.px(6.0) * focus, 0.0));
        p.rect_filled(rr, CornerRadius::from(m.px(14.0)), with_alpha(Color32::WHITE, 0.10 + 0.04 * focus));
        p.rect_stroke(rr, CornerRadius::from(m.px(14.0)), Stroke::new(m.px(2.0), with_alpha(Color32::WHITE, 0.55 * focus)), StrokeKind::Inside);
        hgradient(p, Rect::from_min_size(rr.min, vec2(m.px(5.0), rr.height())).shrink2(vec2(0.0, m.px(10.0))), ACCENT, ACCENT2);
    }
    let mut x = r.left() + m.px(24.0);
    if let Some(ic) = icon {
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, ic, icons(m.px(26.0)), if focus > 0.5 { TEXT } else { MUTED });
        x += m.px(46.0);
    }
    let color = lerp_color(Color32::from_rgb(200, 204, 218), Color32::WHITE, focus);
    let vw = value.map(|v| p.layout_no_wrap(v.to_string(), bold(m.px(24.0)), TEXT).size().x + m.px(60.0)).unwrap_or(0.0);
    text_fit(p, pos2(x, r.center().y), Align2::LEFT_CENTER, label, if focus > 0.5 { bold(m.px(26.0)) } else { regular(m.px(26.0)) }, color, r.right() - x - vw - m.px(20.0));
    if let Some(v) = value {
        let vx = r.right() - m.px(24.0);
        let shift = if focus > 0.5 && arrows { m.px(26.0) } else { 0.0 };
        let vr = p.text(pos2(vx - shift, r.center().y), Align2::RIGHT_CENTER, v, bold(m.px(24.0)), if focus > 0.5 && arrows { ACCENT } else { MUTED });
        if focus > 0.5 && arrows {
            // setas ‹ › indicando que dá para mudar com esquerda/direita
            p.text(pos2(vr.left() - m.px(12.0), r.center().y), Align2::RIGHT_CENTER, "‹", bold(m.px(28.0)), MUTED);
            p.text(pos2(vx, r.center().y), Align2::RIGHT_CENTER, "›", bold(m.px(28.0)), MUTED);
        }
    }
}

/// Painel translúcido (vidro escuro).
pub fn glass(p: &Painter, m: &Metrics, r: Rect) {
    shadow(p, r, m.px(26.0), m.px(30.0), 0.6);
    p.rect_filled(r, CornerRadius::from(m.px(26.0)), Color32::from_rgba_unmultiplied(16, 18, 28, 235));
    p.rect_stroke(r, CornerRadius::from(m.px(26.0)), Stroke::new(m.px(1.2), Color32::from_white_alpha(22)), StrokeKind::Inside);
}

/// Imagem preenchendo o retângulo (recorte "cover") com cantos arredondados.
pub fn image_rounded(p: &Painter, tex: &egui::TextureHandle, r: Rect, radius: f32, tint: Color32) {
    let [w, h] = tex.size();
    let (w, h) = (w as f32, h as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let s = (r.width() / w).max(r.height() / h);
    let size = vec2(w * s, h * s);
    let dst = Rect::from_center_size(r.center(), size);
    let uv = Rect::from_min_max(
        pos2((r.left() - dst.left()) / size.x, (r.top() - dst.top()) / size.y),
        pos2((r.right() - dst.left()) / size.x, (r.bottom() - dst.top()) / size.y),
    );
    p.add(egui::epaint::RectShape::filled(r, CornerRadius::from(radius), tint).with_texture(tex.id(), uv));
}

/// Imagem ajustada dentro de um retângulo (modo "contain" ou "cover").
pub fn image_fit(p: &Painter, tex: &egui::TextureHandle, r: Rect, cover: bool, tint: Color32) {
    let [w, h] = tex.size();
    let (w, h) = (w as f32, h as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let s = if cover { (r.width() / w).max(r.height() / h) } else { (r.width() / w).min(r.height() / h) };
    let size = vec2(w * s, h * s);
    let dst = Rect::from_center_size(r.center(), size);
    if cover {
        // recorta a UV para caber
        let vis = dst.intersect(r);
        let uv = Rect::from_min_max(
            pos2((vis.left() - dst.left()) / size.x, (vis.top() - dst.top()) / size.y),
            pos2((vis.right() - dst.left()) / size.x, (vis.bottom() - dst.top()) / size.y),
        );
        p.image(tex.id(), vis, uv, tint);
    } else {
        p.image(tex.id(), dst, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    }
}
