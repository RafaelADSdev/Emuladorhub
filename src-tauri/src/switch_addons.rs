use crate::{
    archive,
    catalog::ArchiveType,
    download,
    install::{directory_metadata, managed_directory, plain_file},
    switch_packages::{self, ContentKind},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const EXTERNAL_DIRECTORY: &str = "user/hub-addons";
const EXTERNAL_PREFIX: &str = r"Paths\external_content_dirs\";
const TOOL_URL: &str =
    "https://github.com/jakcron/nstool/releases/download/v1.9.2/nstool-v1.9.2-win_x64.zip";
const TOOL_SHA256: &str = "34659dc47249a3c00f7fc88a11f4e5ba14dfbec0a6a96b4f3f71368a7e1c9374";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AddonKind {
    Update,
    Dlc,
    Mod,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedAddon {
    name: String,
    already_present: bool,
}

pub async fn metadata_tool(client: &reqwest::Client, root: &Path) -> Result<PathBuf> {
    let tools = root.join("tools");
    managed_directory(&tools)?;
    let version = tools.join("nstool-1.9.2");
    if version.try_exists()? {
        directory_metadata(&version)?;
        let exe = version.join("nstool.exe");
        ensure!(
            plain_file(&exe),
            "O leitor de metadados do Hub está incompleto."
        );
        archive::validate_x64_exe(&exe)?;
        return Ok(exe);
    }
    let scratch = tempfile::tempdir_in(&tools)?;
    let mut response = client.get(TOOL_URL).send().await
        .context("Na primeira importação, conecte-se à internet para preparar o leitor de pacotes Switch.")?
        .error_for_status().context("O leitor de pacotes Switch não pôde ser baixado.")?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 1_000_000,
            "Download do leitor acima do tamanho esperado."
        );
        bytes.extend_from_slice(&chunk);
    }
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == TOOL_SHA256,
        "A verificação do leitor de pacotes Switch falhou."
    );
    let zip = scratch.path().join("reader.zip");
    let extracted = scratch.path().join("extracted");
    fs::write(&zip, bytes)?;
    archive::unpack(&zip, ArchiveType::Zip, &extracted)?;
    archive::validate_x64_exe(&extracted.join("nstool.exe"))?;
    fs::rename(extracted, &version)?;
    Ok(version.join("nstool.exe"))
}

pub fn validate_selection(game: &Path, input: &Path, kind: AddonKind) -> Result<()> {
    let ext = |path: &Path| {
        path.extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
    };
    ensure!(
        matches!(ext(game).as_deref(), Some("nsp" | "xci")),
        "Para aplicar complementos, selecione um jogo base em NSP ou XCI."
    );
    match kind {
        AddonKind::Update | AddonKind::Dlc => ensure!(
            plain_file(input) && matches!(ext(input).as_deref(), Some("nsp" | "xci")),
            "Selecione um update ou DLC em NSP ou XCI. Extraia pacotes compactados primeiro."
        ),
        AddonKind::Mod => ensure!(
            directory_metadata(input).is_ok()
                || (plain_file(input) && matches!(ext(input).as_deref(), Some("zip" | "7z"))),
            "Selecione uma pasta de mod, um ZIP ou um 7z."
        ),
    }
    Ok(())
}

pub fn import(
    active: &Path,
    game: &Path,
    input: &Path,
    kind: AddonKind,
    tool: &Path,
    scratch: &Path,
) -> Result<ImportedAddon> {
    validate_selection(game, input, kind)?;
    let keys = active.join("user/keys/prod.keys");
    ensure!(
        plain_file(&keys),
        "Configure prod.keys em Arquivos do console antes de importar complementos."
    );
    let mut base = switch_packages::read_content(game, &extension(game), tool, &keys, scratch)?
        .into_iter()
        .filter(|content| content.kind == ContentKind::Base)
        .map(|content| content.title)
        .collect::<Vec<_>>();
    base.sort_unstable();
    base.dedup();
    ensure!(
        base.len() == 1,
        "Cadastre um arquivo com um único jogo base para instalar complementos."
    );
    let title = base[0];
    let name = input
        .file_name()
        .context("Nome do complemento indisponível.")?
        .to_string_lossy()
        .into_owned();
    let already_present = match kind {
        AddonKind::Mod => install_mod(active, input, title, scratch)?,
        AddonKind::Update | AddonKind::Dlc => {
            install_package(active, input, title, kind, tool, &keys, scratch)?
        }
    };
    Ok(ImportedAddon {
        name,
        already_present,
    })
}

fn directories(root: &Path, relative: &str) -> Result<PathBuf> {
    directory_metadata(root)?;
    let mut path = root.to_path_buf();
    for component in relative.split('/') {
        path.push(component);
        managed_directory(&path)?;
    }
    Ok(path)
}

fn install_package(
    active: &Path,
    input: &Path,
    title: u64,
    kind: AddonKind,
    tool: &Path,
    keys: &Path,
    scratch: &Path,
) -> Result<bool> {
    let expected = if matches!(kind, AddonKind::Update) {
        ContentKind::Update
    } else {
        ContentKind::Dlc
    };
    // Stage beside the final content so publishing is a same-volume operation. Ruzu ignores .tmp files.
    let target = directories(active, &format!("{EXTERNAL_DIRECTORY}/{title:016X}"))?;
    let mut temporary = tempfile::NamedTempFile::with_suffix_in(".tmp", &target)?;
    io::copy(&mut File::open(input)?, temporary.as_file_mut())
        .context("Não foi possível copiar o pacote para o Hub. Confira o espaço em disco.")?;
    let extension = extension(input);
    let content = switch_packages::read_content(temporary.path(), &extension, tool, keys, scratch)?;
    let [entry] = content.as_slice() else {
        anyhow::bail!("Use um pacote separado para o update ou a DLC. Este arquivo contém mais de um conteúdo.");
    };
    ensure!(
        entry.kind == expected,
        "Este pacote não é do tipo selecionado. Escolha Atualização ou DLC conforme o arquivo."
    );
    ensure!(
        entry.base_title == title,
        "Este complemento pertence a outro jogo. Selecione o jogo base correspondente."
    );
    let destination = target.join(format!(
        "{:016X}-{}.{}",
        entry.title, entry.version, extension
    ));
    ensure!(
        !destination
            .with_extension(if extension == "nsp" { "xci" } else { "nsp" })
            .try_exists()?,
        "Já existe um pacote dessa versão em outro formato."
    );
    register_external_directory(active)?;
    if destination.try_exists()? {
        ensure!(
            plain_file(&destination)
                && download::file_hash(&destination)? == download::file_hash(temporary.path())?,
            "Já existe um pacote diferente para esta versão. O pacote existente foi preservado."
        );
        return Ok(true);
    }
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(destination)
        .context("Não foi possível publicar o complemento.")?;
    Ok(false)
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

fn external_config(contents: &str) -> String {
    let mut in_ui = false;
    let mut size = None;
    let mut paths = BTreeMap::new();
    let mut lines = Vec::new();
    let mut ui = None;
    for line in contents.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_ui = trimmed == "[UI]";
            if in_ui {
                ui = Some(lines.len() + 1);
            }
        }
        if in_ui {
            if let Some((key, value)) = trimmed.split_once('=') {
                if let Some(suffix) = key.strip_prefix(EXTERNAL_PREFIX) {
                    if suffix == "size" {
                        size = value.trim().parse::<u32>().ok();
                    } else if let Some(index) = suffix
                        .strip_suffix(r"\path")
                        .and_then(|index| index.parse::<u32>().ok())
                    {
                        paths.insert(index, value.trim());
                    }
                    continue;
                }
            }
        }
        lines.push(line.to_owned());
    }
    let mut paths: Vec<_> = paths
        .into_iter()
        .filter(|(index, value)| {
            size.is_none_or(|size| *index <= size)
                && !value.is_empty()
                && value.trim_matches('"') != EXTERNAL_DIRECTORY
        })
        .map(|(_, value)| value)
        .collect();
    paths.push(EXTERNAL_DIRECTORY);
    let ui = ui.unwrap_or_else(|| {
        lines.push("[UI]".into());
        lines.len()
    });
    let block = std::iter::once(format!("{EXTERNAL_PREFIX}size={}", paths.len())).chain(
        paths
            .iter()
            .enumerate()
            .map(|(index, value)| format!("{EXTERNAL_PREFIX}{}\\path={value}", index + 1)),
    );
    lines.splice(ui..ui, block);
    lines.join("\r\n") + "\r\n"
}

fn register_external_directory(active: &Path) -> Result<()> {
    let directory = directories(active, "user/config")?;
    let config = directory.join("qt-config.ini");
    let contents = if config.try_exists()? {
        ensure!(
            plain_file(&config),
            "Arquivo de configuração do Ruzu inválido."
        );
        fs::read_to_string(&config)?
    } else {
        String::new()
    };
    let updated = external_config(&contents);
    if contents != updated {
        let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
        temporary.write_all(updated.as_bytes())?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(config)
            .context("O Ruzu não pôde ser configurado para carregar complementos.")?;
    }
    Ok(())
}

fn mod_component(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "romfs" | "exefs" | "cheats"
    )
}

fn mod_root(source: &Path, title: u64) -> Result<PathBuf> {
    let mut folders = Vec::new();
    let entries = WalkDir::new(source)
        .follow_links(false)
        .max_depth(12)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0 || !entry.file_name().to_str().is_some_and(mod_component)
        });
    for entry in entries {
        let entry = entry?;
        if !entry.file_type().is_dir() {
            continue;
        }
        directory_metadata(entry.path())?;
        for child in fs::read_dir(entry.path())? {
            let child = child?;
            if child.file_name().to_str().is_some_and(mod_component) {
                directory_metadata(&child.path())?;
                folders.push(entry.path().to_owned());
                break;
            }
        }
    }
    let [root] = folders.as_slice() else {
        anyhow::bail!("Selecione um único mod que tenha uma pasta romfs, exefs ou cheats.");
    };
    for part in root.strip_prefix(source)?.iter().chain(source.file_name()) {
        if let Some(text) = part.to_str() {
            if text.len() == 16 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                ensure!(
                    u64::from_str_radix(text, 16)? == title,
                    "Este mod aponta para outro jogo."
                );
            }
        }
    }
    Ok(root.clone())
}

fn install_mod(active: &Path, input: &Path, title: u64, scratch: &Path) -> Result<bool> {
    let temp = tempfile::tempdir_in(scratch)?;
    let extracted = temp.path().join("mod");
    let (source, name) = if input.is_dir() {
        (input, input.file_name())
    } else {
        let kind =
            ArchiveType::from_name(&input.to_string_lossy()).context("Formato de mod inválido.")?;
        archive::unpack(input, kind, &extracted).context("Não foi possível extrair o mod.")?;
        (extracted.as_path(), input.file_stem())
    };
    let source = mod_root(source, title)?;
    let name = name
        .and_then(|name| name.to_str())
        .context("Nome do mod inválido.")?;
    let name = archive::safe_archive_path(name, false)?;
    ensure!(name.components().count() == 1, "Nome do mod inválido.");
    let mods = directories(active, &format!("user/load/{title:016X}"))?;
    let destination = mods.join(name);
    ensure!(
        !destination.try_exists()?,
        "Já existe um mod com este nome. Os arquivos anteriores foram preservados."
    );
    let prepared = temp.path().join("install");
    fs::create_dir(&prepared)?;
    let mut copied = false;
    for child in fs::read_dir(&source)? {
        let child = child?;
        let name = child.file_name();
        let Some(name) = name.to_str().filter(|name| mod_component(name)) else {
            continue;
        };
        directory_metadata(&child.path())?;
        for entry in WalkDir::new(child.path()).follow_links(false) {
            let entry = entry?;
            let target = prepared
                .join(name.to_ascii_lowercase())
                .join(entry.path().strip_prefix(child.path())?);
            if entry.file_type().is_dir() {
                directory_metadata(entry.path())?;
                fs::create_dir(&target)?;
            } else {
                ensure!(
                    plain_file(entry.path()),
                    "O mod contém um link ou tipo de arquivo não suportado."
                );
                fs::copy(entry.path(), target)?;
                copied = true;
            }
        }
    }
    ensure!(copied, "O mod está vazio.");
    fs::rename(prepared, destination).context("O mod não pôde ser publicado.")?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_ruzu_external_paths_without_changing_other_settings() {
        let original = "[UI]\nfullscreen=true\nPaths\\external_content_dirs\\size=1\nPaths\\external_content_dirs\\1\\path=\"D:/Switch, extras\"\n[Audio]\nvolume=80\n";
        let updated = external_config(original);
        assert!(updated.contains("Paths\\external_content_dirs\\size=2"));
        assert!(updated.contains("Paths\\external_content_dirs\\1\\path=\"D:/Switch, extras\""));
        assert!(updated.contains("Paths\\external_content_dirs\\2\\path=user/hub-addons"));
        assert!(updated.contains("fullscreen=true"));
        assert!(updated.contains("[Audio]\r\nvolume=80"));
        assert_eq!(external_config(&updated), updated);
    }

    #[test]
    fn puts_a_layered_mod_in_the_correct_game_and_rejects_an_existing_name() {
        let temp = tempfile::tempdir().unwrap();
        let emulator = temp.path().join("Ruzu");
        fs::create_dir(&emulator).unwrap();
        let title = 0x0100_1234_5678_0000;
        let input = temp.path().join("Meu Mod");
        let layered = input.join(format!("atmosphere/contents/{title:016X}/romfs"));
        fs::create_dir_all(&layered).unwrap();
        fs::write(layered.join("map.bin"), b"example").unwrap();
        assert!(mod_root(&input, title + 1).is_err());
        install_mod(&emulator, &input, title, temp.path()).unwrap();
        let path = emulator.join(format!("user/load/{title:016X}/Meu Mod/romfs/map.bin"));
        assert_eq!(fs::read(path).unwrap(), b"example");
        assert!(install_mod(&emulator, &input, title, temp.path()).is_err());
    }
}
