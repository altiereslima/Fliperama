//! Tema visual: fontes (Inter), cores e estilo base do egui.

use egui::{Color32, FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(8, 9, 14);
pub const PANEL: Color32 = Color32::from_rgb(20, 22, 32);
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 245);
pub const MUTED: Color32 = Color32::from_rgb(150, 156, 175);
pub const ACCENT: Color32 = Color32::from_rgb(255, 72, 120);
pub const ACCENT2: Color32 = Color32::from_rgb(122, 92, 255);

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/Inter-Regular.ttf"))));
    fonts.font_data.insert("inter-bold".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/Inter-Bold.ttf"))));
    // Ícones do Windows 11 (Segoe Fluent Icons), carregados do sistema.
    if let Some(windows_dir) = std::env::var_os("SystemRoot") {
        let fonts_dir = std::path::PathBuf::from(windows_dir).join("Fonts");
        for name in ["SegoeIcons.ttf", "segmdl2.ttf"] {
            if let Ok(data) = std::fs::read(fonts_dir.join(name)) {
                fonts.font_data.insert("icons".into(), Arc::new(FontData::from_owned(data)));
                break;
            }
        }
    }
    let has_icons = fonts.font_data.contains_key("icons");
    let mut prop = vec!["inter".to_string()];
    let mut bold = vec!["inter-bold".to_string(), "inter".to_string()];
    if has_icons {
        prop.push("icons".into());
        bold.push("icons".into());
    }
    fonts.families.insert(FontFamily::Proportional, prop.clone());
    fonts.families.insert(FontFamily::Monospace, prop);
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    if has_icons {
        fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into(), "inter".into()]);
    } else {
        fonts.families.insert(FontFamily::Name("icons".into()), vec!["inter".into()]);
    }
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = PANEL;
    v.override_text_color = Some(TEXT);
    ctx.set_visuals(v);
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn regular(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Proportional)
}

pub fn icons(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("icons".into()))
}
