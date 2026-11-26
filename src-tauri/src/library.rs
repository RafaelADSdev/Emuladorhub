use crate::{
    archive::is_reparse_point,
    azahar_library::InstalledGame,
    catalog::{Emulator, EmulatorId},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufReader, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    File,
    Folder,
}

#[derive(Clone, Deserialize, Serialize)]
struct Source {
    id: String,
    path: PathBuf,
    kind: SourceKind,
}

#[derive(Clone, Deserialize, Serialize)]
struct Game {
    id: String,
    path: PathBuf,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Collection {
    sources: Vec<Source>,
    games: Vec<Game>,
    hidden: HashSet<String>,
    fullscreen: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Library(HashMap<EmulatorId, Collection>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    sources: Vec<SourceView>,
    games: Vec<GameView>,
    fullscreen: bool,
    skipped: usize,
}

#[derive(Serialize)]
struct SourceView {
    id: String,
    path: PathBuf,
    kind: SourceKind,
    available: bool,
}

#[derive(Serialize)]
struct GameView {
    id: String,
    name: String,
    path: PathBuf,
    extension: String,
    available: bool,
    installed: bool,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::File::open(path) {
            Ok(file) => serde_json::from_reader(BufReader::new(file))
                .context("Os dados da biblioteca não puderam ser lidos."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("Não foi possível abrir o arquivo da biblioteca"),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(
            path.parent().context("Pasta da biblioteca inválida")?,
        )?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.as_file_mut().write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)
            .context("Não foi possível salvar as mudanças na biblioteca")?;
        Ok(())
    }

    pub fn view(&self, id: EmulatorId, skipped: usize, installed: &[InstalledGame]) -> LibraryView {
        let empty = Collection::default();
        let collection = self.0.get(&id).unwrap_or(&empty);
        let installed_paths: HashSet<_> =
            installed.iter().map(|game| path_id(&game.path)).collect();
        let mut games: Vec<_> = collection
            .games
            .iter()
            .filter(|game| !installed_paths.contains(&game.id))
            .map(|game| GameView {
                id: game.id.clone(),
                name: game
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path: game.path.clone(),
                extension: game
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_uppercase(),
                available: is_plain_file(&game.path),
                installed: false,
            })
            .collect();
        if !installed.is_empty() {
            games.extend(installed.iter().map(|game| GameView {
                id: game.id.clone(),
                name: game.name.clone(),
                path: game.path.clone(),
                extension: "APP".into(),
                available: is_plain_file(&game.path),
                installed: true,
            }));
            games.sort_by_cached_key(|game| (game.name.to_lowercase(), game.id.clone()));
        }
        LibraryView {
            sources: collection
                .sources
                .iter()
                .map(|source| SourceView {
                    id: source.id.clone(),
                    path: source.path.clone(),
                    kind: source.kind,
                    available: source_available(source),
                })
                .collect(),
            games,
            fullscreen: collection.fullscreen,
            skipped,
        }
    }

    pub fn add_source(
        &mut self,
        emulator: &Emulator,
        path: PathBuf,
        kind: SourceKind,
    ) -> Result<usize> {
        let path =
            dunce::canonicalize(&path).context("O caminho selecionado não está disponível")?;
        let source = Source {
            id: path_id(&path),
            path,
            kind,
        };
        ensure!(
            source_available(&source),
            "O item selecionado não está disponível"
        );
        let collection = self.0.entry(emulator.id).or_default();
        if kind == SourceKind::File {
            ensure!(
                emulator.supports_game(&source.path),
                "Formato incompatível com {}. Use {}.",
                emulator.name,
                emulator.rom_extensions.join(", ")
            );
            collection.hidden.remove(&source.id);
        }
        if !collection
            .sources
            .iter()
            .any(|existing| existing.id == source.id)
        {
            collection.sources.push(source);
        }
        Ok(index(collection, emulator))
    }

    pub fn remove_source(&mut self, emulator: &Emulator, id: &str) -> usize {
        let collection = self.0.entry(emulator.id).or_default();
        collection.sources.retain(|source| source.id != id);
        index(collection, emulator)
    }

    pub fn remove_game(&mut self, emulator: &Emulator, id: &str) {
        let collection = self.0.entry(emulator.id).or_default();
        if collection.games.iter().any(|game| game.id == id) {
            collection.hidden.insert(id.to_owned());
            collection.games.retain(|game| game.id != id);
            collection
                .sources
                .retain(|source| source.kind != SourceKind::File || source.id != id);
        }
    }

    pub fn rescan(&mut self, emulator: &Emulator) -> usize {
        index(self.0.entry(emulator.id).or_default(), emulator)
    }

    pub fn set_fullscreen(&mut self, id: EmulatorId, enabled: bool) {
        self.0.entry(id).or_default().fullscreen = enabled;
    }

    pub fn game_to_launch(
        &self,
        emulator: &Emulator,
        id: &str,
        installed: &[InstalledGame],
    ) -> Result<(PathBuf, bool)> {
        let collection = self.0.get(&emulator.id);
        let path = installed
            .iter()
            .find(|game| game.id == id)
            .map(|game| &game.path)
            .or_else(|| {
                collection?
                    .games
                    .iter()
                    .find(|game| game.id == id)
                    .map(|game| &game.path)
            })
            .context("Este jogo não está na biblioteca")?;
        ensure!(
            path.is_absolute() && emulator.supports_game(path),
            "Formato ou caminho de jogo incompatível"
        );
        ensure!(
            is_plain_file(path),
            "O arquivo do jogo não está disponível. Verifique o caminho ou atualize a biblioteca."
        );
        Ok((
            path.clone(),
            collection.is_some_and(|collection| collection.fullscreen),
        ))
    }
}

fn source_available(source: &Source) -> bool {
    fs::symlink_metadata(&source.path).is_ok_and(|metadata| {
        !is_reparse_point(&metadata)
            && match source.kind {
                SourceKind::File => metadata.is_file(),
                SourceKind::Folder => metadata.is_dir(),
            }
    })
}

fn is_plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && !is_reparse_point(&metadata))
}

fn path_id(path: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes())
    )
}

fn index(collection: &mut Collection, emulator: &Emulator) -> usize {
    let mut skipped = 0;
    let mut games = BTreeMap::new();
    let mut add = |path: PathBuf| {
        let id = path_id(&path);
        if emulator.supports_game(&path) && !collection.hidden.contains(&id) {
            games.entry(id.clone()).or_insert(Game { id, path });
        }
    };
    for source in &collection.sources {
        if source.kind == SourceKind::File {
            add(source.path.clone());
            continue;
        }
        if !source_available(source) {
            skipped += 1;
            continue;
        }
        let entries = WalkDir::new(&source.path)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                entry
                    .metadata()
                    .is_ok_and(|metadata| !is_reparse_point(&metadata))
            });
        for entry in entries {
            match entry {
                Ok(entry)
                    if entry.file_type().is_file() && emulator.supports_game(entry.path()) =>
                {
                    add(entry.into_path());
                }
                Err(_) => skipped += 1,
                _ => {}
            }
        }
    }
    collection.games = games.into_values().collect();
    collection.games.sort_by_cached_key(|game| {
        (
            game.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase(),
            game.id.clone(),
        )
    });
    skipped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn library_deduplicates_sources_and_removal_preserves_the_game_file() {
        let catalog = catalog::bundled().unwrap();
        let psp = catalog
            .iter()
            .find(|emulator| emulator.id == EmulatorId::Ppsspp)
            .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let rom = folder.path().join("Jogo de Verão.CSO");
        fs::write(&rom, b"test fixture").unwrap();
        fs::write(folder.path().join("personagem.txt"), b"not a ROM").unwrap();
        let mut library = Library::default();
        library
            .add_source(psp, folder.path().to_owned(), SourceKind::Folder)
            .unwrap();
        library
            .add_source(psp, rom.clone(), SourceKind::File)
            .unwrap();
        let view = library.view(psp.id, 0, &[]);
        assert_eq!(view.games.len(), 1);
        library.remove_game(psp, &view.games[0].id);
        library.rescan(psp);
        let save_path = folder.path().join("library.json");
        library.save(&save_path).unwrap();
        library.save(&save_path).unwrap();
        assert!(Library::load(&save_path)
            .unwrap()
            .view(psp.id, 0, &[])
            .games
            .is_empty());
        assert!(rom.exists());
    }
}
