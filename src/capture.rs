//! Exportação de quadros nativos e metadados de vídeo.

use crate::app::Session;
use crate::gfx::FrameSource;
use anyhow::{Context as _, Result};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    #[default]
    Native,
    Screen,
}

impl Resolution {
    pub fn size(self, video: &crate::gfx::Video) -> [u32; 2] {
        match self {
            Self::Native => [video.frame_w, video.frame_h],
            Self::Screen => video.last_target_size,
        }
    }
}

pub fn save(session: &Session, root: &Path, label: &str, resolution: Resolution) -> Result<PathBuf> {
    let runtime = &session.rt;
    let video = &runtime.video;
    let source = video.source.context("origem do quadro indisponível")?;
    let texture = video.texture_size().context("textura do quadro indisponível")?;
    let [width, height] = resolution.size(video);
    let rgba = unsafe {
        match resolution {
            Resolution::Native => video.capture_native().map(|(_, _, pixels)| pixels),
            Resolution::Screen => crate::gfx::read_screen(&video.gl, video.target_fbo, width, height),
        }
    }.context("quadro indisponível")?;
    let system = session.det.system.info();
    let geometry = runtime.av.geometry;
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let metadata = json!({
        "schema_version": 1,
        "system": { "id": system.id, "name": system.name },
        "core": { "id": runtime.core_name, "name": runtime.library_name, "version": runtime.library_version },
        "game": session.det.title(),
        "captured_at_unix_ms": time.as_millis(),
        "frame": {
            "submission": runtime.video_frames,
            "retro_run_index": runtime.last_video_run,
            "retro_runs_completed": runtime.frames,
            "width": video.frame_w,
            "height": video.frame_h,
            "source": source,
            "texture_allocation": texture,
            "source_origin": if matches!(source, FrameSource::OpenGl { bottom_left_origin: true, .. }) {
                "bottom_left"
            } else {
                "top_left"
            },
        },
        "core_geometry": {
            "base_resolution": [geometry.base_width, geometry.base_height],
            "maximum_resolution": [geometry.max_width, geometry.max_height],
            "aspect_ratio": geometry.aspect_ratio,
        },
        "core_options": {
            "exposed": runtime.options.exposed_values(),
            "last_queried": runtime.options.queried_values(),
        },
        "last_presentation": {
            "filter": video.filter.label(),
            "scaling": video.scaling.label(),
            "rotation_quarter_turns": video.rotation,
            "target_size": video.last_target_size,
            "viewport": [video.last_rect.0, video.last_rect.1, video.last_rect.2, video.last_rect.3],
        },
        "image": {
            "file": "quadro.png",
            "resolution": resolution,
            "width": width,
            "height": height,
            "pixel_format": "RGBA8",
            "origin": "top_left",
            "alpha": "opaque",
            "rgba_crc32": format!("{:08x}", crc32fast::hash(&rgba)),
        },
    });

    let parent = root.join(system.id);
    fs::create_dir_all(&parent).context("criando pasta de capturas por sistema")?;
    let name = crate::paths::safe_name(label).chars().filter(|c| !c.is_control()).take(72).collect::<String>();
    let name = if name.trim().is_empty() { "quadro" } else { name.trim() };
    let stamp = format!("{}-{}", time.as_nanos(), std::process::id());
    let destination = parent.join(format!("{name}-{:06}-{stamp}", runtime.video_frames));
    let temporary = parent.join(format!(".captura-{stamp}.tmp"));
    fs::create_dir(&temporary).context("reservando pasta da captura")?;
    let png = temporary.join("quadro.png");
    let json = temporary.join("quadro.json");
    let result = (|| -> Result<()> {
        image::save_buffer_with_format(&png, &rgba, width, height, image::ColorType::Rgba8, image::ImageFormat::Png)
            .context("gravando PNG nativo")?;
        fs::write(&json, serde_json::to_vec_pretty(&metadata)?).context("gravando metadados da captura")?;
        fs::rename(&temporary, &destination).context("publicando PNG e metadados juntos")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&png);
        let _ = fs::remove_file(&json);
        let _ = fs::remove_dir(&temporary);
    }
    result?;
    Ok(destination)
}
