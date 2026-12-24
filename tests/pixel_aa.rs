//! O filtro Pixel AA dá a mesma imagem que o do Theme Hospital, dentro de
//! 1/255 por canal, pelos três caminhos de vídeo; a escada desce sozinha
//! quando a rede não cabe. Roda o executável no modo de prova
//! (`--teste-pixel-aa`), numa janela oculta: precisa de uma placa com
//! OpenGL 4.3. As referências em `tests/pixel_aa/` vieram do código do
//! Theme Hospital (`ThemeHdNet::reduce` e `Sdl3Platform::capture`).

use std::process::Command;

#[test]
fn pixel_aa_matches_theme_hospital() {
    let refs = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pixel_aa");
    let out = std::env::temp_dir().join("fliperama-teste-pixel-aa");
    let run = Command::new(env!("CARGO_BIN_EXE_fliperama"))
        .args(["--teste-pixel-aa", refs])
        .arg(&out)
        .output()
        .expect("o executável roda");
    let report = String::from_utf8_lossy(&run.stdout);
    println!("{report}{}", String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "o Pixel AA não bateu com o do Theme Hospital:\n{report}");
    assert!(report.contains("TUDO OK"));
}
