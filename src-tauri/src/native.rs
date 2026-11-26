use anyhow::{ensure, Context, Result};
use std::{
    ffi::{OsStr, OsString},
    io, mem,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
        Threading::{
            OpenProcess, QueryFullProcessImageNameW, CREATE_NO_WINDOW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::{
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, SW_SHOWNORMAL,
        },
    },
};

const WEBVIEW2_DOWNLOAD: &str =
    "https://developer.microsoft.com/pt-br/microsoft-edge/webview2/#download-section";
pub const VISUAL_CPP_DOWNLOAD: &str = "https://learn.microsoft.com/pt-br/cpp/windows/latest-supported-vc-redist/#latest-supported-redistributable-version";

pub fn webview2_available() -> bool {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [
        (
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\{CLIENT}"),
        ),
        (HKEY_CURRENT_USER, format!(r"Software\{CLIENT}")),
    ]
    .into_iter()
    .filter_map(|(key, subkey)| registry_value(key, &subkey, "pv"))
    .any(|version| {
        let Ok(parts) = version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        parts.len() == 4 && parts.iter().any(|number| *number > 0)
    })
}

fn registry_value(key: HKEY, path: &str, name: &str) -> Option<String> {
    let mut value = [0u16; 128];
    let mut length = mem::size_of_val(&value) as u32;
    let status = unsafe {
        RegGetValueW(
            key,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut length,
        )
    };
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(without_terminator(&value)))
}

pub fn show_webview2_help() {
    let message = format!(
        "O Hub precisa do Microsoft Edge WebView2 Runtime para abrir.\n\n\
         Instale o runtime Evergreen x64 e abra o Hub novamente.\n\n\
         Abrir o download oficial da Microsoft?\n{WEBVIEW2_DOWNLOAD}"
    );
    if message_box(&message, MB_YESNO | MB_ICONWARNING) == IDYES {
        let _ = open(OsStr::new(WEBVIEW2_DOWNLOAD));
    }
}

pub fn show_error(message: &str) {
    message_box(message, MB_OK | MB_ICONERROR);
}

fn message_box(message: &str, flags: u32) -> i32 {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Hub").as_ptr(),
            flags,
        )
    }
}

pub fn open(target: &OsStr) -> Result<()> {
    let target = wide(target);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        result as isize > 32,
        "O Windows não conseguiu abrir este destino."
    );
    Ok(())
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn without_terminator(value: &[u16]) -> &[u16] {
    &value[..value
        .iter()
        .position(|part| *part == 0)
        .unwrap_or(value.len())]
}

pub fn missing_visual_cpp(install: &Path, dlls: &[String]) -> bool {
    let system = std::env::var_os("SystemRoot").map(|root| Path::new(&root).join("System32"));
    dlls.iter().any(|dll| {
        !install.join(dll).is_file()
            && !system
                .as_ref()
                .is_some_and(|folder| folder.join(dll).is_file())
    })
}

pub fn is_running(executable: &Path) -> Result<bool> {
    let Some(name) = executable.file_name() else {
        return Ok(false);
    };
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error())
            .context("Não foi possível consultar os emuladores abertos");
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut process = PROCESSENTRY32W {
        dwSize: mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut process) } == 0 {
        return Err(io::Error::last_os_error())
            .context("Não foi possível ler os processos em execução");
    }
    let expected = dunce::canonicalize(executable).unwrap_or_else(|_| executable.to_owned());
    loop {
        let candidate = OsString::from_wide(without_terminator(&process.szExeFile));
        if candidate.eq_ignore_ascii_case(name)
            && process_image_matches(process.th32ProcessID, &expected)
        {
            return Ok(true);
        }
        if unsafe { Process32NextW(snapshot.as_raw_handle(), &mut process) } == 0 {
            return Ok(false);
        }
    }
}

fn process_image_matches(pid: u32, executable: &Path) -> bool {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut name = vec![0u16; 32_768];
    let mut length = name.len() as u32;
    let success = unsafe {
        QueryFullProcessImageNameW(handle.as_raw_handle(), 0, name.as_mut_ptr(), &mut length)
    };
    if success == 0 {
        return false;
    }
    let path = OsString::from_wide(&name[..length as usize]);
    let path = dunce::canonicalize(Path::new(&path)).unwrap_or_else(|_| path.into());
    path.as_os_str()
        .eq_ignore_ascii_case(executable.as_os_str())
}

pub fn emulator_command(executable: &Path) -> Result<Command> {
    let mut command = Command::new(executable);
    command
        .current_dir(executable.parent().context("Pasta do emulador inválida")?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

pub fn install_azahar_cia(executable: &Path, package: &Path) -> Result<()> {
    let output = emulator_command(executable)?
        .arg("--install")
        .arg(package)
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("Não foi possível iniciar o instalador de CIA do Azahar.")?;
    // O Azahar 2127.0.1 retorna o InstallStatus da instalação somado a 2.
    match output.status.code() {
        Some(0) => Ok(()),
        Some(3 | 4) => anyhow::bail!("O Azahar não conseguiu abrir o arquivo selecionado."),
        Some(6) => anyhow::bail!("O Azahar não reconheceu o arquivo como um pacote CIA válido."),
        Some(7) => anyhow::bail!("Este pacote CIA está criptografado. Use um backup descriptografado do seu 3DS."),
        _ => anyhow::bail!("O Azahar não concluiu a instalação do CIA ({}). Confira o espaço livre e a integridade do arquivo.", output.status),
    }
}

pub fn wait_for_exit(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let start = Instant::now();
    loop {
        let status = child.try_wait()?;
        if status.is_some() || start.elapsed() >= timeout {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(60));
    }
}

pub fn generate_native_defaults(executable: &Path, args: &[String]) -> Result<()> {
    let mut child = emulator_command(executable)?
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("Não foi possível gerar as configurações padrão do emulador")?;
    match wait_for_exit(&mut child, Duration::from_secs(20))? {
        Some(status) => ensure!(
            status.success(),
            "O emulador não conseguiu gerar as configurações padrão ({status})."
        ),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("O emulador demorou demais para gerar as configurações padrão.");
        }
    }
    Ok(())
}
