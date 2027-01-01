# Xbox 360 Libretro

Núcleo libretro de 64 bits para Windows baseado no [Xenia Edge](https://github.com/has207/xenia-edge/tree/68fdff7bf003cfab731d9f48da8b4a8b1804acc8). A DLL inclui o executável auxiliar que emula o console. O frontend recebe vídeo em XRGB8888 e áudio estéreo a 48 kHz, e fornece os comandos de até quatro controles.

## Compilação

Use o Visual Studio com as ferramentas C++ x64, CMake, Ninja e o SDK do Windows com `fxc.exe`. O build também usa Python 3, Git e as ferramentas `glslangValidator`, `spirv-opt` e `spirv-dis` do SDK Vulkan.

Na pasta `tools/xbox360`, prepare uma cópia do Xenia Edge na revisão usada pelo núcleo. Aplique o patch apenas uma vez. Ele inclui o modo local, a integração com o frontend e as alterações de GPU.

```powershell
git clone --no-checkout https://github.com/has207/xenia-edge.git edge
git -C edge checkout --detach 68fdff7bf003cfab731d9f48da8b4a8b1804acc8
git -C edge submodule update --init --recursive
git -C edge apply ../edge.patch
```

Compile com o diretório que contém `libretro.h` na variável `$LibretroInclude`.

```powershell
.\build.ps1 -LibretroInclude $LibretroInclude
```

Se as ferramentas Vulkan estiverem em uma pasta fora do `PATH` e de `VULKAN_SDK`, informe `-VulkanTools` com o diretório dos executáveis. O script usa o `libretro.h` de `../xbox-libretro/deps/libretro-common/include`. Use `-LibretroInclude` se o cabeçalho estiver em outro diretório.

A DLL e o utilitário de testes ficam em `build/edge-dll`. Para executar o núcleo, carregue `xbox360_libretro.dll` em um frontend libretro de 64 bits. O núcleo usa Vulkan no Windows. A comunicação entre o frontend e o auxiliar usa memória compartilhada local. O modo online está desativado.

## Conteúdo e dados do jogo

As extensões anunciadas ao frontend são `.iso`, `.xex` e `.zar`. Um frontend que aceite caminho direto também pode abrir pacotes STFS sem extensão, como os jogos distribuídos em contêineres `LIVE`.

Saves internos, perfis e cache de módulos ficam em `xbox360` dentro do diretório de saves fornecido pelo frontend. O log da emulação é `xbox360/xenia.log`. O núcleo não requer BIOS externa. Save states do frontend ainda não são implementados.

## Opções e arquivos portáteis

O menu do Fliperama edita _xenia-edge.config.toml_. Para regenerar o catálogo do menu, execute o auxiliar _build/edge-msvc/bin/Windows/xenia_lr.exe_ com os argumentos _--lr_manage=defaults_ e _--storage_root=CaminhoAbsolutoDeUmaPastaVazia_. Copie os arquivos _xenia-edge.config.toml_ e _xenia-edge.types_ gerados para _assets_ do frontend. A pasta vazia evita incluir ajustes ou identificadores pessoais.

A pasta de cada jogo pode conter os seguintes itens.

- **config/XXXXXXXX.config.toml** substitui as opções globais apenas para o título com o identificador hexadecimal indicado. O núcleo procura também o arquivo junto à imagem do jogo e por fim em _config_ no diretório de dados do usuário.
- **patches/XXXXXXXX - Nome.patch.toml** aplica alterações habilitadas quando o identificador e a versão do jogo correspondem. A pasta _patches_ local tem prioridade sobre o arquivo homônimo ao lado do jogo e sobre o importado pelo frontend.
- **cache_host/shaders** recebe os arquivos de shader e de pipeline por título. A subpasta _local_ guarda o cache do driver Vulkan e _shareable_ guarda o código de shader e as descrições dos pipelines.

O frontend consulta `fliperama_xbox360_shader_busy` para exibir o aviso de carregamento durante a preparação dos shaders. Esse aviso pode ser desativado nas configurações do Fliperama.

O sistema entra com dois perfis locais por padrão. O menu permite selecionar entre um e quatro controles. Alterações de perfis são aplicadas no início da próxima sessão e contas excluídas vão para _removed-profiles_ sem apagar os saves.

A opção _GPU.merge_tiled_frames_ integra o [PR 412](https://github.com/has207/xenia-edge/pull/412) de forma experimental. Ela começa desligada e pode aumentar o consumo de memória de vídeo.

## Testes

Para verificar a inicialização de um jogo local, passe o caminho absoluto do conteúdo ao utilitário:

```powershell
.\build\edge-dll\lrtest.exe .\build\edge-dll\xbox360_libretro.dll $jogo .\build\teste 30 5,15,25
```

O utilitário grava as capturas nos segundos indicados e informa a quantidade de quadros de vídeo e de amostras de áudio que recebeu.
