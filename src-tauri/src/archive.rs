use crate::catalog::ArchiveType;
use anyhow::{bail, ensure, Context, Result};
use sevenz_rust2::{ArchiveReader, Password};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MAX_UNPACKED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 50_000;

pub fn unpack(archive: &Path, kind: ArchiveType, destination: &Path) -> Result<()> {
    fs::create_dir(destination).context("Não foi possível abrir a pasta de extração")?;
    let mut total = 0;
    match kind {
        ArchiveType::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
            ensure!(
                zip.len() <= MAX_ENTRIES,
                "Pacote ZIP contém entradas demais"
            );
            for index in 0..zip.len() {
                let mut entry = zip.by_index(index)?;
                ensure!(!entry.is_symlink(), "O ZIP contém um link simbólico");
                let name = entry.name().to_owned();
                let size = entry.size();
                let is_directory = entry.is_dir() || name.ends_with('\\');
                extract_entry(
                    destination,
                    &name,
                    is_directory,
                    size,
                    &mut entry,
                    &mut total,
                )?;
            }
        }
        ArchiveType::SevenZip => {
            let mut seven = ArchiveReader::open(archive, Password::empty())?;
            ensure!(
                seven.archive().files.len() <= MAX_ENTRIES,
                "Pacote 7z contém entradas demais"
            );
            seven.for_each_entries(|entry, reader| {
                if entry.is_anti_item() || entry.windows_attributes() & 0x400 != 0 {
                    return Err(sevenz_rust2::Error::Unsupported(
                        "Entrada 7z não suportada".into(),
                    ));
                }
                extract_entry(
                    destination,
                    entry.name(),
                    entry.is_directory(),
                    entry.size(),
                    reader,
                    &mut total,
                )
                .map_err(|error| sevenz_rust2::Error::Other(format!("{error:#}").into()))?;
                Ok(true)
            })?;
        }
        ArchiveType::ExeInstaller => {
            bail!("O pacote é um instalador. A instalação portátil exige ZIP ou 7z.")
        }
    }
    Ok(())
}

fn extract_entry(
    destination: &Path,
    name: &str,
    is_directory: bool,
    size: u64,
    reader: &mut dyn Read,
    total: &mut u64,
) -> Result<()> {
    let relative = safe_archive_path(name, is_directory)?;
    let path = destination.join(relative);
    if is_directory {
        fs::create_dir_all(path)?;
        return Ok(());
    }
    ensure!(
        size <= MAX_UNPACKED_BYTES.saturating_sub(*total),
        "Pacote descompactado excede o limite de 4 GB"
    );
    fs::create_dir_all(path.parent().context("Caminho interno inválido")?)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("Não foi possível extrair {name}"))?;
    let bytes = io::copy(&mut reader.take(size + 1), &mut file)?;
    ensure!(bytes == size, "O tamanho informado para {name} é inválido");
    *total += bytes;
    Ok(())
}

pub(crate) fn safe_archive_path(name: &str, directory: bool) -> Result<PathBuf> {
    let normalized = name.replace('\\', "/");
    let name = if directory {
        normalized.strip_suffix('/').unwrap_or(&normalized)
    } else {
        &normalized
    };
    let mut path = PathBuf::new();
    for part in name.split('/') {
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains([':', '<', '>', '"', '|', '?', '*'])
                && !part.chars().any(char::is_control)
                && !reserved_device(part),
            "O pacote contém um caminho inválido: {name}"
        );
        path.push(part);
    }
    Ok(path)
}

fn reserved_device(part: &str) -> bool {
    let base = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let number = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    number.is_some_and(|number| {
        matches!(
            number,
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
    })
}

pub fn is_reparse_point(metadata: &Metadata) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

pub fn validate_x64_exe(path: &Path) -> Result<()> {
    let mut file = File::open(path)
        .with_context(|| format!("Executável esperado não encontrado em {}", path.display()))?;
    let mut header = [0u8; 64];
    file.read_exact(&mut header)?;
    ensure!(
        &header[..2] == b"MZ",
        "O pacote não contém um executável Windows válido"
    );
    let pe_offset = u32::from_le_bytes(header[60..64].try_into()?) as u64;
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut signature = [0u8; 6];
    file.read_exact(&mut signature)?;
    ensure!(
        &signature[..4] == b"PE\0\0" && u16::from_le_bytes([signature[4], signature[5]]) == 0x8664,
        "O executável do pacote não é Windows x64"
    );
    Ok(())
}

pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_are_safe_on_windows() {
        assert_eq!(
            safe_archive_path(r"wrapper\bin/hello.dll", false).unwrap(),
            PathBuf::from("wrapper").join("bin").join("hello.dll")
        );
        for bad in [
            "../outside",
            r"..\outside",
            r"X:\file",
            r"\\server\share",
            "/root",
            "rom:stream",
            "NUL.txt",
            "com¹.log",
            "dir. /file",
            "a//b",
        ] {
            assert!(safe_archive_path(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn duplicate_archive_files_do_not_overwrite() {
        let folder = tempfile::tempdir().unwrap();
        let mut total = 0;
        extract_entry(
            folder.path(),
            "settings.ini",
            false,
            3,
            &mut &b"one"[..],
            &mut total,
        )
        .unwrap();
        assert!(extract_entry(
            folder.path(),
            "SETTINGS.INI",
            false,
            3,
            &mut &b"two"[..],
            &mut total
        )
        .is_err());
        assert_eq!(
            fs::read(folder.path().join("settings.ini")).unwrap(),
            b"one"
        );
    }
}
