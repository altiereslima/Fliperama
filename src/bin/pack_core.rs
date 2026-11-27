//! Gera o `core.bin` a partir do `pack.toml`.
//! Uso: `cargo run --release --bin pack-core [-- caminho/pack.toml]`

#[path = "../pack.rs"]
#[allow(dead_code)]
mod pack;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Deserialize)]
struct Manifest {
    level: Option<i32>,
    output: String,
    cores_dir: String,
    #[serde(default)]
    dirs: Vec<DirSpec>,
    #[serde(default)]
    files: Vec<FileSpec>,
}

#[derive(Deserialize)]
struct DirSpec {
    src: String,
    dst: String,
}

#[derive(Deserialize)]
struct FileSpec {
    src: Vec<String>,
    dst: String,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(dir).with_context(|| format!("listando {}", dir.display()))? {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_dir() {
            walk(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let manifest_path = std::env::args().nth(1).unwrap_or_else(|| "pack.toml".into());
    let base = Path::new(&manifest_path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let m: Manifest = toml::from_str(&std::fs::read_to_string(&manifest_path)?)?;
    let out_path = base.join(&m.output);
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let t0 = Instant::now();
    let mut w = pack::PackWriter::create(&out_path, m.level.unwrap_or(15))?;
    let (mut raw_total, mut comp_total, mut n) = (0u64, 0u64, 0usize);
    let mut add = |w: &mut pack::PackWriter, name: String, src: &Path| -> Result<()> {
        let data = pack::read_file(src)?;
        if name.starts_with("cores/") && !data.starts_with(b"MZ") {
            bail!("{} não é uma DLL. Se o arquivo estiver no Git LFS, execute git lfs pull.", src.display());
        }
        let (r, c) = w.add(&name, &data)?;
        raw_total += r;
        comp_total += c;
        n += 1;
        println!("{:>7.1} MB -> {:>7.1} MB  {}", r as f64 / 1e6, c as f64 / 1e6, name);
        Ok(())
    };

    // Núcleos
    let cores_dir = base.join(&m.cores_dir);
    let mut cores = Vec::new();
    for entry in std::fs::read_dir(&cores_dir).with_context(|| format!("listando {}", cores_dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dll")) {
            cores.push(path);
        }
    }
    if cores.is_empty() {
        bail!("nenhum núcleo encontrado em {}", cores_dir.display());
    }
    cores.sort();
    for c in &cores {
        let name = format!("cores/{}", c.file_name().unwrap().to_string_lossy().to_ascii_lowercase());
        add(&mut w, name, c)?;
    }
    // Pastas inteiras
    for d in &m.dirs {
        let src = base.join(&d.src);
        let mut files = Vec::new();
        walk(&src, &mut files)?;
        files.sort();
        for f in files {
            let rel = f.strip_prefix(&src)?.to_string_lossy().replace('\\', "/");
            add(&mut w, format!("{}/{}", d.dst.trim_end_matches('/'), rel), &f)?;
        }
    }
    // Arquivos avulsos
    for fs in &m.files {
        for s in &fs.src {
            let p = base.join(s);
            let name = format!("{}/{}", fs.dst.trim_end_matches('/'), p.file_name().unwrap().to_string_lossy());
            add(&mut w, name, &p)?;
        }
    }
    let total = w.finish()?;
    println!(
        "\ncore.bin: {} entradas, {:.1} MB originais -> {:.1} MB ({:.1}s) em {}",
        n,
        raw_total as f64 / 1e6,
        total as f64 / 1e6,
        t0.elapsed().as_secs_f64(),
        out_path.display()
    );
    let _ = comp_total;
    Ok(())
}
