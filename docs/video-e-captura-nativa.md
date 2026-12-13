# Fliperama · Vídeo e captura nativa

## Caminho do quadro até a tela

O quadro registrado em `retro_video_refresh` tem largura, altura e, no modo software, pitch em bytes. Um callback nulo repete a imagem. `retro_get_system_av_info`, `SET_SYSTEM_AV_INFO` e `SET_GEOMETRY` informam a geometria usada para alocação e apresentação. No Mario Kart 64, por exemplo, o núcleo informou 640 × 480 de base e enviou um quadro de 640 × 240. A leitura usa as dimensões efetivamente entregues. [ABI libretro](https://raw.githubusercontent.com/libretro/libretro-common/master/include/libretro.h)

| Origem | Caminho até o filtro |
| --- | --- |
| Software | A região recebida é enviada em sua resolução original para uma textura RGBA8 reutilizável. O pitch precisa cobrir os pixels de cada linha. O upload usa o comprimento de linha do OpenGL quando o pitch corresponde a uma quantidade inteira de pixels. Nos demais casos, copia apenas os bytes visíveis de cada linha para um buffer reutilizável. |
| OpenGL | O núcleo escreve diretamente no framebuffer do Fliperama, com textura RGBA8 e profundidade ou stencil quando solicitados. A alocação segue a geometria máxima e a área ativa usa o tamanho do callback. Núcleos com contexto compartilhado sincronizam a textura por fence. `bottom_left_origin` controla a orientação. |
| Vulkan | A ponte copia o mip e a camada base da view para um buffer linear de CPU, reorganiza BGRA ou aplica o mapeamento da view quando necessário e carrega RGBA8 no OpenGL. A cópia conserva a largura e altura do callback. [Interface libretro Vulkan](https://raw.githubusercontent.com/libretro/libretro-common/master/include/libretro_vulkan.h) |

No Windows x64, `XRGB8888` ocupa quatro bytes na ordem B, G, R, X. `RGB565` usa 5, 6 e 5 bits de vermelho, verde e azul, respectivamente. `0RGB1555` usa 5 bits por canal e tem o bit superior reservado. O OpenGL expande os canais de 5 e 6 bits para 8 bits no upload. Fixar a textura de software em RGBA8 corrige a perda de precisão quando o núcleo negocia outro formato com as mesmas dimensões. Antes, o formato de armazenamento também dependia do quadro que havia provocado a última realocação. [Formatos libretro](https://raw.githubusercontent.com/libretro/libretro-common/master/include/libretro.h)

A textura pode ser maior que a área ativa. O shader recebe `u_uvscale = tamanho do quadro / tamanho da textura`. O centro de cada texel fica em `(i + 0,5) / tamanho da textura`. Suave, Nítido, CRT e LCD limitam a coordenada aos centros do primeiro e do último texel ativo. Isso impede que a interpolação linear alcance o preenchimento da textura.

`!matches!(self.filter, Filter::Nitido) || true` sempre selecionava a amostragem linear. Nítido é sharp-bilinear e depende de `GL_LINEAR` para interpolar nas transições em escalas fracionárias. O código agora seleciona esse sampler explicitamente e desvincula o sampler que um núcleo pode ter deixado na unidade zero. O fator inteiro usado por Nítido, CRT e LCD é calculado na CPU a partir das dimensões inteiras. A divisão aproximada da GPU podia baixar o fator de `2` para `1` ou de `3` para `2` quando o resultado passava por `floor`.

A inversão vertical e a rotação operam nas coordenadas de exibição. A proporção, a escala e o enquadramento calculam o retângulo de saída em pixels físicos da janela. No modo `--shot`, o destino tem 1920 × 1080. O shader escreve nesse retângulo em uma única etapa de apresentação. O egui compõe a interface depois do vídeo. As texturas de passagem são RGBA8 e a apresentação do jogo desabilita `FRAMEBUFFER_SRGB`. A ponte Vulkan preserva os códigos armazenados em imagens sRGB de 8 bits. O filtro CRT aplica suas próprias operações de gama somente na apresentação.

### Regressão dos filtros

As comparações usaram uma RTX 2060 SUPER com OpenGL 3.3 e driver 617.14. O teste executa os shaders da revisão de referência e do código atual com o mesmo quadro, em texturas com e sem preenchimento, cinco tamanhos de saída e casos de rotação e inversão. O CSV registra as 20 combinações dos quatro filtros.

| Teste | Resultado |
| --- | --- |
| Influência do preenchimento, modos Nítido, Suave, CRT e LCD | Diferença máxima anterior de 92 níveis por canal. Após limitar a amostragem à área ativa, o máximo medido foi 1 nível em 255, decorrente da precisão da amostragem. |
| Nítido em escala inteira 2× | A versão anterior divergiu de uma repetição exata em 4.176 pixels no quadro de saída 74 × 58. A versão atual deu 0 divergências. |
| Nítido em escala inteira 3× | A versão anterior divergiu em 6.264 pixels no quadro de saída 111 × 87. A versão atual deu 0 divergências. |
| Nítido em escala inteira 4× no executável | Os 1.048.576 pixels da área de jogo coincidiram com a repetição exata dos pixels nativos. |
| Nítido em escala fracionária 117 × 97 | Forçar `GL_NEAREST` mudou 5.553 pixels em relação à interpolação linear usada pelo filtro. |

## Capturas do jogo

Em **Capturar tela** no menu de pausa, use esquerda e direita para alternar entre **Original** e **Tela**. O menu mostra as dimensões em pixels. Confirme com **A** ou **Enter**. **Print Screen** e **F8** usam a mesma preferência, salva em `capture_resolution` na configuração. O jogo permanece pausado ao capturar pelo menu.

**Original** salva o quadro do núcleo em `%APPDATA%\Fliperama\capturas-nativas`. **Tela** lê o destino de apresentação após o filtro e o enquadramento e salva em `%APPDATA%\Fliperama\capturas-tela`. As duas leituras ocorrem antes do desenho do menu e dos avisos. No JSON, `frame.width` e `frame.height` identificam os pixels entregues pelo núcleo. `image.width`, `image.height` e `image.resolution` descrevem o PNG salvo.

Para automatizar capturas originais em segundo plano, use `native:` no roteiro de `--shot`.

```powershell
.\Fliperama.exe --shot ".\capturas" "launch:<ROM>" "wait:240" "native:cena" "shot:apresentacao"
```

`native:` grava `quadro.png` e `quadro.json` juntos em `<saída>/<sistema>/<nome-quadro-id>/`. `raw:` grava apenas o PNG nativo na raiz e `shot:` grava a imagem composta. A leitura usa a região ativa da textura antes de filtro, rotação de exibição, proporção, zoom ou interface. RGBA8 é o formato de arquivo, com alfa opaco e linhas em ordem de cima para baixo. A leitura restaura o estado de empacotamento do OpenGL após o uso e isola o buffer de transferência e os offsets de linha. [Empacotamento de pixels no OpenGL](https://docs.gl/gl4/glPixelStore)

O JSON identifica sistema, jogo, núcleo e versão. `frame.submission` conta os quadros aceitos. `retro_run_index` começa em zero e indica o `retro_run` que entregou os pixels. `retro_runs_completed` informa quantos ciclos terminaram no momento da captura. Um pitch rejeitado ou callback nulo preserva a imagem e o identificador do quadro válido. O JSON registra ainda dimensões, formato de origem, pitch quando aplicável, alocação, geometria declarada, opções que o frontend ofereceu, valores consultados pelo núcleo e a última área de apresentação. O CRC32 é calculado nos bytes RGBA decodificados do PNG.

### Validação no executável

Os testes do núcleo de referência verificam todos os códigos de 16 bits para `0RGB1555` e `RGB565` e 65.536 pixels `XRGB8888` com valores de cor e preenchimento conhecidos. Os três formatos tiveram **0 divergências** nos canais originais e na expansão RGBA8, com pitches de 515, 516 e 1.027 bytes. O teste mantém o mesmo tamanho durante as trocas de formato. Também verifica o reaproveitamento do quadro na presença de callback nulo e pitch inválido.

No núcleo de referência OpenGL, os **221 pixels** de uma área ativa de 17 × 13 foram idênticos ao padrão esperado dentro de uma alocação de 32 × 32. O teste altera o estado de empacotamento do OpenGL e verifica a orientação do PNG em duas rotações de exibição. Também verifica `raw:` e a captura composta em 1920 × 1080.

| Jogo | Origem | Pixels do núcleo | Informação separada no registro |
| --- | --- | --- | --- |
| Sonic the Hedgehog 2 | Genesis Plus GX, RGB565 | 320 × 224 | Pitch de 1.440 bytes e textura 512 × 256. As capturas Original e Tela (1920 × 1080) registraram o mesmo quadro pausado sem o menu. |
| Hydro Thunder, Dreamcast 1× | ParaLLEl DC, OpenGL | 640 × 480 | `reicast_internal_resolution=1x`, alocação 640 × 640. |
| Hydro Thunder, Dreamcast 2× | ParaLLEl DC, OpenGL | 1280 × 960 | `reicast_internal_resolution=2x`, alocação 1280 × 1280. |
| Mario Kart 64 | ares N64, Vulkan | 640 × 240 | `VK_FORMAT_R8G8B8A8_UNORM`, pitch de transferência de 2.560 bytes e geometria de base 640 × 480. |

No teste de Sonic 2, a janela oculta recebeu os eventos de Print Screen e F8. Pressionar, repetir e soltar Print Screen gerou uma captura. A soltura isolada também funcionou. Os PNGs obtidos pelos atalhos durante a pausa coincidiram com os do menu no modo escolhido. Uma nova captura após voltar ao jogo registrou um quadro posterior.

### Reprodução dos testes

Use os cabeçalhos oficiais do [libretro-common](https://raw.githubusercontent.com/libretro/libretro-common/master/include/libretro.h), o MinGW x64 e as dependências abaixo. O teste de captura usa o executável Rust sem o pacote de núcleos embutido e carrega um núcleo sintético compilado em uma pasta própria. O teste de filtros abre um contexto OpenGL oculto e usa o Git para ler os shaders da revisão de referência.

```powershell
python -m pip install numpy pillow moderngl
cargo test --locked --bin fliperama
cargo build --locked --release --bin fliperama
python tools/qa/validar_captura_nativa.py target/release/fliperama.exe "<pasta>/libretro.h" target/qa-video
python tools/qa/validar_filtros.py 53aed78 target/qa-video/filtros
```

### Limites observados

- A resolução capturada é a saída efetiva do núcleo na configuração em uso. Variações internas de resolução anteriores a essa saída dependem do que cada núcleo expõe. As opções consultadas registram o último valor devolvido ao núcleo. O momento em que ele o aplica é definido pelo próprio núcleo.
- O teste Vulkan observado usou uma view RGBA8 UNORM sem remapeamento, mip 0 e camada 0. A ponte também reconhece vistas BGRA8 e A8B8G8R8 de 8 bits, variantes sRGB e o remapeamento informado pela view. Formatos Vulkan fora desses layouts são rejeitados. A transferência pela CPU e seu custo serão medidos no benchmark dedicado.
- A captura é sob demanda, com leitura síncrona da GPU e compressão PNG. Os testes medem fidelidade do quadro e regressão de amostragem.

## Arquivos

- `src/gfx.rs`, `src/libretro/mod.rs` e `src/libretro/vulkan.rs` tratam o recebimento, a conversão, a amostragem e a leitura dos pixels.
- `src/capture.rs`, `src/libretro/options.rs`, `src/app.rs`, `src/main.rs` e os catálogos de idioma implementam a captura e os metadados.
- `tools/qa/` contém o núcleo de teste e os dois validadores.
