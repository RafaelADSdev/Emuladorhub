use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::Path,
    process::Stdio,
    time::Duration,
};

const MAX_TABLE: u64 = 4 * 1024 * 1024;
const MAX_META: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Base,
    Update,
    Dlc,
    Other,
}

#[derive(Debug)]
pub struct Content {
    pub kind: ContentKind,
    pub title: u64,
    pub base_title: u64,
    pub version: u32,
}

#[derive(Clone, Copy)]
struct Span {
    offset: u64,
    size: u64,
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn partition(
    file: &mut (impl Read + Seek),
    span: Span,
    hashed: bool,
) -> Result<BTreeMap<String, Span>> {
    ensure!(span.size >= 16, "O pacote está incompleto.");
    file.seek(SeekFrom::Start(span.offset))?;
    let mut header = [0; 16];
    file.read_exact(&mut header)?;
    let magic = if hashed { b"HFS0" } else { b"PFS0" };
    ensure!(&header[..4] == magic, "Formato de pacote Switch inválido.");
    let entries = u32_at(&header, 4) as u64;
    let names_size = u32_at(&header, 8) as u64;
    let entry_size = if hashed { 64 } else { 24 };
    let names_offset = entries * entry_size;
    let table_size = names_offset + names_size;
    ensure!(
        table_size <= MAX_TABLE && 16 + table_size <= span.size,
        "Tabela do pacote inválida."
    );
    let mut table = vec![0; table_size as usize];
    file.read_exact(&mut table)?;
    let names = &table[names_offset as usize..];
    let data_size = span.size - 16 - table_size;
    let data_offset = span.offset + 16 + table_size;
    let mut files = BTreeMap::new();
    for entry in table[..names_offset as usize].chunks_exact(entry_size as usize) {
        let offset = u64_at(entry, 0);
        let size = u64_at(entry, 8);
        ensure!(
            offset <= data_size && size <= data_size - offset,
            "Arquivo incompleto dentro do pacote."
        );
        let tail = names
            .get(u32_at(entry, 16) as usize..)
            .context("Nome de entrada inválido.")?;
        let end = tail
            .iter()
            .position(|byte| *byte == 0)
            .context("Nome de entrada inválido.")?;
        let name = std::str::from_utf8(&tail[..end])?.to_ascii_lowercase();
        ensure!(
            files
                .insert(
                    name,
                    Span {
                        offset: data_offset + offset,
                        size
                    }
                )
                .is_none(),
            "O pacote tem entradas duplicadas."
        );
    }
    Ok(files)
}

fn container(file: &mut File, extension: &str) -> Result<BTreeMap<String, Span>> {
    let size = file.metadata()?.len();
    let mut magic = [0; 4];
    file.read_exact(&mut magic)?;
    if extension == "nsp" {
        ensure!(
            &magic == b"PFS0",
            "O conteúdo do arquivo não corresponde ao formato NSP."
        );
        return partition(file, Span { offset: 0, size }, false);
    }
    ensure!(size >= 0x138, "Use um arquivo de jogo NSP ou XCI completo.");
    file.seek(SeekFrom::Start(0x100))?;
    file.read_exact(&mut magic)?;
    ensure!(
        &magic == b"HEAD",
        "Use um arquivo de jogo NSP ou XCI completo."
    );
    file.seek(SeekFrom::Start(0x130))?;
    let mut offset = [0; 8];
    file.read_exact(&mut offset)?;
    let offset = u64::from_le_bytes(offset);
    ensure!(offset < size, "Partição XCI inválida.");
    let root = partition(
        file,
        Span {
            offset,
            size: size - offset,
        },
        true,
    )?;
    let secure = root
        .get("secure")
        .context("O XCI não tem partição de jogos.")?;
    partition(file, *secure, true)
}

fn cnmt(bytes: &[u8]) -> Result<Content> {
    ensure!(bytes.len() >= 32, "Metadados do jogo incompletos.");
    let title = u64_at(bytes, 0);
    let version = u32_at(bytes, 8);
    let kind = match bytes[12] {
        0x80 => ContentKind::Base,
        0x81 => ContentKind::Update,
        0x82 => ContentKind::Dlc,
        _ => ContentKind::Other,
    };
    let base_title = match kind {
        ContentKind::Update | ContentKind::Dlc => {
            ensure!(
                bytes.len() >= 40 && u16::from_le_bytes([bytes[14], bytes[15]]) >= 8,
                "Pacote sem identificação do jogo base."
            );
            u64_at(bytes, 32)
        }
        _ => title,
    };
    ensure!(
        title != 0 && base_title != 0,
        "Identificação inválida no pacote."
    );
    Ok(Content {
        kind,
        title,
        base_title,
        version,
    })
}

fn metadata_name(name: &str) -> bool {
    name.strip_suffix(".cnmt.nca")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub fn read_content(
    input: &Path,
    extension: &str,
    tool: &Path,
    keys: &Path,
    scratch: &Path,
) -> Result<Vec<Content>> {
    let mut file = File::open(input).context("Não foi possível abrir o pacote Switch.")?;
    let files = container(&mut file, extension)?;
    let metadata = files
        .iter()
        .filter(|(name, _)| metadata_name(name))
        .collect::<Vec<_>>();
    ensure!(
        !metadata.is_empty() && metadata.len() <= 64,
        "O pacote não tem metadados Switch reconhecíveis."
    );
    let mut content = Vec::new();
    for (_, span) in metadata {
        ensure!(
            span.size <= MAX_META,
            "Metadados acima do tamanho suportado."
        );
        let folder = tempfile::tempdir_in(scratch)?;
        let source = folder.path().join("metadata.nca");
        let extracted = folder.path().join("cnmt");
        fs::create_dir(&extracted)?;
        file.seek(SeekFrom::Start(span.offset))?;
        let mut target = File::create(&source)?;
        ensure!(
            io::copy(&mut (&mut file).take(span.size), &mut target)? == span.size,
            "O pacote mudou durante a leitura."
        );
        drop(target);
        let tree = folder.path().join("tree.txt");
        run_reader(
            tool,
            keys,
            &source,
            &["--fstree"],
            Stdio::from(File::create(&tree)?),
        )?;
        ensure!(tree.metadata()?.len() <= MAX_META, "Metadados inválidos.");
        let listing = fs::read_to_string(tree)?;
        let name = cnmt_name(&listing).context("Os metadados do pacote não contêm um CNMT reconhecível. Confira o arquivo e as chaves do Ruzu.")?;
        // The Windows release's single-file extraction has a path-handling issue.
        // Only extract section zero after verifying it is exactly one plain file.
        run_reader(
            tool,
            keys,
            &source,
            &["-x", "/0", &format!("{}/", slash(&extracted))],
            Stdio::null(),
        )?;
        let path = extracted.join(name);
        ensure!(
            crate::install::plain_file(&path) && path.metadata()?.len() <= MAX_META,
            "Metadados inválidos."
        );
        let bytes = fs::read(path)?;
        let entry = cnmt(&bytes)?;
        if matches!(entry.kind, ContentKind::Update | ContentKind::Dlc) {
            validate_records(&bytes, &files)?;
        }
        content.push(entry);
    }
    Ok(content)
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn cnmt_name(output: &str) -> Option<&str> {
    let (_, tree) = output.split_once("[ContentArchive/Tree]")?;
    let nodes: Vec<_> = tree
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    let [" meta:/", "  0/", line] = nodes.as_slice() else {
        return None;
    };
    let name = line.strip_prefix("   ")?;
    let stem = name.strip_suffix(".cnmt")?;
    (!stem.is_empty()
        && stem.len() <= 100
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then_some(name)
}

fn run_reader(tool: &Path, keys: &Path, source: &Path, args: &[&str], stdout: Stdio) -> Result<()> {
    let mut child = crate::native::emulator_command(tool)?
        .args(["-k", &slash(keys), "-t", "nca"])
        .args(args)
        .arg(slash(source))
        .stdout(stdout)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
        .context("Não foi possível iniciar o leitor de metadados Switch.")?;
    let status = crate::native::wait_for_exit(&mut child, Duration::from_secs(15))?;
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    ensure!(status.is_some_and(|status| status.success()), "Não foi possível ler os metadados. Confira se o arquivo está completo e se as chaves do Ruzu são compatíveis.");
    Ok(())
}

fn validate_records(bytes: &[u8], files: &BTreeMap<String, Span>) -> Result<()> {
    let start = 32 + u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    let count = u16::from_le_bytes([bytes[16], bytes[17]]) as usize;
    const RECORD_SIZE: usize = 56;
    ensure!(
        count > 0 && start + count * RECORD_SIZE <= bytes.len(),
        "Metadados do complemento incompletos."
    );
    let mut required = 0;
    for record in bytes[start..start + count * RECORD_SIZE].chunks_exact(RECORD_SIZE) {
        if record[54] == 6 {
            continue;
        } // Optional delta fragment.
        let id: String = record[32..48]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut size = [0; 8];
        size[..6].copy_from_slice(&record[48..54]);
        ensure!(
            files
                .get(&format!("{id}.nca"))
                .is_some_and(|span| span.size == u64::from_le_bytes(size)),
            "O complemento está incompleto. Confira se todas as partes foram extraídas."
        );
        required += 1;
    }
    ensure!(
        required > 0,
        "O arquivo contém apenas fragmentos de atualização."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn extracts_only_plain_cnmt_names_from_section_zero() {
        let tree = "[ContentArchive/Tree]\n meta:/\n  0/\n   Application_0100000000000000.cnmt\n";
        assert_eq!(cnmt_name(tree), Some("Application_0100000000000000.cnmt"));
        assert!(cnmt_name(&format!("{tree}   ../../wrong.cnmt\n")).is_none());
    }

    #[test]
    fn reads_the_base_title_for_an_update_and_dlc() {
        let title = 0x0100_1234_5678_0000u64;
        let mut bytes = [0; 48];
        bytes[..8].copy_from_slice(&(title + 0x800).to_le_bytes());
        bytes[8..12].copy_from_slice(&65536u32.to_le_bytes());
        bytes[12] = 0x81;
        bytes[14] = 16;
        bytes[32..40].copy_from_slice(&title.to_le_bytes());
        let update = cnmt(&bytes).unwrap();
        assert_eq!(update.kind, ContentKind::Update);
        assert_eq!(update.base_title, title);
        assert_eq!(update.version, 65536);
        bytes[12] = 0x82;
        assert_eq!(cnmt(&bytes).unwrap().kind, ContentKind::Dlc);
        assert!(cnmt(&bytes[..32]).is_err());
    }

    #[test]
    fn rejects_partition_records_that_point_outside_the_package() {
        let mut bytes = vec![0; 42];
        bytes[..4].copy_from_slice(b"PFS0");
        bytes[4] = 1;
        bytes[8] = 2;
        bytes[24] = 1;
        bytes[40] = b'a';
        let size = bytes.len() as u64;
        assert!(partition(&mut Cursor::new(bytes), Span { offset: 0, size }, false).is_err());
    }
}
