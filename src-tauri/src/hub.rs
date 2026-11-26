use crate::{
    azahar_library::{self, InstalledGame},
    catalog::{self, Emulator, EmulatorId, Requirement, UserFile, UserFileKind},
    download::{self, Phase, Progress},
    install::{self, Installation, Status},
    library::{Library, LibraryView, SourceKind},
    native,
    switch_addons::{self, AddonKind, ImportedAddon, InstalledAddon},
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{async_runtime::spawn_blocking, ipc::Channel, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{Mutex as JobLock, MutexGuard};

type IpcResult<T> = std::result::Result<T, String>;

pub struct Hub {
    root: PathBuf,
    mode: DataMode,
    catalog: Vec<Emulator>,
    client: reqwest::Client,
    library: Mutex<Library>,
    jobs: HashMap<EmulatorId, JobLock<()>>,
    _instance: File,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum DataMode {
    Portable,
    Local,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    root: PathBuf,
    mode: DataMode,
    emulators: Vec<EmulatorView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmulatorView {
    id: EmulatorId,
    name: String,
    console: String,
    color: String,
    icon: String,
    tag: String,
    rom_extensions: Vec<String>,
    installation: Installation,
    user_files: Vec<UserFileView>,
}

#[derive(Serialize)]
struct UserFileView {
    #[serde(flatten)]
    file: UserFile,
    present: Option<bool>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum LibraryAction {
    View,
    AddFile,
    AddFolder,
    RemoveSource { source_id: String },
    RemoveGame { game_id: String },
    Rescan,
    SetFullscreen { enabled: bool },
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Location {
    Data,
    Release { id: EmulatorId },
    EmulatorFiles { id: EmulatorId },
    UserFileFolder { id: EmulatorId, file_id: String },
    VisualCpp,
}

impl Hub {
    fn new() -> Result<Self> {
        let (root, mode) = data_root()?;
        let lock_file = root.join(".hub.lock");
        if lock_file.exists() {
            ensure!(
                install::plain_file(&lock_file),
                "Arquivo de controle do Hub inválido"
            );
        }
        let instance = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_file)?;
        instance
            .try_lock()
            .context("O Hub já está aberto com esta pasta de dados.")?;

        let catalog = catalog::bundled()?;
        let staging = root.join(".staging");
        install::managed_directory(&staging)?;
        clean_staging(&staging)?;
        let emulators = root.join("emulators");
        install::managed_directory(&emulators)?;
        for emulator in &catalog {
            let base = emulators.join(emulator.id.as_str());
            install::managed_directory(&base)?;
            let _ = install::recover(&base, emulator);
        }
        install::managed_directory(&root.join("webview"))?;
        let library = Library::load(&root.join("library.json"))?;
        let jobs = catalog
            .iter()
            .map(|emulator| (emulator.id, JobLock::new(())))
            .collect();
        Ok(Self {
            root,
            mode,
            catalog,
            client: download::client()?,
            library: Mutex::new(library),
            jobs,
            _instance: instance,
        })
    }

    fn emulator(&self, id: EmulatorId) -> Result<&Emulator> {
        self.catalog
            .iter()
            .find(|emulator| emulator.id == id)
            .context("Emulador fora do catálogo")
    }

    fn base(&self, id: EmulatorId) -> PathBuf {
        self.root.join("emulators").join(id.as_str())
    }

    fn job(&self, id: EmulatorId) -> Result<MutexGuard<'_, ()>> {
        self.job_lock(id)?
            .try_lock()
            .context("Já há uma operação em andamento para este emulador.")
    }

    fn job_lock(&self, id: EmulatorId) -> Result<&JobLock<()>> {
        self.jobs.get(&id).context("Emulador fora do catálogo")
    }

    fn switch_game(&self, game_id: &str) -> Result<PathBuf> {
        let emulator = self.emulator(EmulatorId::Ruzu)?;
        let (path, _) = self
            .library
            .lock()
            .map_err(|_| anyhow::anyhow!("A biblioteca está indisponível."))?
            .game_to_launch(emulator, game_id, &[])?;
        Ok(path)
    }

    fn installed_games(&self, id: EmulatorId) -> (Vec<InstalledGame>, usize) {
        if id == EmulatorId::Azahar {
            return azahar_library::installed_games(&self.base(id).join("current"));
        }
        (Vec::new(), 0)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            root: self.root.clone(),
            mode: self.mode,
            emulators: self
                .catalog
                .iter()
                .map(|emulator| {
                    let base = self.base(emulator.id);
                    let active = base.join("current");
                    let installation = install::inspect(&base, emulator);
                    let user_files = emulator
                        .required_user_files
                        .iter()
                        .map(|file| UserFileView {
                            file: file.clone(),
                            present: install::user_file_present(&active, emulator, file),
                        })
                        .collect();
                    EmulatorView {
                        id: emulator.id,
                        name: emulator.name.clone(),
                        console: emulator.console.clone(),
                        color: emulator.color.clone(),
                        icon: emulator.icon.clone(),
                        tag: emulator.tag.clone(),
                        rom_extensions: emulator.rom_extensions.clone(),
                        installation,
                        user_files,
                    }
                })
                .collect(),
        }
    }

    fn library_action(
        &self,
        window: &WebviewWindow,
        id: EmulatorId,
        action: LibraryAction,
    ) -> Result<LibraryView> {
        let emulator = self.emulator(id)?;
        let picked = match action {
            LibraryAction::AddFile => {
                let extensions = emulator
                    .rom_extensions
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                window
                    .dialog()
                    .file()
                    .set_parent(window)
                    .set_title(format!("Adicionar jogo de {}", emulator.console))
                    .add_filter("Jogos compatíveis", &extensions)
                    .blocking_pick_file()
                    .map(|path| (path, SourceKind::File))
            }
            LibraryAction::AddFolder => window
                .dialog()
                .file()
                .set_parent(window)
                .set_title(format!("Adicionar pasta de jogos de {}", emulator.console))
                .blocking_pick_folder()
                .map(|path| (path, SourceKind::Folder)),
            _ => None,
        };
        let (installed, installed_skipped) = self.installed_games(id);
        let mut library = self
            .library
            .lock()
            .map_err(|_| anyhow::anyhow!("A biblioteca está indisponível."))?;
        let mut updated = library.clone();
        let skipped = match action {
            LibraryAction::View => return Ok(library.view(id, installed_skipped, &installed)),
            LibraryAction::AddFile | LibraryAction::AddFolder => match picked {
                Some((path, kind)) => updated.add_source(emulator, path.into_path()?, kind)?,
                None => return Ok(library.view(id, installed_skipped, &installed)),
            },
            LibraryAction::RemoveSource { source_id } => {
                updated.remove_source(emulator, &source_id)
            }
            LibraryAction::RemoveGame { game_id } => {
                updated.remove_game(emulator, &game_id);
                0
            }
            LibraryAction::Rescan => updated.rescan(emulator),
            LibraryAction::SetFullscreen { enabled } => {
                updated.set_fullscreen(id, enabled);
                0
            }
        };
        updated.save(&self.root.join("library.json"))?;
        *library = updated;
        Ok(library.view(id, skipped + installed_skipped, &installed))
    }
}

fn probe_data_directory(path: &Path) -> Result<PathBuf> {
    install::managed_directory(path)?;
    let mut probe = tempfile::NamedTempFile::new_in(path)?;
    probe.write_all(b"Hub")?;
    probe.close()?;
    Ok(dunce::canonicalize(path)?)
}

fn data_root() -> Result<(PathBuf, DataMode)> {
    let executable = std::env::current_exe()?;
    let parent = executable
        .parent()
        .context("Não foi possível localizar a pasta do Hub.exe")?;
    if let Ok(root) = probe_data_directory(&parent.join("data")) {
        return Ok((root, DataMode::Portable));
    }
    let local =
        std::env::var_os("LOCALAPPDATA").context("A pasta LocalAppData não está disponível")?;
    let root = probe_data_directory(&PathBuf::from(local).join("Hub"))
        .context("O Hub não conseguiu gravar na pasta do aplicativo nem em LocalAppData")?;
    Ok((root, DataMode::Local))
}

fn clean_staging(staging: &Path) -> Result<()> {
    for item in fs::read_dir(staging)? {
        let item = item?;
        if item.file_name().to_string_lossy().starts_with(".hub-job-")
            && install::directory_metadata(&item.path()).is_ok()
        {
            let _ = fs::remove_dir_all(item.path());
        }
    }
    Ok(())
}

fn ipc_error(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[tauri::command]
async fn get_hub_state(state: State<'_, Arc<Hub>>) -> IpcResult<Snapshot> {
    let hub = state.inner().clone();
    spawn_blocking(move || hub.snapshot())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn manage_library(
    window: WebviewWindow,
    state: State<'_, Arc<Hub>>,
    id: EmulatorId,
    action: LibraryAction,
) -> IpcResult<LibraryView> {
    let hub = state.inner().clone();
    spawn_blocking(move || hub.library_action(&window, id, action).map_err(ipc_error))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_emulator(
    state: State<'_, Arc<Hub>>,
    id: EmulatorId,
    progress: Channel<Progress>,
) -> IpcResult<()> {
    let hub = state.inner().clone();
    install_impl(&hub, id, progress).await.map_err(ipc_error)
}

#[tauri::command]
async fn install_azahar_cia(window: WebviewWindow, state: State<'_, Arc<Hub>>) -> IpcResult<bool> {
    let hub = state.inner().clone();
    let run = move || -> Result<bool> {
        let id = EmulatorId::Azahar;
        let _job = hub.job(id)?;
        let emulator = hub.emulator(id)?;
        let base = hub.base(id);
        install::recover(&base, emulator)?;
        let active = base.join("current");
        let executable = active.join(&emulator.executable);
        ensure!(
            install::plain_file(&executable),
            "Instale ou repare o Azahar antes de instalar um CIA."
        );
        install::directory_metadata(&active)?;
        ensure!(
            !native::is_running(&executable)?,
            "Feche o Azahar antes de instalar um CIA."
        );
        ensure!(
            !native::missing_visual_cpp(&active, &emulator.visual_cpp_dlls),
            "O Azahar precisa do Microsoft Visual C++ Redistributable x64."
        );
        let Some(package) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Instalar pacote no Azahar")
            .add_filter(
                "Pacotes de instalação de Nintendo 3DS",
                &["cia", "bcia", "zcia"],
            )
            .blocking_pick_file()
        else {
            return Ok(false);
        };
        let package = package.into_path()?;
        let extension = package
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase);
        ensure!(
            package.is_absolute()
                && install::plain_file(&package)
                && matches!(extension.as_deref(), Some("cia" | "bcia" | "zcia")),
            "Selecione um arquivo CIA, BCIA ou ZCIA disponível."
        );
        ensure!(
            !native::is_running(&executable)?,
            "Feche o Azahar antes de instalar um CIA."
        );
        install::configure(emulator, &active)?;
        native::install_azahar_cia(&executable, &package)?;
        Ok(true)
    };
    spawn_blocking(move || run().map_err(ipc_error))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_switch_addons(
    state: State<'_, Arc<Hub>>,
    game_id: String,
) -> IpcResult<Vec<InstalledAddon>> {
    let hub = state.inner().clone();
    async {
        let id = EmulatorId::Ruzu;
        let _job = hub.job_lock(id)?.lock().await;
        let game = hub.switch_game(&game_id)?;
        let active = hub.base(id).join("current");
        let profile = active.clone();
        let has_addons = spawn_blocking(move || -> Result<bool> {
            if !profile.try_exists()? {
                return Ok(false);
            }
            switch_addons::has_installed_addons(&profile)
        })
        .await??;
        if !has_addons {
            return Ok(Vec::new());
        }

        let tool = switch_addons::metadata_tool(&hub.client, &hub.root).await?;
        let staging = tempfile::Builder::new()
            .prefix(".hub-job-")
            .tempdir_in(hub.root.join(".staging"))?;
        spawn_blocking(move || switch_addons::list_installed(&active, &game, &tool, staging.path()))
            .await?
    }
    .await
    .map_err(ipc_error)
}

#[tauri::command]
async fn import_switch_addon(
    window: WebviewWindow,
    state: State<'_, Arc<Hub>>,
    game_id: String,
    kind: AddonKind,
    dropped_path: Option<PathBuf>,
    folder: bool,
) -> IpcResult<Option<ImportedAddon>> {
    let hub = state.inner().clone();
    async {
        let id = EmulatorId::Ruzu;
        let _job = hub.job(id)?;
        let emulator = hub.emulator(id)?;
        let base = hub.base(id);
        install::recover(&base, emulator)?;
        let active = base.join("current");
        let executable = active.join(&emulator.executable);
        ensure!(
            install::plain_file(&executable),
            "Instale o Ruzu antes de adicionar complementos."
        );
        ensure!(
            !native::is_running(&executable)?,
            "Feche o Ruzu antes de adicionar complementos."
        );
        let game = hub.switch_game(&game_id)?;
        let selected = match dropped_path {
            Some(path) => Some(path),
            None => {
                spawn_blocking(move || -> Result<Option<PathBuf>> {
                    let picker = window.dialog().file().set_parent(&window);
                    let picked = match (kind, folder) {
                        (AddonKind::Mod, true) => picker
                            .set_title("Selecionar pasta do mod")
                            .blocking_pick_folder(),
                        (AddonKind::Mod, false) => picker
                            .set_title("Selecionar arquivo do mod")
                            .add_filter("Mods compactados", &["zip", "7z"])
                            .blocking_pick_file(),
                        _ => picker
                            .set_title("Selecionar complemento Switch")
                            .add_filter("Pacotes Switch", &["nsp", "xci"])
                            .blocking_pick_file(),
                    };
                    picked
                        .map(|path| path.into_path().map_err(Into::into))
                        .transpose()
                })
                .await??
            }
        };
        let Some(input) = selected else {
            return Ok(None);
        };
        ensure!(input.is_absolute(), "Selecione um arquivo ou pasta local.");
        switch_addons::validate_selection(&game, &input, kind)?;
        let tool = switch_addons::metadata_tool(&hub.client, &hub.root).await?;
        let staging = tempfile::Builder::new()
            .prefix(".hub-job-")
            .tempdir_in(hub.root.join(".staging"))?;
        spawn_blocking(move || {
            ensure!(
                !native::is_running(&executable)?,
                "Feche o Ruzu antes de adicionar complementos."
            );
            switch_addons::import(&active, &game, &input, kind, &tool, staging.path()).map(Some)
        })
        .await?
    }
    .await
    .map_err(ipc_error)
}

async fn install_impl(hub: &Hub, id: EmulatorId, progress: Channel<Progress>) -> Result<()> {
    let _job = hub.job(id)?;
    let emulator = hub.emulator(id)?.clone();
    let base = hub.base(id);
    install::recover(&base, &emulator)?;
    let current = install::inspect(&base, &emulator);
    ensure!(
        !current.running,
        "Feche {} antes de atualizar.",
        emulator.name
    );
    if current.status == Status::Installed {
        return Ok(());
    }

    let staging = tempfile::Builder::new()
        .prefix(".hub-job-")
        .tempdir_in(hub.root.join(".staging"))?;
    download::report(&progress, Phase::Resolving);
    let asset = download::resolve(&hub.client, &emulator).await?;
    let archive = staging.path().join("package");
    let hash = download::download(&hub.client, &asset, &archive, &progress).await?;
    spawn_blocking(move || {
        install::prepare_and_activate(
            &emulator,
            &base,
            staging.path(),
            &archive,
            asset,
            hash,
            &progress,
        )
    })
    .await?
}

#[tauri::command]
async fn launch_emulator(
    state: State<'_, Arc<Hub>>,
    id: EmulatorId,
    game_id: Option<String>,
) -> IpcResult<()> {
    let hub = state.inner().clone();
    spawn_blocking(move || launch_impl(&hub, id, game_id.as_deref()).map_err(ipc_error))
        .await
        .map_err(|error| error.to_string())?
}

fn launch_impl(hub: &Hub, id: EmulatorId, game_id: Option<&str>) -> Result<()> {
    let _job = hub.job(id)?;
    let emulator = hub.emulator(id)?;
    let base = hub.base(id);
    install::recover(&base, emulator)?;
    let active = base.join("current");
    let executable = active.join(&emulator.executable);
    ensure!(
        install::plain_file(&executable),
        "Instale ou repare {} antes de abrir.",
        emulator.name
    );
    install::directory_metadata(&active)?;
    ensure!(
        !native::is_running(&executable)?,
        "{} já está aberto.",
        emulator.name
    );
    ensure!(
        !native::missing_visual_cpp(&active, &emulator.visual_cpp_dlls),
        "{} precisa do Microsoft Visual C++ Redistributable x64. Abra o link da Microsoft no painel de requisitos.",
        emulator.name
    );
    install::configure(emulator, &active)?;

    let arguments = if let Some(game_id) = game_id {
        for file in &emulator.required_user_files {
            if file.requirement == Requirement::Required
                && install::user_file_present(&active, emulator, file) != Some(true)
            {
                bail!(
                    "{} é necessário para jogar. Abra a pasta em Arquivos do console.",
                    file.label
                );
            }
        }
        let installed = if id == EmulatorId::Azahar && game_id.starts_with("azahar-") {
            hub.installed_games(id).0
        } else {
            Vec::new()
        };
        let library = hub
            .library
            .lock()
            .map_err(|_| anyhow::anyhow!("A biblioteca está indisponível."))?;
        let (path, fullscreen) = library.game_to_launch(emulator, game_id, &installed)?;
        emulator.game_arguments(&path, fullscreen)
    } else {
        Vec::new()
    };
    let mut child = native::emulator_command(&executable)?
        .args(arguments)
        .spawn()
        .with_context(|| format!("O Windows não conseguiu abrir {}", emulator.name))?;
    match native::wait_for_exit(&mut child, Duration::from_millis(520))? {
        Some(status) if !status.success() => {
            if matches!(
                status.code().map(|code| code as u32),
                Some(0xc0000135 | 0xc0000139 | 0xc000007b)
            ) {
                bail!("{} encerrou por uma dependência do Windows. Verifique o Visual C++ Redistributable x64.", emulator.name);
            }
            bail!(
                "{} encerrou ao iniciar ({status}). Confira os requisitos e o arquivo do jogo.",
                emulator.name
            );
        }
        None => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Some(_) => {}
    }
    Ok(())
}

#[tauri::command]
async fn open_location(state: State<'_, Arc<Hub>>, target: Location) -> IpcResult<()> {
    let hub = state.inner().clone();
    spawn_blocking(move || open_location_impl(&hub, target).map_err(ipc_error))
        .await
        .map_err(|error| error.to_string())?
}

fn open_location_impl(hub: &Hub, target: Location) -> Result<()> {
    let path = match target {
        Location::Data => hub.root.clone(),
        Location::Release { id } => {
            let emulator = hub.emulator(id)?;
            let prefix = format!("{}/releases/tag/", emulator.repo_url);
            ensure!(
                emulator.release_url.starts_with(&prefix),
                "A URL da release não corresponde ao catálogo."
            );
            return native::open(OsStr::new(&emulator.release_url));
        }
        Location::VisualCpp => return native::open(OsStr::new(native::VISUAL_CPP_DOWNLOAD)),
        Location::EmulatorFiles { id } => {
            let base = hub.base(id);
            let active = base.join("current");
            if active.is_dir() {
                active
            } else {
                base
            }
        }
        Location::UserFileFolder { id, file_id } => {
            let emulator = hub.emulator(id)?;
            let active = hub.base(id).join("current");
            let file = emulator
                .required_user_files
                .iter()
                .find(|file| file.id == file_id)
                .context("Destino de configuração desconhecido")?;
            let location = install::user_file_path(&active, emulator, file)
                .context("Use a interface do emulador para este arquivo")?;
            match file.kind {
                UserFileKind::File => location
                    .parent()
                    .context("Pasta de arquivos inválida")?
                    .to_owned(),
                _ => location,
            }
        }
    };
    ensure!(path.is_dir(), "A pasta ainda não está disponível.");
    native::open(path.as_os_str())
}

pub fn run() -> Result<()> {
    let hub = Arc::new(Hub::new()?);
    let webview_data = hub.root.join("webview");
    tauri::Builder::default()
        .manage(hub)
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?
                .data_directory(webview_data)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_hub_state,
            manage_library,
            install_emulator,
            install_azahar_cia,
            list_switch_addons,
            import_switch_addon,
            launch_emulator,
            open_location
        ])
        .run(tauri::generate_context!())
        .context("O Hub não conseguiu iniciar a janela")?;
    Ok(())
}
