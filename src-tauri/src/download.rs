use crate::catalog::{ArchiveType, Emulator};
use anyhow::{anyhow, bail, ensure, Context, Result};
use regex::Regex;
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufReader},
    path::Path,
    time::{Duration, Instant},
};
use tauri::ipc::Channel;
use tokio::io::AsyncWriteExt;

const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Resolving,
    Downloading,
    Verifying,
    Extracting,
    Configuring,
    Activating,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    phase: Phase,
    downloaded: u64,
    total: Option<u64>,
}

pub fn report(channel: &Channel<Progress>, phase: Phase) {
    let _ = channel.send(Progress {
        phase,
        downloaded: 0,
        total: None,
    });
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

pub struct DownloadAsset {
    pub name: String,
    pub kind: ArchiveType,
    url: Url,
    size: Option<u64>,
    sha256: Option<String>,
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("HubLauncher/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(45))
        .timeout(Duration::from_secs(600))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 8 || !official_url(attempt.url()) {
                attempt.error("Redirecionamento de download fora dos servidores oficiais")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}

pub async fn resolve(client: &Client, emulator: &Emulator) -> Result<DownloadAsset> {
    let response = client
        .get(emulator.release_api())
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context(
            "Não foi possível consultar a release no GitHub. Verifique a conexão e tente novamente",
        )?;
    let status = response.status();
    if status.as_u16() == 403 || status.as_u16() == 429 {
        bail!("O GitHub limitou as consultas. Aguarde alguns minutos e tente novamente.");
    }
    ensure!(
        status.is_success(),
        "A release {} de {} não está acessível no GitHub (HTTP {}).",
        emulator.tag,
        emulator.name,
        status.as_u16()
    );
    let release: Release = response
        .json()
        .await
        .context("Resposta inválida do GitHub")?;
    ensure!(
        !release.draft && release.tag_name == emulator.tag,
        "O GitHub retornou uma release diferente da versão solicitada."
    );
    select(emulator, release.assets)
}

fn select(emulator: &Emulator, assets: Vec<GitHubAsset>) -> Result<DownloadAsset> {
    let pattern = Regex::new(&emulator.asset_pattern.windows)?;
    let mut matching = assets
        .into_iter()
        .filter(|asset| pattern.is_match(&asset.name));
    let matched = matching.next();
    ensure!(
        matching.next().is_none(),
        "Mais de um pacote Windows x64 corresponde a {} {}. Abra a release para conferir.",
        emulator.name,
        emulator.tag
    );

    let (name, url, size, sha256) = match matched {
        Some(asset) => {
            let url = Url::parse(&asset.browser_download_url)?;
            let expected = format!(
                "/{}/{}/releases/download/{}/",
                emulator.owner, emulator.repo, emulator.tag
            );
            ensure!(
                url.host_str() == Some("github.com") && url.path().starts_with(&expected),
                "O endereço do pacote não pertence à release fixada"
            );
            let sha256 = asset.digest.as_deref().map(parse_digest).transpose()?;
            (asset.name, url, Some(asset.size), sha256)
        }
        None => {
            let override_url = emulator.download_url_override.as_deref().ok_or_else(|| anyhow!(
                "Nenhum pacote portátil Windows x64 foi encontrado para {} {}. Abra a release para conferir.",
                emulator.name, emulator.tag
            ))?;
            let url = Url::parse(override_url)?;
            let name = url
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .context("O endereço alternativo não identifica o pacote")?
                .to_owned();
            (name, url, None, None)
        }
    };
    ensure!(
        official_url(&url),
        "O endereço do pacote não é de um servidor oficial"
    );
    let kind = ArchiveType::from_name(&name).context("Formato de pacote não suportado")?;
    ensure!(
        kind == emulator.archive_type,
        "A extensão do pacote diverge do manifesto"
    );
    ensure!(
        kind != ArchiveType::ExeInstaller,
        "O pacote é um instalador. A instalação portátil exige ZIP ou 7z."
    );
    Ok(DownloadAsset {
        name,
        url,
        kind,
        size,
        sha256,
    })
}

fn parse_digest(digest: &str) -> Result<String> {
    let hex = digest
        .strip_prefix("sha256:")
        .context("O release informou um digest diferente de SHA-256")?;
    ensure!(
        hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "O SHA-256 informado na release é inválido"
    );
    Ok(hex.to_ascii_lowercase())
}

fn official_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
                    | "ppsspp.org"
                    | "www.ppsspp.org"
                    | "downloads.ppsspp.org"
            )
        )
}

pub async fn download(
    client: &Client,
    asset: &DownloadAsset,
    destination: &Path,
    progress: &Channel<Progress>,
) -> Result<String> {
    let mut response = client
        .get(asset.url.clone())
        .send()
        .await
        .context("Conexão com o servidor de download interrompida")?
        .error_for_status()
        .context("O servidor não disponibilizou o pacote")?;
    let total = asset.size.or_else(|| response.content_length());
    ensure!(
        total.is_none_or(|bytes| bytes <= MAX_DOWNLOAD_BYTES),
        "Pacote acima do limite de 2 GB"
    );
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .await?;
    let mut hash = Sha256::new();
    let mut downloaded = 0;
    let mut last_update = Instant::now();
    let _ = progress.send(Progress {
        phase: Phase::Downloading,
        downloaded,
        total,
    });
    while let Some(chunk) = response
        .chunk()
        .await
        .context("O download foi interrompido")?
    {
        downloaded += chunk.len() as u64;
        ensure!(
            downloaded <= MAX_DOWNLOAD_BYTES && total.is_none_or(|size| downloaded <= size),
            "O servidor enviou mais dados do que o esperado"
        );
        file.write_all(&chunk)
            .await
            .context("Não foi possível gravar o pacote. Confira o espaço em disco")?;
        hash.update(&chunk);
        if last_update.elapsed() >= Duration::from_millis(90) || total == Some(downloaded) {
            let _ = progress.send(Progress {
                phase: Phase::Downloading,
                downloaded,
                total,
            });
            last_update = Instant::now();
        }
    }
    ensure!(
        downloaded > 0 && total.is_none_or(|size| size == downloaded),
        "O pacote foi baixado incompleto"
    );
    file.sync_all().await?;
    report(progress, Phase::Verifying);
    let received = format!("{:x}", hash.finalize());
    verify_sha256(asset.sha256.as_deref(), &received)?;
    Ok(received)
}

fn verify_sha256(expected: Option<&str>, received: &str) -> Result<()> {
    ensure!(
        expected.is_none_or(|expected| expected == received),
        "A verificação SHA-256 falhou. O pacote baixado foi descartado."
    );
    Ok(())
}

pub fn file_hash(path: &Path) -> Result<String> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut hash = Sha256::new();
    io::copy(&mut reader, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, EmulatorId};

    #[test]
    fn rejects_a_validly_formatted_but_incorrect_sha256() {
        let published = "a".repeat(64);
        let actual = "b".repeat(64);
        assert!(verify_sha256(Some(&published), &actual).is_err());
        assert!(verify_sha256(Some(&published), &published).is_ok());
        assert!(verify_sha256(None, &actual).is_ok());
    }

    #[test]
    fn selects_portable_x64_and_rejects_empty_and_ambiguous_assets() {
        let catalog = catalog::bundled().unwrap();
        let pcsx2 = catalog
            .iter()
            .find(|emulator| emulator.id == EmulatorId::Pcsx2)
            .unwrap();
        let asset = |name: &str| GitHubAsset {
            name: name.into(),
            browser_download_url: format!(
                "{}/releases/download/{}/{}",
                pcsx2.repo_url, pcsx2.tag, name
            ),
            size: 20,
            digest: Some(format!("sha256:{}", "0".repeat(64))),
        };
        let picked = select(
            pcsx2,
            vec![
                asset("pcsx2-v2.8.2-windows-x64-Qt-symbols.7z"),
                asset("pcsx2-v2.8.2-windows-x64-installer.exe"),
                asset("pcsx2-v2.8.2-windows-x64-Qt.7z"),
            ],
        )
        .unwrap();
        assert_eq!(picked.kind, ArchiveType::SevenZip);
        assert!(select(pcsx2, vec![]).is_err());
        assert!(select(pcsx2, vec![asset(&picked.name), asset(&picked.name)]).is_err());
        assert!(parse_digest("sha256:corrompido").is_err());
    }
}
