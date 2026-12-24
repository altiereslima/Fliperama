# Fliperama

Frontend libretro para Windows x64 com biblioteca de jogos, navegação por controle, configurações por sistema e remapeamento sobre ilustrações dos controles originais.

## Compilação

Use o Rust estável com o alvo `x86_64-pc-windows-msvc`, as ferramentas de compilação C++ do Visual Studio com o Windows SDK e o Git LFS. No PowerShell, a partir da raiz do repositório, execute:

```powershell
git lfs install
git lfs pull
.\build.ps1
```

O script compila o frontend e as ferramentas de empacotamento, monta `target/core.bin` e incorpora o pacote em `dist/Fliperama.exe`. O executável gera o cache dos núcleos e das BIOS sob demanda. A opção `-Offline` usa as dependências do Cargo já disponíveis localmente.

## Captura de tela

Durante um jogo, abra o menu de pausa e selecione **Capturar tela**. Use **← / →** para escolher a resolução e **A** ou **Enter** para salvar. **Print Screen** e **F8** usam a última opção escolhida.

- **Original** é o padrão. Salva os pixels recebidos do núcleo, sem aplicar o filtro ou o zoom do Fliperama. Para capturar em 1×, use a resolução interna nativa nas opções do núcleo quando disponível.
- **Tela** inclui o filtro e o enquadramento na resolução da janela ou da tela cheia.

As capturas ficam em `Screenshots` ao lado do executável, separadas por console. A pasta de cada captura identifica a resolução e o jogo e reúne `quadro.png` e `quadro.json`. As duas opções excluem o menu e os avisos do Fliperama. O [relatório de vídeo](docs/video-e-captura-nativa.md) detalha os formatos, o modo oculto e os testes.

## Estrutura

- `src/` contém o frontend e as ferramentas `pack-core` e `embed-core`.
- `runtime/cores/` contém os núcleos libretro de Windows x64, armazenados no Git LFS.
- `runtime/system/` contém as BIOS e os recursos exigidos pelos núcleos.
- `pack.toml` define as entradas do pacote com caminhos relativos ao manifesto.
- `assets/` contém as fontes tipográficas, os ícones e as ilustrações. O script `tools/gerar_controles.py` usa Pillow para regenerar `assets/controles.zip`.

## Execução e testes

Abra `dist/Fliperama.exe` e selecione as pastas da biblioteca em **Pastas de jogos**. Também é possível abrir um arquivo diretamente pelo explorador do aplicativo. As pastas da biblioteca, as configurações e os dados salvos são locais.

```powershell
cargo test --locked --release --bin fliperama
```
