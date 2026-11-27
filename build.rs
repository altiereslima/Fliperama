fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=src/shim.c");
    // Ícone + manifesto (UTF-8 como code page ANSI, DPI por monitor, caminhos longos).
    // O manifesto UTF-8 é essencial: os núcleos libretro usam fopen() com char*,
    // então caminhos com acentos (ex.: "núcleos", "Genérico") só funcionam assim.
    embed_resource::compile_for("assets/app.rc", ["fliperama"], embed_resource::NONE);
    // Shim C do log variádico da libretro.
    cc::Build::new().file("src/shim.c").warnings(false).compile("fliperama_shim");
}
