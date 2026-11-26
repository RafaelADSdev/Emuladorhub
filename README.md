# Hub

Launcher para Windows 10/11 x64 que instala e abre Ruzu, Azahar, PCSX2 e PPSSPP em modo portátil. O Hub baixa os emuladores das releases oficiais e usa os jogos e arquivos de sistema que você já tem no computador.

## Usar

1. Abra `dist-release/Hub.exe` para usar o Hub direto, ou execute `dist-release/Hub-Setup.exe` para instalar no seu perfil do Windows e criar os atalhos no menu Iniciar e na área de trabalho.
2. Escolha o console e clique em **Instalar**. O Hub baixa, verifica o SHA‑256 publicado, extrai e configura o pacote.
3. Na **Biblioteca**, use **Pasta** para incluir uma pasta e seus subdiretórios, ou **Arquivo** para adicionar um jogo. Escolha um jogo e clique em **Jogar**. A qualquer momento, **Abrir emulador** abre o menu nativo do programa instalado.
4. Em **Configuração**, ative **Tela cheia** para os jogos iniciados pelo Hub e consulte **Arquivos do console** para ver os requisitos de cada emulador.

O botão **Pasta de dados** abre a raiz em uso. O Hub tenta gravar em `data\` ao lado de `Hub.exe` e usa `%LOCALAPPDATA%\Hub\` se o primeiro local não permitir escrita. Cada instalação fica em `emulators\<id>\current\` nessa raiz. A biblioteca guarda os caminhos de origem dos jogos. Remover um item da biblioteca mantém o arquivo no disco.

O Hub roda como usuário comum. O portátil exibe um diálogo com o link da Microsoft se o WebView2 estiver ausente. O instalador inclui o bootstrapper do WebView2, que usa internet para instalar o runtime. Ruzu, Azahar MSVC e PCSX2 também podem exigir o Visual C++ Redistributable x64. Quando necessário, o Hub oferece o link oficial. [WebView2](https://developer.microsoft.com/pt-br/microsoft-edge/webview2/#download-section) · [Visual C++ Redistributable](https://learn.microsoft.com/pt-br/cpp/windows/latest-supported-vc-redist/#latest-supported-redistributable-version)

## Versões e configurações

| Console | Versão | Configuração e arquivos do usuário |
|---|---|---|
| Nintendo Switch | [Ruzu v0.1.1-rc10](https://github.com/vricosti/ruzu-emu/releases/tag/v0.1.1-rc10) | `user\config\qt-config.ini`. Jogos criptografados podem exigir `user\keys\prod.keys` e `title.keys`. O Ruzu oferece importação nativa de firmware quando necessário. |
| Nintendo 3DS | [Azahar 2127.0.1](https://github.com/azahar-emu/azahar/releases/tag/2127.0.1) | `user\config\qt-config.ini`. Use jogos descriptografados. Arquivos de sistema e instalação de pacotes CIA ficam no menu nativo do Azahar. |
| PlayStation 2 | [PCSX2 v2.8.2](https://github.com/PCSX2/pcsx2/releases/tag/v2.8.2) | `portable.ini` e `inis\PCSX2.ini`. Coloque o BIOS do seu PS2 em `bios\` ou selecione a pasta no PCSX2. O Hub gera a configuração nativa para preservar os controles e atalhos padrão. |
| PSP | [PPSSPP v1.20.4](https://github.com/hrydgard/ppsspp/releases/tag/v1.20.4) | `memstick\PSP\SYSTEM\ppsspp.ini`. Esse emulador dispensa BIOS. A release do GitHub publica ZIP Windows x64, por isso o manifesto usa a API e deixa `downloadUrlOverride` ausente. |

O catálogo está em `src-tauri/emulators.json`. O Hub consulta a release pela tag e exige um único pacote que corresponda à regex. Se o asset estiver ausente ou ambíguo, a interface mostra o erro e oferece o acesso à release oficial.

**Atualizar** aparece quando o Hub traz uma tag de emulador posterior à instalada. Feche o emulador antes da troca. A atualização mantém configurações, saves e arquivos adicionados pelo usuário. Se um arquivo modificado entrar em conflito com o pacote novo, a instalação em uso é preservada e o Hub mostra o caminho do conflito.

## Compilar no Windows

- Node.js 24 x64 e npm.
- Rust estável pelo rustup com o toolchain `x86_64-pc-windows-msvc`. Build validado com Rust 1.97.
- Visual Studio Build Tools com a carga **Desenvolvimento para desktop com C++**, ferramentas x64 e um SDK do Windows.
- Microsoft Edge WebView2 Runtime para testar a janela localmente.

```powershell
npm ci
npm run build:exe
```

A compilação gera o portátil em `src-tauri\target\release\Hub.exe` e o instalador em `src-tauri\target\release\bundle\nsis\`. O script copia as duas saídas para `dist-release\Hub.exe` e `dist-release\Hub-Setup.exe`.

Durante o desenvolvimento, use `npm run tauri -- dev`. Para verificar o frontend e rodar os testes Rust, use:

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

[Pré-requisitos oficiais do Tauri](https://v2.tauri.app/start/prerequisites/#windows) · [Empacotamento NSIS](https://v2.tauri.app/distribute/windows-installer/)
