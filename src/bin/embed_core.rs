//! Junta o `core.bin` ao fim do `Fliperama.exe`, gerando um executável único.
//! Uso: `cargo run --release --bin embed-core -- <fliperama.exe> <core.bin> <saída.exe>`

#[path = "../pack.rs"]
#[allow(dead_code)]
mod pack;

use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        bail!("uso: embed-core <fliperama.exe> <core.bin> <saída.exe>");
    }
    let (exe, core, out) = (PathBuf::from(&args[0]), PathBuf::from(&args[1]), PathBuf::from(&args[2]));
    let exe_bytes = std::fs::read(&exe).with_context(|| format!("lendo {}", exe.display()))?;
    if exe_bytes.len() >= 8 && &exe_bytes[exe_bytes.len() - 8..] == pack::EMBED_MAGIC {
        bail!("{} já tem um pacote embutido; use o executável recém-compilado", exe.display());
    }
    let core_bytes = std::fs::read(&core).with_context(|| format!("lendo {}", core.display()))?;
    if core_bytes.len() < 8 || &core_bytes[0..8] != pack::MAGIC {
        bail!("{} não é um core.bin", core.display());
    }
    // valida o pacote antes de juntar
    let p = pack::Pack::open(&core)?;
    let n = p.entries().len();

    let tmp = out.with_extension("tmp");
    {
        let mut w = BufWriter::new(File::create(&tmp).with_context(|| format!("criando {}", tmp.display()))?);
        w.write_all(&exe_bytes)?;
        let base = exe_bytes.len() as u64;
        w.write_all(&core_bytes)?;
        w.write_all(&base.to_le_bytes())?;
        w.write_all(&(core_bytes.len() as u64).to_le_bytes())?;
        w.write_all(pack::EMBED_MAGIC)?;
        w.flush()?;
    }
    std::fs::rename(&tmp, &out).with_context(|| format!("gravando {}", out.display()))?;
    // confere lendo de volta
    let back = pack::Pack::open_embedded(&out)?.context("pacote embutido não encontrado após gravar")?;
    if back.entries().len() != n {
        bail!("pacote embutido difere do core.bin");
    }
    println!(
        "{} ({:.1} MB): executável {:.1} MB + pacote {:.1} MB com {} arquivos",
        out.display(),
        (exe_bytes.len() + core_bytes.len()) as f64 / 1048576.0,
        exe_bytes.len() as f64 / 1048576.0,
        core_bytes.len() as f64 / 1048576.0,
        n
    );
    Ok(())
}
