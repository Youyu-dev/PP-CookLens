use std::{
    fmt,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use reqwest::{blocking::Client as BlockingClient, header::ACCEPT, Client, Url};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::{Builder as TempFileBuilder, NamedTempFile};

const GITHUB_REPOSITORY_ENV: &str = "COOKLENS_GITHUB_REPOSITORY";
const CHECKSUM_ASSET_NAME: &str = "SHA256SUMS.txt";
const MAX_CHECKSUM_MANIFEST_BYTES: usize = 256 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(5);
const DOWNLOAD_CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateSource {
    GitHub,
}

impl fmt::Display for UpdateSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("GitHub")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallerKind {
    Msi,
    Nsis,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallerAsset {
    pub kind: InstallerKind,
    pub name: String,
    pub download_url: String,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AvailableUpdate {
    pub version: Version,
    pub release_url: String,
    pub source: UpdateSource,
    pub notice: Option<String>,
    pub assets: Vec<InstallerAsset>,
    checksum_url: Option<String>,
}

pub struct VerifiedInstaller {
    file: NamedTempFile,
    pub version: Version,
    pub source: UpdateSource,
    pub kind: InstallerKind,
}

impl VerifiedInstaller {
    #[cfg(test)]
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    pub(crate) fn persist_for_install(self) -> Result<PathBuf, String> {
        let (_, path) = self
            .file
            .keep()
            .map_err(|error| format!("无法保留已校验的安装程序：{error}"))?;
        Ok(path)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DownloadProgress {
    pub source: UpdateSource,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateDownloadError {
    Cancelled,
    Transfer(String),
    File(String),
    MissingAsset(InstallerKind),
    MissingChecksum(String),
    InvalidChecksum(String),
}

impl fmt::Display for UpdateDownloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("更新下载已取消"),
            Self::Transfer(message)
            | Self::File(message)
            | Self::MissingChecksum(message)
            | Self::InvalidChecksum(message) => formatter.write_str(message),
            Self::MissingAsset(kind) => {
                write!(formatter, "没有适用于当前安装渠道的 {kind:?} 更新包")
            }
        }
    }
}

impl std::error::Error for UpdateDownloadError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateCheckError {
    SourceUnavailable(String),
    InvalidMetadata(String),
}

impl fmt::Display for UpdateCheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceUnavailable(message) | Self::InvalidMetadata(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for UpdateCheckError {}

#[derive(Clone, Debug, Deserialize)]
struct ReleaseMetadata {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAssetMetadata>,
}

#[derive(Clone, Debug, Deserialize)]
struct ReleaseAssetMetadata {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ProviderError {
    Unavailable(String),
    InvalidMetadata(String),
}

trait ReleaseProvider: Send + Sync {
    fn source(&self) -> UpdateSource;
    fn fetch_latest(&self) -> Result<ReleaseMetadata, ProviderError>;
    fn download(
        &self,
        url: &str,
        output: &mut dyn Write,
        cancelled: &AtomicBool,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<(), DownloadTransportError>;
}

enum DownloadTransportError {
    Network(String),
    Cancelled,
    File(String),
}

struct HttpReleaseProvider {
    source: UpdateSource,
    endpoint: String,
    client: BlockingClient,
    download_client: Client,
}

impl HttpReleaseProvider {
    fn new(source: UpdateSource, endpoint: String) -> Result<Self, ProviderError> {
        let endpoint_url = Url::parse(&endpoint).map_err(|error| {
            ProviderError::InvalidMetadata(format!("{source} 更新地址无效：{error}"))
        })?;
        if endpoint_url.scheme() != "https" || endpoint_url.host_str().is_none() {
            return Err(ProviderError::InvalidMetadata(format!(
                "{source} 更新地址必须使用 HTTPS"
            )));
        }

        let client = BlockingClient::builder()
            .timeout(REQUEST_TIMEOUT)
            .https_only(true)
            .user_agent(concat!("CookLens/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| {
                ProviderError::Unavailable(format!("无法创建 {source} 更新客户端：{error}"))
            })?;
        let download_client = Client::builder()
            .connect_timeout(REQUEST_TIMEOUT)
            .https_only(true)
            .user_agent(concat!("CookLens/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| {
                ProviderError::Unavailable(format!("无法创建 {source} 下载客户端：{error}"))
            })?;

        Ok(Self {
            source,
            endpoint,
            client,
            download_client,
        })
    }
}

impl ReleaseProvider for HttpReleaseProvider {
    fn source(&self) -> UpdateSource {
        self.source
    }

    fn fetch_latest(&self) -> Result<ReleaseMetadata, ProviderError> {
        let response = self
            .client
            .get(&self.endpoint)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .map_err(|error| {
                ProviderError::Unavailable(format!("{0} 请求失败：{error}", self.source))
            })?;
        if !response.status().is_success() {
            return Err(ProviderError::Unavailable(format!(
                "{0} 返回 HTTP {1}",
                self.source,
                response.status()
            )));
        }
        response.json().map_err(|error| {
            let message = format!("{0} 发行信息读取失败：{error}", self.source);
            if error.is_timeout() || error.is_connect() || error.is_body() {
                ProviderError::Unavailable(message)
            } else {
                ProviderError::InvalidMetadata(message)
            }
        })
    }

    fn download(
        &self,
        url: &str,
        output: &mut dyn Write,
        cancelled: &AtomicBool,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<(), DownloadTransportError> {
        require_https_url(url, "下载地址").map_err(DownloadTransportError::Network)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(DownloadTransportError::Cancelled);
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| DownloadTransportError::Network(error.to_string()))?
            .block_on(download_http(
                &self.download_client,
                self.source,
                url,
                output,
                cancelled,
                on_progress,
            ))
    }
}

async fn download_http(
    client: &Client,
    source: UpdateSource,
    url: &str,
    output: &mut dyn Write,
    cancelled: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), DownloadTransportError> {
    let response_request = client.get(url).send();
    tokio::pin!(response_request);
    let response = loop {
        tokio::select! {
            result = &mut response_request => {
                break result.map_err(|error| DownloadTransportError::Network(error.to_string()))?;
            }
            _ = tokio::time::sleep(DOWNLOAD_CANCEL_POLL_INTERVAL) => {
                if cancelled.load(Ordering::Acquire) {
                    return Err(DownloadTransportError::Cancelled);
                }
            }
        }
    };
    if cancelled.load(Ordering::Acquire) {
        return Err(DownloadTransportError::Cancelled);
    }
    if !response.status().is_success() {
        return Err(DownloadTransportError::Network(format!(
            "{source} 下载返回 HTTP {}",
            response.status()
        )));
    }

    let total_bytes = response.content_length();
    let mut response = response;
    let mut received_bytes = 0u64;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(DownloadTransportError::Cancelled);
        }
        let next_chunk = tokio::time::timeout(DOWNLOAD_READ_TIMEOUT, response.chunk());
        tokio::pin!(next_chunk);
        let chunk = loop {
            tokio::select! {
                result = &mut next_chunk => {
                    break result
                        .map_err(|_| DownloadTransportError::Network("下载读取超时".to_owned()))?
                        .map_err(|error| DownloadTransportError::Network(error.to_string()))?;
                }
                _ = tokio::time::sleep(DOWNLOAD_CANCEL_POLL_INTERVAL) => {
                    if cancelled.load(Ordering::Acquire) {
                        return Err(DownloadTransportError::Cancelled);
                    }
                }
            }
        };
        let Some(chunk) = chunk else {
            break;
        };
        output
            .write_all(&chunk)
            .map_err(|error| DownloadTransportError::File(error.to_string()))?;
        received_bytes += chunk.len() as u64;
        on_progress(received_bytes, total_bytes);
    }
    if total_bytes.is_some_and(|total| total != received_bytes) {
        return Err(DownloadTransportError::Network(
            "下载内容长度与服务器声明不一致".to_owned(),
        ));
    }
    Ok(())
}

struct UpdateChecker {
    github: Arc<dyn ReleaseProvider>,
}

impl UpdateChecker {
    fn check(
        &self,
        current_version: &Version,
    ) -> Result<Option<AvailableUpdate>, UpdateCheckError> {
        match self.github.fetch_latest() {
            Ok(release) => match make_update(release, self.github.source(), current_version) {
                Ok(update) => Ok(update),
                Err(CandidateError::MissingInstallers(version)) => {
                    Err(UpdateCheckError::InvalidMetadata(format!(
                        "GitHub {version} 缺少匹配的 Windows x64 安装资产"
                    )))
                }
                Err(CandidateError::InvalidMetadata(message)) => {
                    Err(UpdateCheckError::InvalidMetadata(message))
                }
            },
            Err(ProviderError::Unavailable(message)) => {
                Err(UpdateCheckError::SourceUnavailable(message))
            }
            Err(ProviderError::InvalidMetadata(message)) => {
                Err(UpdateCheckError::InvalidMetadata(message))
            }
        }
    }
}

#[derive(Debug)]
enum CandidateError {
    MissingInstallers(Version),
    InvalidMetadata(String),
}

fn make_update(
    release: ReleaseMetadata,
    source: UpdateSource,
    current_version: &Version,
) -> Result<Option<AvailableUpdate>, CandidateError> {
    let version = parse_version(&release).map_err(CandidateError::InvalidMetadata)?;
    if release.draft || release.prerelease || !version.pre.is_empty() || version <= *current_version
    {
        return Ok(None);
    }

    let mut assets = Vec::new();
    for kind in [InstallerKind::Msi, InstallerKind::Nsis] {
        let expected_name = installer_name(&version, kind);
        if let Some(asset) = release
            .assets
            .iter()
            .find(|asset| asset.name == expected_name)
        {
            let download_url = require_https_url(&asset.browser_download_url, "安装包下载地址")
                .map_err(CandidateError::InvalidMetadata)?;
            let sha256 = parse_sha256(asset.sha256.as_deref().or(asset.digest.as_deref()))
                .map_err(CandidateError::InvalidMetadata)?;
            assets.push(InstallerAsset {
                kind,
                name: expected_name,
                download_url,
                sha256,
            });
        }
    }
    if assets.is_empty() {
        return Err(CandidateError::MissingInstallers(version));
    }

    let mut checksum_assets = release
        .assets
        .iter()
        .filter(|asset| asset.name == CHECKSUM_ASSET_NAME);
    let checksum_url = checksum_assets
        .next()
        .map(|asset| require_https_url(&asset.browser_download_url, "SHA-256 清单下载地址"))
        .transpose()
        .map_err(CandidateError::InvalidMetadata)?;
    if checksum_assets.next().is_some() {
        return Err(CandidateError::InvalidMetadata(
            "发行信息包含重复的 SHA-256 清单".to_owned(),
        ));
    }

    let release_url = require_https_url(&release.html_url, "发行页面地址")
        .map_err(CandidateError::InvalidMetadata)?;
    let notice = release.body.and_then(|body| {
        let body = body.trim();
        (!body.is_empty()).then(|| body.to_owned())
    });
    Ok(Some(AvailableUpdate {
        version,
        release_url,
        source,
        notice,
        assets,
        checksum_url,
    }))
}

fn parse_version(release: &ReleaseMetadata) -> Result<Version, String> {
    let tag = release
        .tag_name
        .strip_prefix('v')
        .or_else(|| release.tag_name.strip_prefix('V'))
        .unwrap_or(&release.tag_name);
    Version::parse(tag).map_err(|error| format!("发行版本号 {:?} 无效：{error}", release.tag_name))
}

fn installer_name(version: &Version, kind: InstallerKind) -> String {
    match kind {
        InstallerKind::Msi => format!("CookLens_{version}_x64.msi"),
        InstallerKind::Nsis => format!("CookLens_{version}_x64-setup.exe"),
    }
}

fn require_https_url(value: &str, description: &str) -> Result<String, String> {
    let url = Url::parse(value).map_err(|error| format!("{description}无效：{error}"))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(format!("{description}必须使用 HTTPS"));
    }
    Ok(value.to_owned())
}

fn parse_sha256(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.strip_prefix("sha256:").unwrap_or(value);
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("安装包 SHA-256 信息无效".to_owned());
    }
    Ok(Some(value.to_ascii_lowercase()))
}

struct LimitedBuffer {
    bytes: Vec<u8>,
}

impl Write for LimitedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > MAX_CHECKSUM_MANIFEST_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHA-256 清单超过大小限制",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn parse_checksum_manifest(bytes: &[u8], asset_name: &str) -> Result<String, UpdateDownloadError> {
    let manifest = std::str::from_utf8(bytes).map_err(|error| {
        UpdateDownloadError::InvalidChecksum(format!("SHA-256 清单编码无效：{error}"))
    })?;
    let mut matching_hash = None;
    for line in manifest
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else {
            continue;
        };
        let Some(name) = fields.next() else {
            continue;
        };
        if fields.next().is_some() || name.trim_start_matches('*') != asset_name {
            continue;
        }
        let hash = parse_sha256(Some(hash))
            .map_err(UpdateDownloadError::InvalidChecksum)?
            .expect("a provided checksum must parse");
        if matching_hash.replace(hash).is_some() {
            return Err(UpdateDownloadError::InvalidChecksum(format!(
                "SHA-256 清单中 {asset_name} 存在重复记录"
            )));
        }
    }
    matching_hash.ok_or_else(|| {
        UpdateDownloadError::MissingChecksum(format!("SHA-256 清单中没有 {asset_name} 的校验值"))
    })
}

fn expected_sha256(
    provider: &dyn ReleaseProvider,
    update: &AvailableUpdate,
    asset: &InstallerAsset,
    cancelled: &AtomicBool,
) -> Result<String, UpdateDownloadError> {
    let Some(checksum_url) = &update.checksum_url else {
        return asset.sha256.clone().ok_or_else(|| {
            UpdateDownloadError::MissingChecksum(format!(
                "发行信息缺少 {} 的 SHA-256 校验值",
                asset.name
            ))
        });
    };

    let mut manifest = LimitedBuffer { bytes: Vec::new() };
    let mut ignore_progress = |_: u64, _: Option<u64>| {};
    match provider.download(checksum_url, &mut manifest, cancelled, &mut ignore_progress) {
        Ok(()) => {
            let manifest_hash = parse_checksum_manifest(&manifest.bytes, &asset.name)?;
            if asset
                .sha256
                .as_ref()
                .is_some_and(|api_hash| api_hash != &manifest_hash)
            {
                return Err(UpdateDownloadError::InvalidChecksum(format!(
                    "{} 的 API 摘要与 SHA-256 清单不一致",
                    asset.name
                )));
            }
            Ok(manifest_hash)
        }
        Err(DownloadTransportError::Network(_)) if asset.sha256.is_some() => {
            Ok(asset.sha256.clone().expect("checked above"))
        }
        Err(error) => Err(map_transport_error(error)),
    }
}

fn map_transport_error(error: DownloadTransportError) -> UpdateDownloadError {
    match error {
        DownloadTransportError::Network(message) => UpdateDownloadError::Transfer(message),
        DownloadTransportError::Cancelled => UpdateDownloadError::Cancelled,
        DownloadTransportError::File(message) => UpdateDownloadError::File(message),
    }
}

fn download_verified(
    provider: &dyn ReleaseProvider,
    update: &AvailableUpdate,
    asset: &InstallerAsset,
    expected_sha256: &str,
    cancelled: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<VerifiedInstaller, UpdateDownloadError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(UpdateDownloadError::Cancelled);
    }
    let suffix = match asset.kind {
        InstallerKind::Msi => ".msi",
        InstallerKind::Nsis => "-setup.exe",
    };
    let mut file = TempFileBuilder::new()
        .prefix("CookLens-update-")
        .suffix(suffix)
        .tempfile()
        .map_err(|error| UpdateDownloadError::File(format!("无法创建更新临时文件：{error}")))?;
    let source = provider.source();
    let mut report_progress = |received_bytes, total_bytes| {
        on_progress(DownloadProgress {
            source,
            received_bytes,
            total_bytes,
        });
    };
    provider
        .download(
            &asset.download_url,
            file.as_file_mut(),
            cancelled,
            &mut report_progress,
        )
        .map_err(map_transport_error)?;
    if cancelled.load(Ordering::Acquire) {
        return Err(UpdateDownloadError::Cancelled);
    }
    file.as_file_mut()
        .flush()
        .and_then(|()| file.as_file().sync_all())
        .map_err(|error| UpdateDownloadError::File(format!("无法保存更新安装包：{error}")))?;

    let actual_hash = sha256_file(file.path())
        .map_err(|error| UpdateDownloadError::File(format!("无法读取更新安装包：{error}")))?;
    if actual_hash != expected_sha256 {
        return Err(UpdateDownloadError::InvalidChecksum(format!(
            "{} 的 SHA-256 校验失败",
            asset.name
        )));
    }
    if cancelled.load(Ordering::Acquire) {
        return Err(UpdateDownloadError::Cancelled);
    }
    Ok(VerifiedInstaller {
        file,
        version: update.version.clone(),
        source,
        kind: asset.kind,
    })
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn download_update(
    update: &AvailableUpdate,
    kind: InstallerKind,
    cancelled: &AtomicBool,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<VerifiedInstaller, UpdateDownloadError> {
    let checker =
        default_checker().map_err(|error| UpdateDownloadError::Transfer(error.to_string()))?;
    download_with_checker(&checker, update, kind, cancelled, &mut on_progress)
}

fn download_with_checker(
    checker: &UpdateChecker,
    update: &AvailableUpdate,
    kind: InstallerKind,
    cancelled: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<VerifiedInstaller, UpdateDownloadError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(UpdateDownloadError::Cancelled);
    }
    let asset = update
        .assets
        .iter()
        .find(|asset| asset.kind == kind)
        .ok_or(UpdateDownloadError::MissingAsset(kind))?;
    let provider = checker.github.as_ref();
    let expected_hash = expected_sha256(provider, update, asset, cancelled)?;
    download_verified(
        provider,
        update,
        asset,
        &expected_hash,
        cancelled,
        on_progress,
    )
}

fn configured_github_repository() -> Option<(String, String)> {
    option_env!("COOKLENS_GITHUB_REPOSITORY").and_then(parse_repository)
}

fn parse_repository(repository: &str) -> Option<(String, String)> {
    let mut parts = repository.trim().split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() || !is_repository_component(owner) || !is_repository_component(repo) {
        return None;
    }
    Some((owner.to_owned(), repo.to_owned()))
}

pub fn release_page_url() -> Option<String> {
    configured_github_repository()
        .map(|(owner, repo)| format!("https://github.com/{owner}/{repo}/releases"))
}

fn is_repository_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn default_checker() -> Result<UpdateChecker, UpdateCheckError> {
    let (owner, repo) = configured_github_repository().ok_or_else(|| {
        UpdateCheckError::SourceUnavailable(format!(
            "GitHub 更新仓库未配置或格式无效（{GITHUB_REPOSITORY_ENV}，应为 owner/repo）"
        ))
    })?;
    let github_endpoint = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let github = HttpReleaseProvider::new(UpdateSource::GitHub, github_endpoint)
        .map_err(|error| UpdateCheckError::SourceUnavailable(format!("{error:?}")))?;
    Ok(UpdateChecker {
        github: Arc::new(github),
    })
}

pub fn check_for_update() -> Result<Option<AvailableUpdate>, UpdateCheckError> {
    let current_version = Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("CookLens package version must be valid semantic versioning");
    default_checker()?.check(&current_version)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Mutex,
        },
    };

    use super::*;

    struct MockProvider {
        source: UpdateSource,
        response: Result<ReleaseMetadata, ProviderError>,
        calls: AtomicUsize,
        downloads: Mutex<HashMap<String, MockDownload>>,
        download_calls: AtomicUsize,
    }

    #[derive(Clone)]
    enum MockDownload {
        Bytes(Vec<u8>),
        PartialThenFail(Vec<u8>),
    }

    impl MockProvider {
        fn release(source: UpdateSource, response: Result<ReleaseMetadata, ProviderError>) -> Self {
            Self {
                source,
                response,
                calls: AtomicUsize::new(0),
                downloads: Mutex::new(HashMap::new()),
                download_calls: AtomicUsize::new(0),
            }
        }

        fn add_download(&self, url: &str, bytes: Vec<u8>) {
            self.downloads
                .lock()
                .unwrap()
                .insert(url.to_owned(), MockDownload::Bytes(bytes));
        }

        fn add_partial_failure(&self, url: &str, bytes: Vec<u8>) {
            self.downloads
                .lock()
                .unwrap()
                .insert(url.to_owned(), MockDownload::PartialThenFail(bytes));
        }
    }

    impl ReleaseProvider for MockProvider {
        fn source(&self) -> UpdateSource {
            self.source
        }

        fn fetch_latest(&self) -> Result<ReleaseMetadata, ProviderError> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.response.clone()
        }

        fn download(
            &self,
            url: &str,
            output: &mut dyn Write,
            cancelled: &AtomicBool,
            on_progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<(), DownloadTransportError> {
            self.download_calls.fetch_add(1, Ordering::Relaxed);
            if cancelled.load(Ordering::Acquire) {
                return Err(DownloadTransportError::Cancelled);
            }
            let download = self
                .downloads
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .ok_or_else(|| DownloadTransportError::Network("missing mock asset".to_owned()))?;
            match download {
                MockDownload::Bytes(bytes) => {
                    output
                        .write_all(&bytes)
                        .map_err(|error| DownloadTransportError::File(error.to_string()))?;
                    on_progress(bytes.len() as u64, Some(bytes.len() as u64));
                    Ok(())
                }
                MockDownload::PartialThenFail(bytes) => {
                    output
                        .write_all(&bytes)
                        .map_err(|error| DownloadTransportError::File(error.to_string()))?;
                    on_progress(bytes.len() as u64, None);
                    Err(DownloadTransportError::Network("interrupted".to_owned()))
                }
            }
        }
    }

    fn metadata(tag: &str, assets: &[(&str, &str)]) -> ReleaseMetadata {
        ReleaseMetadata {
            tag_name: tag.to_owned(),
            draft: false,
            prerelease: false,
            html_url: "https://example.test/releases/v0.2.0".to_owned(),
            body: None,
            assets: assets
                .iter()
                .map(|(name, url)| ReleaseAssetMetadata {
                    name: (*name).to_owned(),
                    browser_download_url: (*url).to_owned(),
                    digest: None,
                    sha256: None,
                })
                .collect(),
        }
    }

    fn installer_release(
        tag: &str,
        kind: InstallerKind,
        url: &str,
        payload: &[u8],
    ) -> ReleaseMetadata {
        let version = Version::parse(tag.trim_start_matches('v')).unwrap();
        let name = installer_name(&version, kind);
        let mut release = metadata(tag, &[(name.as_str(), url)]);
        release.assets[0].digest = Some(format!("sha256:{:x}", Sha256::digest(payload)));
        release
    }

    fn checker(github: Arc<MockProvider>) -> UpdateChecker {
        UpdateChecker { github }
    }

    fn current_version() -> Version {
        Version::parse("0.1.0").unwrap()
    }

    #[test]
    fn github_release_is_selected_when_available() {
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(metadata(
                "v0.2.0",
                &[(
                    "CookLens_0.2.0_x64.msi",
                    "https://github.com/download/app.msi",
                )],
            )),
        ));
        let update = checker(github).check(&current_version()).unwrap().unwrap();

        assert_eq!(update.source, UpdateSource::GitHub);
        assert_eq!(update.version, Version::parse("0.2.0").unwrap());
    }

    #[test]
    fn release_body_is_preserved_as_an_optional_notice() {
        let mut release = metadata(
            "v0.2.0",
            &[("CookLens_0.2.0_x64.msi", "https://example.test/app.msi")],
        );
        release.body = Some("  修复识别稳定性。\n新增更新窗口。  ".to_owned());

        let update = make_update(release, UpdateSource::GitHub, &current_version())
            .unwrap()
            .unwrap();

        assert_eq!(
            update.notice.as_deref(),
            Some("修复识别稳定性。\n新增更新窗口。")
        );
    }

    #[test]
    fn empty_release_body_is_omitted() {
        let mut release = metadata(
            "v0.2.0",
            &[("CookLens_0.2.0_x64.msi", "https://example.test/app.msi")],
        );
        release.body = Some("  \n ".to_owned());

        let update = make_update(release, UpdateSource::GitHub, &current_version())
            .unwrap()
            .unwrap();

        assert_eq!(update.notice, None);
    }

    #[test]
    fn same_or_prerelease_versions_do_not_trigger_an_update() {
        for (tag, prerelease) in [
            ("v0.1.0", false),
            ("v0.0.9", false),
            ("v0.2.0-beta.1", true),
        ] {
            let mut release = metadata(tag, &[]);
            release.prerelease = prerelease;
            let github = Arc::new(MockProvider::release(UpdateSource::GitHub, Ok(release)));

            assert!(checker(github).check(&current_version()).unwrap().is_none());
        }
    }

    #[test]
    fn invalid_version_metadata_is_rejected() {
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(metadata("not-a-version", &[])),
        ));

        assert!(matches!(
            checker(github).check(&current_version()),
            Err(UpdateCheckError::InvalidMetadata(_))
        ));
    }

    #[test]
    fn github_release_without_installers_is_rejected() {
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(metadata("v0.2.0", &[])),
        ));

        assert!(matches!(
            checker(github).check(&current_version()),
            Err(UpdateCheckError::InvalidMetadata(message))
                if message.contains("缺少匹配的 Windows x64 安装资产")
        ));
    }

    #[test]
    fn release_metadata_parses_github_digest_and_rejects_non_https_asset_urls() {
        let json = r#"{
            "tag_name":"v0.2.0",
            "html_url":"https://github.com/Youyu-dev/PP-CookLens/releases/tag/v0.2.0",
            "assets":[{
                "name":"CookLens_0.2.0_x64.msi",
                "browser_download_url":"https://github.com/download/app.msi",
                "digest":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            }]
        }"#;
        let release: ReleaseMetadata = serde_json::from_str(json).unwrap();
        let update = make_update(release, UpdateSource::GitHub, &current_version())
            .unwrap()
            .unwrap();

        assert_eq!(
            update.assets[0].sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );

        let insecure = metadata(
            "v0.2.0",
            &[("CookLens_0.2.0_x64.msi", "http://example.test/app.msi")],
        );
        assert!(matches!(
            make_update(insecure, UpdateSource::GitHub, &current_version()),
            Err(CandidateError::InvalidMetadata(_))
        ));
    }

    #[test]
    fn unavailable_sources_fail_without_affecting_the_caller() {
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Err(ProviderError::Unavailable("offline".to_owned())),
        ));
        assert!(matches!(
            checker(github).check(&current_version()),
            Err(UpdateCheckError::SourceUnavailable(_))
        ));
    }

    #[test]
    fn interrupted_github_download_fails_for_each_installer_type() {
        for kind in [InstallerKind::Msi, InstallerKind::Nsis] {
            let payload = b"valid installer payload";
            let url = format!(
                "https://github.com/download/{}",
                installer_name(&Version::parse("0.2.0").unwrap(), kind)
            );
            let github = Arc::new(MockProvider::release(
                UpdateSource::GitHub,
                Ok(installer_release("v0.2.0", kind, &url, payload)),
            ));
            github.add_partial_failure(&url, b"partial".to_vec());
            let checker = checker(github.clone());
            let update = checker.check(&current_version()).unwrap().unwrap();

            assert!(matches!(
                download_with_checker(
                    &checker,
                    &update,
                    kind,
                    &AtomicBool::new(false),
                    &mut |_| {},
                ),
                Err(UpdateDownloadError::Transfer(_))
            ));
            assert_eq!(github.download_calls.load(Ordering::Relaxed), 1);
        }
    }

    #[test]
    fn checksum_failure_rejects_the_installer() {
        let payload = b"expected installer";
        let github_url = "https://github.com/download/app.msi";
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(installer_release(
                "v0.2.0",
                InstallerKind::Msi,
                github_url,
                payload,
            )),
        ));
        github.add_download(github_url, b"tampered installer".to_vec());
        let checker = checker(github);
        let update = checker.check(&current_version()).unwrap().unwrap();

        assert!(matches!(
            download_with_checker(
                &checker,
                &update,
                InstallerKind::Msi,
                &AtomicBool::new(false),
                &mut |_| {},
            ),
            Err(UpdateDownloadError::InvalidChecksum(_))
        ));
    }

    #[test]
    fn unsigned_installer_is_accepted_when_checksum_matches() {
        let payload = b"unsigned installer bytes";
        let url = "https://github.com/download/app.msi";
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(installer_release(
                "v0.2.0",
                InstallerKind::Msi,
                url,
                payload,
            )),
        ));
        github.add_download(url, payload.to_vec());
        let checker = checker(github);
        let update = checker.check(&current_version()).unwrap().unwrap();

        let installer = download_with_checker(
            &checker,
            &update,
            InstallerKind::Msi,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(installer.source, UpdateSource::GitHub);
        assert_eq!(std::fs::read(installer.path()).unwrap(), payload);
    }

    #[test]
    fn cancellation_during_download_is_reported() {
        let payload = b"installer bytes";
        let url = "https://github.com/download/app.msi";
        let github = Arc::new(MockProvider::release(
            UpdateSource::GitHub,
            Ok(installer_release(
                "v0.2.0",
                InstallerKind::Msi,
                url,
                payload,
            )),
        ));
        github.add_download(url, payload.to_vec());
        let checker = checker(github);
        let update = checker.check(&current_version()).unwrap().unwrap();
        let cancelled = AtomicBool::new(false);

        assert!(matches!(
            download_with_checker(
                &checker,
                &update,
                InstallerKind::Msi,
                &cancelled,
                &mut |_| cancelled.store(true, Ordering::Release),
            ),
            Err(UpdateDownloadError::Cancelled)
        ));
    }

    #[test]
    fn checksum_manifest_requires_a_unique_valid_matching_asset_entry() {
        let checksum = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let manifest = format!("{checksum}  CookLens_0.2.0_x64.msi\n");
        assert_eq!(
            parse_checksum_manifest(manifest.as_bytes(), "CookLens_0.2.0_x64.msi").unwrap(),
            checksum
        );
        assert!(matches!(
            parse_checksum_manifest(manifest.as_bytes(), "missing.msi"),
            Err(UpdateDownloadError::MissingChecksum(_))
        ));
        assert!(matches!(
            parse_checksum_manifest(
                format!("{checksum}  app.msi\n{checksum}  app.msi\n").as_bytes(),
                "app.msi"
            ),
            Err(UpdateDownloadError::InvalidChecksum(_))
        ));
    }

    #[test]
    fn installer_assets_use_cooklens_names() {
        let version = Version::parse("0.2.0").unwrap();
        assert_eq!(
            installer_name(&version, InstallerKind::Msi),
            "CookLens_0.2.0_x64.msi"
        );
        assert_eq!(
            installer_name(&version, InstallerKind::Nsis),
            "CookLens_0.2.0_x64-setup.exe"
        );
    }

    #[test]
    fn checksum_manifest_supplies_the_hash_when_release_assets_omit_it() {
        let payload = b"installer with manifest checksum";
        let checksum = format!("{:x}", Sha256::digest(payload));
        let installer_url = "https://github.com/download/app.msi";
        let checksum_url = "https://github.com/download/SHA256SUMS.txt";
        let version = Version::parse("0.2.0").unwrap();
        let installer_name = installer_name(&version, InstallerKind::Msi);
        let release = metadata(
            "v0.2.0",
            &[
                (installer_name.as_str(), installer_url),
                (CHECKSUM_ASSET_NAME, checksum_url),
            ],
        );
        let github = Arc::new(MockProvider::release(UpdateSource::GitHub, Ok(release)));
        github.add_download(
            checksum_url,
            format!("{checksum}  {installer_name}\n").into_bytes(),
        );
        github.add_download(installer_url, payload.to_vec());
        let checker = checker(github);
        let update = checker.check(&current_version()).unwrap().unwrap();

        let installer = download_with_checker(
            &checker,
            &update,
            InstallerKind::Msi,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(std::fs::read(installer.path()).unwrap(), payload);
    }

    #[test]
    fn repository_coordinates_require_one_valid_owner_and_repository() {
        assert_eq!(
            parse_repository("CookLens/PP-CookLens"),
            Some(("CookLens".to_owned(), "PP-CookLens".to_owned()))
        );
        assert!(parse_repository("owner/repo/extra").is_none());
        assert!(parse_repository("../repo").is_none());
        assert!(parse_repository("owner/").is_none());
    }
}
