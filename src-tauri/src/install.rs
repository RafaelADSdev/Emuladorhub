use crate::{
    archive::{self, is_reparse_point},
    catalog::{self, Emulator, PortableKind, UserFile, UserFileKind},
    download::{self, DownloadAsset, Phase, Progress},
    native,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use tauri::ipc::Channel;
use walkdir::WalkDir;

const RECEIPT: &str = ".hub-install.json";

#[derive(Serialize, Deserialize)]
struct Receipt {
    tag: String,
    asset: String,
    sha256: String,
    files: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    NotInstalled,
    Installed,
    UpdateAvailable,
    NeedsRepair,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub status: Status,
    pub installed_tag: Option<String>,
    pub running: bool,
    pub missing_visual_cpp: bool,
    pub recovery_pending: bool,
}

pub fn inspect(base: &Path, emulator: &Emulator) -> Installation {
    let active = base.join("current");
    let executable = active.join(&emulator.executable);
    let valid_dir = plain_directory(&active);
    let receipt = valid_dir.then(|| read_receipt(&active).ok()).flatten();
    let version = receipt
        .as_ref()
        .and_then(|receipt| catalog::tag_version(&receipt.tag));
    let status = if !active.exists() {
        Status::NotInstalled
    } else if !plain_file(&executable) || version.is_none() {
        Status::NeedsRepair
    } else if version < catalog::tag_version(&emulator.tag) {
        Status::UpdateAvailable
    } else {
        Status::Installed
    };
    Installation {
        status,
        installed_tag: receipt.map(|receipt| receipt.tag),
        running: valid_dir
            && plain_file(&executable)
            && native::is_running(&executable).unwrap_or(false),
        missing_visual_cpp: native::missing_visual_cpp(&active, &emulator.visual_cpp_dlls),
        recovery_pending: base.join("previous").exists()
            && status != Status::Installed
            && status != Status::UpdateAvailable,
    }
}

pub fn directory_metadata(path: &Path) -> Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && !is_reparse_point(&metadata),
        "Pasta gerenciada inválida: {}",
        path.display()
    );
    Ok(metadata)
}

pub fn managed_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            directory_metadata(path).map(|_| ())
        }
        Err(error) => {
            Err(error).with_context(|| format!("Não foi possível criar {}", path.display()))
        }
    }
}

fn plain_directory(path: &Path) -> bool {
    directory_metadata(path).is_ok()
}

pub fn plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && !is_reparse_point(&metadata))
}

pub fn recover(base: &Path, emulator: &Emulator) -> Result<()> {
    directory_metadata(base)?;
    let active = base.join("current");
    let previous = base.join("previous");
    if !previous.try_exists()? {
        return Ok(());
    }
    directory_metadata(&previous)?;
    if !active.try_exists()? {
        rename_installation(&previous, &active)
            .context("A instalação anterior não pôde ser restaurada")?;
    } else if plain_directory(&active)
        && read_receipt(&active).is_ok()
        && plain_file(&active.join(&emulator.executable))
    {
        fs::remove_dir_all(&previous)
            .context("Não foi possível liberar o backup da atualização")?;
    } else {
        bail!("Há uma instalação anterior em backup. Abra a pasta do emulador para conferir os dados.");
    }
    Ok(())
}

pub fn prepare_and_activate(
    emulator: &Emulator,
    base: &Path,
    staging: &Path,
    archive_path: &Path,
    asset: DownloadAsset,
    sha256: String,
    progress: &Channel<Progress>,
) -> Result<()> {
    download::report(progress, Phase::Extracting);
    let extracted = staging.join("extracted");
    archive::unpack(archive_path, asset.kind, &extracted)
        .context("Não foi possível extrair o pacote do emulador")?;
    let payload = if emulator.single_wrapper_directory {
        single_directory(&extracted)?
    } else {
        extracted
    };
    let executable = payload.join(&emulator.executable);
    archive::validate_x64_exe(&executable)?;
    let files = package_files(&payload)?;

    download::report(progress, Phase::Configuring);
    let active = base.join("current");
    if active.try_exists()? {
        directory_metadata(&active)?;
        ensure!(
            !native::is_running(&active.join(&emulator.executable))?,
            "Feche {} antes de atualizar.",
            emulator.name
        );
        let old = read_receipt(&active).ok();
        preserve_user_files(&active, &payload, old.as_ref())?;
    }
    configure(emulator, &payload)?;
    let receipt = Receipt {
        tag: emulator.tag.clone(),
        asset: asset.name,
        sha256,
        files,
    };
    archive::write_new(&payload.join(RECEIPT), &serde_json::to_vec(&receipt)?)?;

    download::report(progress, Phase::Activating);
    if active.try_exists()? {
        ensure!(
            !native::is_running(&active.join(&emulator.executable))?,
            "Feche {} antes de atualizar.",
            emulator.name
        );
    }
    activate(base, &payload)?;
    Ok(())
}

fn single_directory(parent: &Path) -> Result<PathBuf> {
    let mut entries = fs::read_dir(parent)?;
    let first = entries.next().transpose()?.context("O pacote está vazio")?;
    ensure!(
        entries.next().is_none() && first.file_type()?.is_dir(),
        "A estrutura do pacote difere da release verificada"
    );
    Ok(first.path())
}

fn read_receipt(active: &Path) -> Result<Receipt> {
    let path = active.join(RECEIPT);
    ensure!(
        plain_file(&path),
        "Metadados da instalação ausentes ou inválidos"
    );
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}

fn relative_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn package_files(package: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(package).min_depth(1).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_file() {
            let key = relative_key(entry.path().strip_prefix(package)?);
            ensure!(key != RECEIPT, "O pacote contém um nome reservado pelo Hub");
            files.insert(key, download::file_hash(entry.path())?);
        }
    }
    Ok(files)
}

fn preserve_user_files(active: &Path, candidate: &Path, old: Option<&Receipt>) -> Result<()> {
    for entry in WalkDir::new(active).min_depth(1).follow_links(false) {
        let entry = entry?;
        let metadata = entry.metadata()?;
        let relative = entry.path().strip_prefix(active)?;
        let key = relative_key(relative);
        if key == RECEIPT {
            continue;
        }
        ensure!(
            !is_reparse_point(&metadata),
            "Há um link ou junção dentro da instalação anterior: {}",
            relative.display()
        );
        let next = candidate.join(relative);
        if metadata.is_dir() {
            fs::create_dir_all(&next)
                .with_context(|| format!("Conflito com a pasta {}", relative.display()))?;
        } else if metadata.is_file() {
            let previous_hash = download::file_hash(entry.path())?;
            if old.and_then(|receipt| receipt.files.get(&key)) == Some(&previous_hash) {
                continue;
            }
            if next.try_exists()? {
                ensure!(
                    plain_file(&next) && download::file_hash(&next)? == previous_hash,
                    "O pacote novo conflita com o arquivo personalizado {}. A instalação anterior foi preservada.",
                    relative.display()
                );
            } else {
                fs::copy(entry.path(), &next)?;
            }
        }
    }
    Ok(())
}

fn activate(base: &Path, candidate: &Path) -> Result<()> {
    let active = base.join("current");
    let previous = base.join("previous");
    let updating = active.try_exists()?;
    if updating {
        ensure!(
            !previous.try_exists()?,
            "A atualização anterior ainda está em recuperação"
        );
        rename_installation(&active, &previous).context(
            "Não foi possível preparar a troca. Feche o emulador e verifique o acesso à pasta",
        )?;
    }
    if let Err(error) = rename_installation(candidate, &active) {
        if updating {
            rename_installation(&previous, &active).context("A troca falhou. A instalação anterior está na pasta previous e será restaurada ao reabrir o Hub")?;
        }
        return Err(error).context("O pacote verificado não pôde ser ativado");
    }
    if updating {
        let _ = fs::remove_dir_all(previous);
    }
    Ok(())
}

fn rename_installation(from: &Path, to: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match fs::rename(from, to) {
            Err(error)
                if matches!(error.raw_os_error(), Some(5 | 32 | 33))
                    && Instant::now() < deadline =>
            {
                // Windows may still hold a file handle as antivirus scanning or the child process finishes.
                thread::sleep(Duration::from_millis(200));
            }
            result => return result,
        }
    }
}

pub fn configure(emulator: &Emulator, active: &Path) -> Result<()> {
    for entry in &emulator.portable {
        let path = active.join(&entry.path);
        match entry.kind {
            PortableKind::Directory => fs::create_dir_all(path)?,
            PortableKind::File if !path.try_exists()? => archive::write_new(&path, b"")?,
            PortableKind::File => ensure!(
                plain_file(&path),
                "Marcador portátil inválido: {}",
                path.display()
            ),
        }
    }
    for file in &emulator.required_user_files {
        if let Some(path) = file.relative_path.as_ref() {
            let path = active.join(path);
            match file.kind {
                UserFileKind::File => {
                    fs::create_dir_all(
                        path.parent()
                            .context("Pasta de arquivos do usuário inválida")?,
                    )?;
                }
                UserFileKind::BiosDirectory => fs::create_dir_all(path)?,
                UserFileKind::Emulator => {}
            }
        }
    }
    let defaults = &emulator.default_config;
    let config = active.join(&defaults.path);
    if config.try_exists()? {
        ensure!(plain_file(&config), "Caminho de configuração inválido");
        return Ok(());
    }
    let parent = config.parent().context("Pasta de configuração inválida")?;
    fs::create_dir_all(parent)?;
    let mut contents = String::new();
    if !defaults.native_defaults_args.is_empty() {
        if native::missing_visual_cpp(active, &emulator.visual_cpp_dlls) {
            return Ok(());
        }
        native::generate_native_defaults(
            &active.join(&emulator.executable),
            &defaults.native_defaults_args,
        )?;
        contents =
            fs::read_to_string(&config).context("O emulador não criou sua configuração inicial")?;
    }
    let updated = patch_ini(&contents, &defaults.sections);
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.as_file_mut().write_all(updated.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(config)
        .context("Não foi possível gravar as configurações iniciais")?;
    Ok(())
}

fn patch_ini(contents: &str, sections: &BTreeMap<String, BTreeMap<String, String>>) -> String {
    let mut lines: Vec<_> = contents
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::to_owned)
        .collect();
    for (section, values) in sections {
        let header = format!("[{section}]");
        let start = match lines.iter().position(|line| line.trim() == header) {
            Some(index) => index + 1,
            None => {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                lines.push(header);
                lines.len()
            }
        };
        let mut end = lines[start..]
            .iter()
            .position(|line| line.trim_start().starts_with('['))
            .map_or(lines.len(), |index| start + index);
        for (key, value) in values {
            let line = format!("{key}={value}");
            if let Some(index) = lines[start..end].iter().position(|line| ini_key(line, key)) {
                lines[start + index] = line;
            } else {
                lines.insert(end, line);
                end += 1;
            }
        }
    }
    lines.join("\r\n") + "\r\n"
}

fn ini_key(line: &str, key: &str) -> bool {
    line.split_once('=')
        .is_some_and(|(name, _)| name.trim() == key)
}

pub(crate) fn ini_value(contents: &str, section: &str, key: &str) -> Option<String> {
    let header = format!("[{section}]");
    contents
        .trim_start_matches('\u{feff}')
        .lines()
        .skip_while(|line| line.trim() != header)
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .find(|line| ini_key(line, key))
        .and_then(|line| line.split_once('='))
        .map(|(_, value)| value.trim().trim_matches('"').to_owned())
        .filter(|value| !value.is_empty())
}

pub fn user_file_path(active: &Path, emulator: &Emulator, file: &UserFile) -> Option<PathBuf> {
    let relative = file.relative_path.as_ref()?;
    if matches!(file.kind, UserFileKind::BiosDirectory) {
        if let Ok(config) = fs::read_to_string(active.join(&emulator.default_config.path)) {
            if let Some(bios) = ini_value(&config, "Folders", "Bios") {
                return Some(active.join(bios));
            }
        }
    }
    Some(active.join(relative))
}

pub fn user_file_present(active: &Path, emulator: &Emulator, file: &UserFile) -> Option<bool> {
    let path = user_file_path(active, emulator, file)?;
    let found = match file.kind {
        UserFileKind::File => plain_file(&path),
        UserFileKind::BiosDirectory => fs::read_dir(path).ok().is_some_and(|mut contents| {
            contents.any(|entry| {
                entry
                    .ok()
                    .and_then(|entry| entry.metadata().ok())
                    .is_some_and(|metadata| {
                        metadata.is_file()
                            && (4 * 1024 * 1024..=8 * 1024 * 1024).contains(&metadata.len())
                    })
            })
        }),
        UserFileKind::Emulator => return None,
    };
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::EmulatorId;

    #[test]
    fn rollback_restores_old_install_when_rename_fails_or_is_interrupted() {
        let root = tempfile::tempdir().unwrap();
        let active = root.path().join("current");
        fs::create_dir(&active).unwrap();
        fs::write(active.join("save.bin"), b"saved game").unwrap();
        let result = activate(root.path(), &root.path().join("missing"));
        assert!(result.is_err());
        assert_eq!(fs::read(active.join("save.bin")).unwrap(), b"saved game");

        fs::rename(&active, root.path().join("previous")).unwrap();
        let catalog = catalog::bundled().unwrap();
        let psp = catalog
            .iter()
            .find(|emulator| emulator.id == EmulatorId::Ppsspp)
            .unwrap();
        recover(root.path(), psp).unwrap();
        assert_eq!(fs::read(active.join("save.bin")).unwrap(), b"saved game");
    }

    #[test]
    fn update_keeps_user_files_and_refuses_conflicting_custom_files() {
        let root = tempfile::tempdir().unwrap();
        let active = root.path().join("active");
        let incoming = root.path().join("incoming");
        fs::create_dir_all(active.join("memstick")).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(active.join("emulator.exe"), b"old program").unwrap();
        fs::write(active.join("memstick").join("Ö-save"), b"save").unwrap();
        fs::write(incoming.join("emulator.exe"), b"new program").unwrap();
        let mut previous = Receipt {
            tag: "1.0.0".into(),
            asset: "pkg.zip".into(),
            sha256: String::new(),
            files: BTreeMap::from([(
                "emulator.exe".into(),
                download::file_hash(&active.join("emulator.exe")).unwrap(),
            )]),
        };
        preserve_user_files(&active, &incoming, Some(&previous)).unwrap();
        assert_eq!(
            fs::read(incoming.join("memstick").join("Ö-save")).unwrap(),
            b"save"
        );
        assert_eq!(
            fs::read(incoming.join("emulator.exe")).unwrap(),
            b"new program"
        );
        previous.files.clear();
        assert!(preserve_user_files(&active, &incoming, Some(&previous)).is_err());
        assert_eq!(
            fs::read(active.join("emulator.exe")).unwrap(),
            b"old program"
        );
    }

    #[test]
    fn native_ini_bindings_survive_hub_defaults() {
        let catalog = catalog::bundled().unwrap();
        let pcsx2 = catalog
            .iter()
            .find(|emulator| emulator.id == EmulatorId::Pcsx2)
            .unwrap();
        let config = patch_ini(
            "[UI]\nSettingsVersion=1\n[Pad1]\nCross=Keyboard/X\n[Folders]\nBios=custom\n",
            &pcsx2.default_config.sections,
        );
        assert_eq!(ini_value(&config, "Pad1", "Cross").unwrap(), "Keyboard/X");
        assert_eq!(ini_value(&config, "Folders", "Bios").unwrap(), "bios");
        assert_eq!(
            ini_value(&config, "AutoUpdater", "CheckAtStartup").unwrap(),
            "false"
        );
    }
}
