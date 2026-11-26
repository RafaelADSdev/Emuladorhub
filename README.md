<p align="center">
  <img src="src/assets/hub-mark.png" alt="" width="84">
</p>

<h1 align="center">Hub</h1>

<p align="center"><strong>Quatro consoles. Um launcher para Windows.</strong></p>
<p align="center">Instale seus emuladores, organize seus jogos e abra tudo pela mesma biblioteca.</p>

<p align="center">
  <a href="https://github.com/RafaelADSdev/Emuladorhub/releases/latest/download/Hub.exe"><img alt="Baixar Hub portátil" src="https://img.shields.io/badge/Baixar-Hub%20port%C3%A1til-ff7359?style=for-the-badge"></a>
  <a href="https://github.com/RafaelADSdev/Emuladorhub/releases/latest/download/Hub-Setup.exe"><img alt="Baixar instalador NSIS" src="https://img.shields.io/badge/Baixar-Instalador%20NSIS-29292b?style=for-the-badge"></a>
</p>

![Interface do Hub com Nintendo Switch selecionado, botão Instalar e biblioteca de jogos](docs/hub-windows11.png)

## Escolha como usar

| Download | Como funciona |
| --- | --- |
| [Hub.exe](https://github.com/RafaelADSdev/Emuladorhub/releases/latest/download/Hub.exe) | Abra direto no Windows x64. A pasta `data\` fica ao lado do executável quando o local permite escrita. |
| [Hub-Setup.exe](https://github.com/RafaelADSdev/Emuladorhub/releases/latest/download/Hub-Setup.exe) | Instala no seu perfil do Windows e cria atalhos na área de trabalho e no menu Iniciar. |

[Ver versões e arquivos no GitHub Releases](https://github.com/RafaelADSdev/Emuladorhub/releases)

## Do download ao jogo

1. **Instale o emulador.** Escolha um console na barra lateral. O Hub baixa o pacote da release oficial, mostra o progresso, verifica o SHA‑256 quando publicado e aplica a configuração portátil.
2. **Monte a biblioteca.** Use **Pasta** para incluir jogos dos subdiretórios ou **Arquivo** para adicionar um jogo específico. O Hub guarda os caminhos originais, e remover um item da biblioteca mantém o arquivo no disco.
3. **Clique em Jogar.** Selecione um jogo na biblioteca. Em **Configuração**, você também pode ativar **Tela cheia** ou abrir o menu nativo do emulador.

O Hub baixa os emuladores. Os jogos, o BIOS, as chaves e o firmware vêm dos arquivos que você fornece. Veja **Configuração → Arquivos do console** para localizar as pastas correspondentes.

### Complementos do Switch

No Hub 0.2.0, com o Ruzu fechado, clique em **Complementos** na linha do jogo base (NSP ou XCI). Escolha **Atualização**, **DLC** ou **Mod** e arraste o arquivo ou use o seletor.

- **Atualização e DLC.** Escolha um pacote NSP ou XCI separado. O Hub checa os metadados do jogo e guarda o pacote na pasta de conteúdo externo do Ruzu. Se o arquivo veio dividido ou compactado, extraia todas as partes primeiro.
- **Mod.** Escolha um ZIP, um 7z ou uma pasta contendo um único mod com `romfs`, `exefs` ou `cheats`. O Hub copia o mod para a pasta do jogo no Ruzu.

A primeira importação baixa o leitor de metadados [NSTool](https://github.com/jakcron/nstool/releases/tag/v1.9.2). O leitor usa o arquivo `prod.keys` local do Ruzu. Depois da importação, abra o jogo pelo Hub.

## Consoles e versões

| Console | Emulador | Arquivos adicionais |
| --- | --- | --- |
| Nintendo Switch | [Ruzu v0.1.1-rc10](https://github.com/vricosti/ruzu-emu/releases/tag/v0.1.1-rc10) | Jogos criptografados podem exigir `prod.keys` e `title.keys`. O firmware, quando necessário, é importado no Ruzu. |
| Nintendo 3DS | [Azahar 2127.0.1](https://github.com/azahar-emu/azahar/releases/tag/2127.0.1) | Use jogos descriptografados. Clique em **Instalar CIA** para importar pacotes CIA, BCIA ou ZCIA. Os jogos instalados no Azahar aparecem na biblioteca do Hub e podem ser abertos pelo botão **Jogar**. |
| PlayStation 2 | [PCSX2 v2.8.2](https://github.com/PCSX2/pcsx2/releases/tag/v2.8.2) | Coloque o BIOS do seu PS2 em `bios\` ou selecione a pasta pelo PCSX2. |
| PSP | [PPSSPP v1.20.4](https://github.com/hrydgard/ppsspp/releases/tag/v1.20.4) | Basta adicionar seus jogos. |

## Dados, saves e atualizações

**Pasta de dados** abre a raiz em uso. Quando o local ao lado do executável bloqueia a escrita, o Hub usa `%LOCALAPPDATA%\Hub\`. Cada emulador fica em `emulators\<id>\current\` dentro dessa raiz.

**Atualizar** aparece quando a versão fixada no Hub é mais nova que a instalada. A troca é feita com o emulador fechado e preserva saves, configurações e arquivos adicionados por você. Se um arquivo personalizado conflitar com o pacote novo, o Hub mantém a instalação em uso e informa o caminho do conflito.

<details>
<summary>Requisitos no Windows</summary>

O Hub é direcionado ao Windows 10/11 x64 e roda como usuário comum. O portátil abre um diálogo com o link oficial se o WebView2 estiver ausente. O instalador inclui o bootstrapper do WebView2, que usa internet para instalar o runtime. Ruzu, Azahar MSVC e PCSX2 podem precisar do Visual C++ Redistributable x64.

Os executáveis publicados estão sem assinatura digital. Os testes de execução foram feitos no Windows 11.

[Microsoft Edge WebView2](https://developer.microsoft.com/pt-br/microsoft-edge/webview2/#download-section) · [Visual C++ Redistributable x64](https://learn.microsoft.com/pt-br/cpp/windows/latest-supported-vc-redist/#latest-supported-redistributable-version)

</details>

## Desenvolvimento

A interface usa React, TypeScript, Vite, Tailwind e Zustand. O backend é Tauri v2 com Rust, responsável pelos downloads, pela extração e pela execução dos emuladores. O [manifesto de emuladores](src-tauri/emulators.json) fixa as tags e seleciona os pacotes Windows x64 por regex na API do GitHub. O PPSSPP publica o ZIP x64 na própria release, então `downloadUrlOverride` fica ausente.

**Para compilar**, use Node.js 24 x64, Rust 1.97 com toolchain `x86_64-pc-windows-msvc`, Visual Studio Build Tools com a carga **Desenvolvimento para desktop com C++**, Windows SDK e WebView2.

```powershell
npm ci
npm run build:exe
```

O script gera `src-tauri\target\release\Hub.exe` e o bundle em `src-tauri\target\release\bundle\nsis\`. Os dois executáveis finais ficam em `dist-release\`.

```powershell
npm run tauri -- dev
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

[Pré-requisitos do Tauri](https://v2.tauri.app/start/prerequisites/#windows) · [Empacotamento NSIS](https://v2.tauri.app/distribute/windows-installer/)
