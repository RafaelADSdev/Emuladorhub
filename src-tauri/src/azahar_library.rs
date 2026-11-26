use crate::install::{directory_metadata, ini_value, plain_file};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const SD_TITLES: &str =
    "Nintendo 3DS/00000000000000000000000000000000/00000000000000000000000000000000/title";
const GAME_CATEGORIES: [u32; 2] = [0x0004_0000, 0x0004_0002];

pub struct InstalledGame {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
}

pub fn installed_games(active: &Path) -> (Vec<InstalledGame>, usize) {
    let user = active.join("user");
    if directory_metadata(active).is_err() || directory_metadata(&user).is_err() {
        return (Vec::new(), 0);
    }
    let mut titles = sdmc_directory(&user);
    if directory_metadata(&titles).is_err() {
        return (Vec::new(), 0);
    }
    for part in SD_TITLES.split('/') {
        titles.push(part);
        if directory_metadata(&titles).is_err() {
            return (Vec::new(), 0);
        }
    }
    let mut games = Vec::new();
    let mut skipped = 0;
    for category in GAME_CATEGORIES {
        let category_path = titles.join(format!("{category:08x}"));
        if directory_metadata(&category_path).is_err() {
            continue;
        }
        let Ok(entries) = fs::read_dir(category_path) else {
            skipped += 1;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let name = entry.file_name();
            let Some(lower) = name.to_str().and_then(hex_id) else {
                continue;
            };
            let title = (u64::from(category) << 32) | u64::from(lower);
            if let Some(game) = read_title(&entry.path(), title) {
                games.push(game);
            } else {
                skipped += 1;
            }
        }
    }
    (games, skipped)
}

fn sdmc_directory(user: &Path) -> PathBuf {
    // Azahar stores Qt's Data Storage group with spaces percent-encoded in the portable INI.
    let custom = (|| {
        let config = user.join("config/qt-config.ini");
        if directory_metadata(config.parent()?).is_err() || !plain_file(&config) {
            return None;
        }
        let settings = fs::read_to_string(config).ok()?;
        let value = |key| ini_value(&settings, "Data%20Storage", key);
        if value("use_custom_storage").as_deref() != Some("true")
            || value(r"use_custom_storage\default").as_deref() == Some("true")
            || value(r"sdmc_directory\default").as_deref() == Some("true")
        {
            return None;
        }
        let path = PathBuf::from(value("sdmc_directory")?.replace(r"\\", r"\"));
        path.is_absolute().then_some(path)
    })();
    custom.unwrap_or_else(|| user.join("sdmc"))
}

fn hex_id(value: &str) -> Option<u32> {
    if value.len() != 8 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(value, 16).ok()
}

fn read_title(directory: &Path, title: u64) -> Option<InstalledGame> {
    directory_metadata(directory).ok()?;
    let content = directory.join("content");
    directory_metadata(&content).ok()?;
    // The lowest TMD ID is the active one in Azahar's title manager.
    let (_, tmd) = fs::read_dir(&content)
        .ok()?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()?.to_str()? != "tmd" || !plain_file(&path) {
                return None;
            }
            Some((hex_id(path.file_stem()?.to_str()?)?, path))
        })
        .min_by_key(|(id, _)| *id)?;
    let (main_id, size) = main_content(&tmd, title)?;
    let path = content.join(format!("{main_id:08x}.app"));
    if !plain_file(&path) {
        return None;
    }
    // Keep the extended Windows path when the file is beyond Azahar's normal path limit.
    let path = dunce::canonicalize(path).ok()?;
    let mut file = File::open(&path).ok()?;
    let mut header = [0; 0x200];
    file.read_exact(&mut header).ok()?;
    let name = if &header[..4] == b"Z3DS" {
        None
    } else {
        if &header[0x100..0x104] != b"NCCH"
            || header[0x18d] & 2 == 0
            || file.metadata().ok()?.len() != size
        {
            return None;
        }
        smdh_name(&mut file, &header, size)
    };
    Some(InstalledGame {
        id: format!("azahar-{title:016x}"),
        name: name.unwrap_or_else(|| format!("Jogo instalado {title:016X}")),
        path,
    })
}

fn main_content(path: &Path, title: u64) -> Option<(u32, u64)> {
    let mut file = File::open(path).ok()?;
    let mut signature = [0; 4];
    file.read_exact(&mut signature).ok()?;
    let body_offset = match u32::from_be_bytes(signature) {
        0x10000 | 0x10003 => 0x240,
        0x10001 | 0x10004 => 0x140,
        0x10002 | 0x10005 => 0x40,
        _ => return None,
    };
    file.seek(SeekFrom::Start(body_offset)).ok()?;
    let mut body = [0; 0x9c4];
    file.read_exact(&mut body).ok()?;
    let title_id = u64::from_be_bytes(body[0x4c..0x54].try_into().ok()?);
    let count = u16::from_be_bytes(body[0x9e..0xa0].try_into().ok()?);
    let records_end = body_offset + body.len() as u64 + u64::from(count) * 0x30;
    if title_id != title || count == 0 || file.metadata().ok()?.len() < records_end {
        return None;
    }
    // Azahar uses the first content record as the executable for application titles.
    let mut main = [0; 0x30];
    file.read_exact(&mut main).ok()?;
    Some((
        u32::from_be_bytes(main[..4].try_into().ok()?),
        u64::from_be_bytes(main[8..16].try_into().ok()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog, library::Library};

    #[test]
    fn installed_game_uses_the_active_executable_and_metadata_title() {
        let active = tempfile::tempdir().unwrap();
        let titles = active.path().join("user/sdmc").join(SD_TITLES);
        let content = titles.join("00040000/00055e00/content");
        fs::create_dir_all(&content).unwrap();
        let title = 0x0004_0000_0005_5e00u64;

        let mut app = vec![0u8; 0x2600];
        app[0x100..0x104].copy_from_slice(b"NCCH");
        app[0x18d] = 2;
        app[0x1a0..0x1a4].copy_from_slice(&1u32.to_le_bytes());
        app[0x1a4..0x1a8].copy_from_slice(&18u32.to_le_bytes());
        app[0x200..0x204].copy_from_slice(b"icon");
        app[0x20c..0x210].copy_from_slice(&0x2200u32.to_le_bytes());
        app[0x400..0x404].copy_from_slice(b"SMDH");
        for (index, unit) in "Aventura do 3DS".encode_utf16().enumerate() {
            let start = 0x608 + index * 2;
            app[start..start + 2].copy_from_slice(&unit.to_le_bytes());
        }
        let main = content.join("0000000f.app");
        fs::write(&main, &app).unwrap();
        fs::write(content.join("00000000.app"), &app).unwrap();
        let mut tmd = vec![0u8; 0x140 + 0x9c4 + 0x60];
        tmd[..4].copy_from_slice(&0x10004u32.to_be_bytes());
        tmd[0x18c..0x194].copy_from_slice(&title.to_be_bytes());
        tmd[0x1de..0x1e0].copy_from_slice(&2u16.to_be_bytes());
        tmd[0xb04..0xb08].copy_from_slice(&15u32.to_be_bytes());
        tmd[0xb0c..0xb14].copy_from_slice(&(app.len() as u64).to_be_bytes());
        fs::write(content.join("00000002.tmd"), &tmd).unwrap();
        tmd[0xb04..0xb08].copy_from_slice(&0u32.to_be_bytes());
        fs::write(content.join("00000003.tmd"), &tmd).unwrap();
        fs::create_dir_all(titles.join("0004000e/00055e00/content")).unwrap();

        let (games, skipped) = installed_games(active.path());
        assert_eq!(skipped, 0);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "Aventura do 3DS");
        assert_eq!(games[0].path, main);
        let azahar = catalog::bundled()
            .unwrap()
            .into_iter()
            .find(|emulator| emulator.id.as_str() == "azahar")
            .unwrap();
        let library = Library::default();
        let shown = serde_json::to_value(library.view(azahar.id, skipped, &games)).unwrap();
        assert_eq!(shown["games"][0]["name"], "Aventura do 3DS");
        assert_eq!(shown["games"][0]["installed"], true);
        assert_eq!(
            library
                .game_to_launch(&azahar, &games[0].id, &games)
                .unwrap(),
            (main, false)
        );
    }
}

fn smdh_name(file: &mut File, header: &[u8; 0x200], size: u64) -> Option<String> {
    let exefs = u64::from(u32::from_le_bytes(header[0x1a0..0x1a4].try_into().ok()?)) * 0x200;
    let exefs_size = u64::from(u32::from_le_bytes(header[0x1a4..0x1a8].try_into().ok()?)) * 0x200;
    if exefs == 0 || exefs_size < 0x200 || exefs + exefs_size > size {
        return None;
    }
    file.seek(SeekFrom::Start(exefs)).ok()?;
    let mut entries = [0; 0x200];
    file.read_exact(&mut entries).ok()?;
    let icon = entries[..0xa0]
        .chunks_exact(16)
        .find(|entry| &entry[..8] == b"icon\0\0\0\0")?;
    let offset = u64::from(u32::from_le_bytes(icon[8..12].try_into().ok()?));
    let length = u64::from(u32::from_le_bytes(icon[12..16].try_into().ok()?));
    let mut smdh = [0; 8 + 16 * 0x200];
    if length < smdh.len() as u64 || 0x200 + offset + length > exefs_size {
        return None;
    }
    file.seek(SeekFrom::Start(exefs + 0x200 + offset)).ok()?;
    file.read_exact(&mut smdh).ok()?;
    if &smdh[..4] != b"SMDH" {
        return None;
    }
    [9, 1].into_iter().chain(0..16).find_map(|language| {
        let start = 8 + language * 0x200;
        let title: Vec<_> = smdh[start..start + 0x80]
            .chunks_exact(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .take_while(|&unit| unit != 0)
            .collect();
        let title = String::from_utf16_lossy(&title);
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        (!title.is_empty()).then_some(title)
    })
}
