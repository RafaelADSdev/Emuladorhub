use anyhow::{ensure, Context, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EmulatorId {
    Ruzu,
    Azahar,
    Pcsx2,
    Ppsspp,
}

impl EmulatorId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ruzu => "ruzu",
            Self::Azahar => "azahar",
            Self::Pcsx2 => "pcsx2",
            Self::Ppsspp => "ppsspp",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ArchiveType {
    Zip,
    #[serde(rename = "7z")]
    SevenZip,
    ExeInstaller,
}

impl ArchiveType {
    pub fn from_name(name: &str) -> Option<Self> {
        match Path::new(name)
            .extension()?
            .to_str()?
            .to_ascii_lowercase()
            .as_str()
        {
            "zip" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "exe" => Some(Self::ExeInstaller),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Emulator {
    pub id: EmulatorId,
    pub name: String,
    pub console: String,
    pub color: String,
    pub icon: String,
    pub repo_url: String,
    pub release_url: String,
    pub owner: String,
    pub repo: String,
    pub tag: String,
    pub asset_pattern: AssetPattern,
    pub download_url_override: Option<String>,
    pub archive_type: ArchiveType,
    #[serde(default)]
    pub single_wrapper_directory: bool,
    pub executable: PathBuf,
    pub portable: Vec<PortableEntry>,
    pub launch_args: LaunchArgs,
    pub rom_extensions: Vec<String>,
    pub required_user_files: Vec<UserFile>,
    pub visual_cpp_dlls: Vec<String>,
    pub default_config: DefaultConfig,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AssetPattern {
    pub windows: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PortableEntry {
    pub kind: PortableKind,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortableKind {
    File,
    Directory,
}

#[derive(Clone, Debug, Deserialize)]
pub struct LaunchArgs {
    pub game: Vec<String>,
    pub fullscreen: Vec<String>,
    pub windowed: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFile {
    pub id: String,
    pub label: String,
    pub relative_path: Option<PathBuf>,
    pub kind: UserFileKind,
    pub requirement: Requirement,
    pub guidance: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UserFileKind {
    File,
    BiosDirectory,
    Emulator,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Requirement {
    Required,
    Conditional,
    Optional,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultConfig {
    pub path: PathBuf,
    #[serde(default)]
    pub native_defaults_args: Vec<String>,
    pub sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl Emulator {
    pub fn release_api(&self) -> String {
        format!(
            "https://api.github.com/repos/{}/{}/releases/tags/{}",
            self.owner, self.repo, self.tag
        )
    }

    pub fn supports_game(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                self.rom_extensions
                    .iter()
                    .any(|supported| supported.eq_ignore_ascii_case(extension))
            })
    }

    pub fn game_arguments(&self, rom: &Path, fullscreen: bool) -> Vec<OsString> {
        let window_args = if fullscreen {
            &self.launch_args.fullscreen
        } else {
            &self.launch_args.windowed
        };
        let mut arguments = Vec::new();
        for token in &self.launch_args.game {
            match token.as_str() {
                "{rom}" => arguments.push(rom.as_os_str().to_owned()),
                "{fullscreen}" => arguments.extend(window_args.iter().map(OsString::from)),
                argument => arguments.push(OsString::from(argument)),
            }
        }
        arguments
    }
}

pub fn bundled() -> Result<Vec<Emulator>> {
    let manifest: Vec<Emulator> = serde_json::from_str(include_str!("../emulators.json"))
        .context("O catálogo de emuladores é inválido")?;
    let mut seen = HashSet::new();
    for emulator in &manifest {
        ensure!(seen.insert(emulator.id), "Emulador duplicado no catálogo");
        ensure!(
            tag_version(&emulator.tag).is_some(),
            "Versão inválida de {}",
            emulator.name
        );
        regex::Regex::new(&emulator.asset_pattern.windows)
            .with_context(|| format!("Filtro de downloads inválido para {}", emulator.name))?;
    }
    Ok(manifest)
}

pub fn tag_version(tag: &str) -> Option<Version> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    if let Some((base, release_candidate)) = tag.split_once("-rc") {
        if release_candidate.bytes().all(|byte| byte.is_ascii_digit())
            && !release_candidate.is_empty()
        {
            return Version::parse(&format!("{base}-rc.{release_candidate}")).ok();
        }
    }
    Version::parse(tag).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_tags_order_rc_numerically() {
        assert!(tag_version("v0.1.1-rc9") < tag_version("v0.1.1-rc10"));
        assert!(tag_version("v0.1.1-rc10") < tag_version("v0.1.1"));
    }

    #[test]
    fn game_paths_stay_a_single_argument() {
        let game = Path::new(r"G:\Meus jogos\edição verão.iso");
        let catalog = bundled().unwrap();
        let pcsx2 = catalog
            .iter()
            .find(|emulator| emulator.id == EmulatorId::Pcsx2)
            .unwrap();
        assert_eq!(
            pcsx2.game_arguments(game, true),
            [
                OsString::from("-fullscreen"),
                OsString::from("-nogui"),
                OsString::from("--"),
                game.into()
            ]
        );
    }
}
