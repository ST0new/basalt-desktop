use crate::config;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RELEASES_URL: &str = "https://api.github.com/repos/jesdga95/basalt/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/jesdga95/basalt/releases";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);
const UV_TIMEOUT: Duration = Duration::from_secs(900);
const DISTRIBUTION_ENTRIES: &[&str] = &[
    "LICENSE",
    "README.md",
    "THIRD_PARTY_LICENSES",
    "bin",
    "data",
    "docs",
    "pyproject.toml",
    "serve",
    "tools",
    "uv.lock",
];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseCheck {
    pub current_version: String,
    pub latest_version: String,
    pub latest_tag: String,
    pub available: bool,
    pub asset_name: String,
    pub asset_size: u64,
    pub asset_sha256: String,
    pub asset_url: String,
    pub release_url: String,
    pub published_at: Option<String>,
}

/// The part of the update state that is safe to send to the WebView.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub current_version: Option<String>,
    pub latest_version: Option<String>,
    pub latest_tag: Option<String>,
    pub available: bool,
    pub asset_name: Option<String>,
    pub asset_size_bytes: Option<u64>,
    pub published_at: Option<String>,
    pub release_url: Option<String>,
    /// idle / checking / available / up_to_date / downloading / verifying /
    /// extracting / installing / dependencies / finalizing / cleaning / done / error
    pub phase: String,
    pub progress_percent: Option<f64>,
    pub message: String,
    pub error: Option<String>,
}

impl Default for UpdateView {
    fn default() -> Self {
        Self {
            current_version: None,
            latest_version: None,
            latest_tag: None,
            available: false,
            asset_name: None,
            asset_size_bytes: None,
            published_at: None,
            release_url: None,
            phase: "idle".to_string(),
            progress_percent: None,
            message:
                "点击“检查更新”读取当前版本并查询官方最新 Release。更新前需要先停止 Basalt 服务。"
                    .to_string(),
            error: None,
        }
    }
}

impl UpdateView {
    pub fn from_check(check: &ReleaseCheck) -> Self {
        let message = if check.available {
            format!(
                "发现新版本 v{}，当前版本 v{}。",
                check.latest_version, check.current_version
            )
        } else {
            format!("当前已是最新版本 v{}。", check.current_version)
        };
        Self {
            current_version: Some(check.current_version.clone()),
            latest_version: Some(check.latest_version.clone()),
            latest_tag: Some(check.latest_tag.clone()),
            available: check.available,
            asset_name: Some(check.asset_name.clone()),
            asset_size_bytes: Some(check.asset_size),
            published_at: check.published_at.clone(),
            release_url: Some(check.release_url.clone()),
            phase: if check.available {
                "available".to_string()
            } else {
                "up_to_date".to_string()
            },
            progress_percent: None,
            message,
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum UpdateProgress {
    Downloading { downloaded: u64, total: u64 },
    Verifying,
    Extracting,
    Installing,
    SyncingDependencies,
    VerifyingVersion,
    CleaningUp,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Debug)]
struct FetchedRelease {
    latest_version: String,
    latest_tag: String,
    asset_name: String,
    asset_size: u64,
    asset_sha256: String,
    asset_url: String,
    release_url: String,
    published_at: Option<String>,
}

/// Check the official Basalt release and compare it with the installed engine.
pub fn check_for_update(root: &Path, proxy: &str) -> Result<ReleaseCheck, String> {
    let current_version = read_local_version(root)?;
    let fetched = fetch_latest_release(proxy)?;
    let available = is_newer_version(&fetched.latest_version, &current_version)?;
    Ok(ReleaseCheck {
        current_version,
        latest_version: fetched.latest_version,
        latest_tag: fetched.latest_tag,
        available,
        asset_name: fetched.asset_name,
        asset_size: fetched.asset_size,
        asset_sha256: fetched.asset_sha256,
        asset_url: fetched.asset_url,
        release_url: fetched.release_url,
        published_at: fetched.published_at,
    })
}

/// Download, verify and install a release, keeping the local `models` directory untouched.
pub fn install_update(
    root: &Path,
    check: &ReleaseCheck,
    proxy: &str,
    progress: &mut dyn FnMut(UpdateProgress),
) -> Result<(), String> {
    if !check.available {
        return Err("当前已经是最新版本，无需更新。".to_string());
    }
    if !is_install_payload(root) {
        return Err(
            "当前 Basalt 目录结构不完整（缺少 bin\\basalt.exe、serve\\server.py、pyproject.toml 或 uv.lock）。"
                .to_string(),
        );
    }

    let updates = updates_work_dir()?;
    let archive = ensure_archive(check, &updates, proxy, progress)?;

    progress(UpdateProgress::Extracting);
    let work = install_work_dir(root, &check.latest_version);
    let new_dir = work.join("new");
    if let Err(error) = fs::create_dir_all(&new_dir) {
        let _ = cleanup_work(root, &work);
        return Err(format!("无法在 Basalt 目录写入更新临时文件：{error}"));
    }
    if let Err(error) = extract_archive(&archive, &new_dir) {
        let _ = cleanup_work(root, &work);
        return Err(error);
    }
    let Some(payload_root) = locate_payload(&new_dir) else {
        let _ = cleanup_work(root, &work);
        return Err(
            "更新包结构不符合预期：未找到 bin\\basalt.exe、serve\\server.py、pyproject.toml 与 uv.lock。"
                .to_string(),
        );
    };

    let mut old_moved = Vec::new();
    let mut new_moved = Vec::new();
    progress(UpdateProgress::Installing);
    if let Err(error) = swap_payload(root, &payload_root, &work, &mut old_moved, &mut new_moved) {
        return Err(rollback_or_report(
            root,
            &work,
            &old_moved,
            &new_moved,
            format!("安装更新失败：{error}"),
        ));
    }

    if let Err(error) = backup_venv(root, &work, &mut old_moved) {
        return Err(rollback_or_report(
            root, &work, &old_moved, &new_moved, error,
        ));
    }

    progress(UpdateProgress::SyncingDependencies);
    if let Err(error) = run_uv_sync(root, &work, &updates, proxy) {
        return Err(rollback_or_report(
            root, &work, &old_moved, &new_moved, error,
        ));
    }

    progress(UpdateProgress::VerifyingVersion);
    match read_local_version(root) {
        Ok(actual) if version_equivalent(&actual, &check.latest_version) => {}
        Ok(actual) => {
            let reason = format!(
                "新版本核验失败：期望 v{}，实际 v{}。",
                check.latest_version, actual
            );
            return Err(rollback_or_report(
                root, &work, &old_moved, &new_moved, reason,
            ));
        }
        Err(error) => {
            return Err(rollback_or_report(
                root,
                &work,
                &old_moved,
                &new_moved,
                format!("无法读取更新后的 Basalt 版本：{error}"),
            ));
        }
    }

    progress(UpdateProgress::CleaningUp);
    let _ = cleanup_work(root, &work);
    Ok(())
}

fn rollback_or_report(
    root: &Path,
    work: &Path,
    old_moved: &[String],
    new_moved: &[String],
    reason: String,
) -> String {
    match rollback_swapped(root, work, old_moved, new_moved) {
        Ok(()) => {
            let _ = cleanup_work(root, work);
            format!("更新失败，已自动回滚到原版本：{reason}")
        }
        Err(rollback_error) => format!(
            "更新失败：{reason}；自动回滚也失败：{rollback_error}。旧文件保留在 {}",
            work.display()
        ),
    }
}

fn fetch_latest_release(proxy: &str) -> Result<FetchedRelease, String> {
    let mut command = Command::new("curl.exe");
    command.args([
        "--location",
        "--fail-with-body",
        "--silent",
        "--show-error",
        "--max-time",
        "40",
        "--header",
        "User-Agent: basalt-desktop-updater",
        "--header",
        "Accept: application/vnd.github+json",
        RELEASES_URL,
    ]);
    add_curl_proxy(&mut command, proxy);
    let output = command
        .output()
        .map_err(|error| format!("无法运行 curl.exe 查询更新：{error}"))?;
    let body = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let detail = if body.trim().is_empty() {
            String::from_utf8_lossy(&output.stderr).trim().to_string()
        } else {
            body.trim().chars().take(600).collect()
        };
        return Err(format!("查询 GitHub 官方 Release 失败：{detail}"));
    }
    parse_release_json(&body)
}

fn parse_release_json(text: &str) -> Result<FetchedRelease, String> {
    let release: GithubRelease = serde_json::from_str(text)
        .map_err(|error| format!("无法解析 GitHub Release 响应：{error}"))?;
    let latest_tag = release.tag_name.trim().to_string();
    if latest_tag.is_empty() {
        return Err("GitHub Release 缺少 tag_name。".to_string());
    }
    let latest_version = latest_tag
        .strip_prefix('v')
        .or_else(|| latest_tag.strip_prefix('V'))
        .unwrap_or(&latest_tag)
        .split('-')
        .next()
        .unwrap_or("")
        .to_string();
    if version_components(&latest_version).is_none() {
        return Err(format!("无法识别发行标签：{latest_tag}"));
    }
    let asset = release
        .assets
        .iter()
        .find(|asset| {
            let name = asset.name.to_ascii_lowercase();
            name.contains("windows-x64") && name.ends_with(".zip")
        })
        .ok_or_else(|| "官方发布中没有找到 Windows x64 更新包。".to_string())?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| is_sha256(value))
        .ok_or_else(|| {
            "官方 Windows x64 资产缺少可用的 SHA-256 摘要，无法安全更新。".to_string()
        })?;
    if asset.size == 0 {
        return Err("官方 Windows x64 更新包大小为 0。".to_string());
    }
    let release_url = if release.html_url.trim().is_empty() {
        format!("{RELEASES_PAGE}/tag/{latest_tag}")
    } else {
        release.html_url.trim().to_string()
    };
    Ok(FetchedRelease {
        latest_version,
        latest_tag,
        asset_name: asset.name.clone(),
        asset_size: asset.size,
        asset_sha256: sha256,
        asset_url: asset.browser_download_url.clone(),
        release_url,
        published_at: release.published_at,
    })
}

fn ensure_archive(
    check: &ReleaseCheck,
    updates: &Path,
    proxy: &str,
    progress: &mut dyn FnMut(UpdateProgress),
) -> Result<PathBuf, String> {
    let directory = updates.join(&check.latest_tag);
    fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建更新缓存目录 {}：{error}", directory.display()))?;
    let archive = directory.join(&check.asset_name);
    if archive.is_file() {
        if let Ok(metadata) = fs::metadata(&archive) {
            if metadata.len() == check.asset_size {
                progress(UpdateProgress::Verifying);
                if sha256_file(&archive)
                    .is_ok_and(|value| value.eq_ignore_ascii_case(&check.asset_sha256))
                {
                    return Ok(archive);
                }
            }
        }
        let _ = fs::remove_file(&archive);
    }

    let part = directory.join(format!("{}.part", check.asset_name));
    if part.exists() {
        let _ = fs::remove_file(&part);
    }
    let error_log = directory.join("curl-download.log");
    let error_file = File::create(&error_log)
        .map_err(|error| format!("无法创建下载日志 {}：{error}", error_log.display()))?;
    let mut command = Command::new("curl.exe");
    command
        .args([
            "--location",
            "--fail",
            "--silent",
            "--show-error",
            "--retry",
            "2",
            "--retry-delay",
            "2",
            "--connect-timeout",
            "20",
            "--max-time",
            "1800",
            "--speed-limit",
            "10240",
            "--speed-time",
            "30",
            "--output",
        ])
        .arg(&part)
        .arg(&check.asset_url);
    add_curl_proxy(&mut command, proxy);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(error_file))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("无法启动 curl.exe 下载更新包：{error}"))?;
    progress(UpdateProgress::Downloading {
        downloaded: 0,
        total: check.asset_size,
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let detail = tail_file(&error_log, 800).unwrap_or_default();
                    let _ = fs::remove_file(&part);
                    return Err(if detail.is_empty() {
                        format!("下载更新包失败（curl 退出码 {:?}）。", status.code())
                    } else {
                        format!("下载更新包失败：{detail}")
                    });
                }
                break;
            }
            Ok(None) => {
                if let Ok(metadata) = fs::metadata(&part) {
                    progress(UpdateProgress::Downloading {
                        downloaded: metadata.len().min(check.asset_size),
                        total: check.asset_size,
                    });
                }
                if started.elapsed() >= DOWNLOAD_TIMEOUT {
                    let _ = crate::process::kill_process_tree(child.id());
                    let _ = child.wait();
                    let _ = fs::remove_file(&part);
                    return Err("下载更新包超时（30 分钟）。".to_string());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&part);
                return Err(format!("等待下载进程失败：{error}"));
            }
        }
    }

    let metadata = fs::metadata(&part).map_err(|error| format!("无法读取下载的更新包：{error}"))?;
    if metadata.len() != check.asset_size {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "下载的更新包大小不匹配：期望 {} 字节，实际 {} 字节。",
            check.asset_size,
            metadata.len()
        ));
    }
    progress(UpdateProgress::Verifying);
    let actual = sha256_file(&part)?;
    if !actual.eq_ignore_ascii_case(&check.asset_sha256) {
        let _ = fs::remove_file(&part);
        return Err("更新包校验失败（SHA-256 不匹配）。".to_string());
    }
    if archive.exists() {
        let _ = fs::remove_file(&archive);
    }
    fs::rename(&part, &archive).map_err(|error| format!("无法保存已校验的更新包：{error}"))?;
    Ok(archive)
}

fn add_curl_proxy(command: &mut Command, proxy: &str) {
    let proxy = proxy.trim();
    if !proxy.is_empty() {
        command.arg("--proxy").arg(proxy);
    }
}

fn updates_work_dir() -> Result<PathBuf, String> {
    let candidates = [config::updates_dir(), config::exe_dir().join("updates")];
    let mut failures = Vec::new();
    for directory in candidates {
        if let Err(error) = fs::create_dir_all(&directory) {
            failures.push(format!("{}：{error}", directory.display()));
            continue;
        }
        let probe = directory.join(format!(".write-probe-{}", std::process::id()));
        match File::create(&probe) {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                return Ok(directory);
            }
            Err(error) => failures.push(format!("{}：{error}", directory.display())),
        }
    }
    Err(format!("无法创建或写入更新目录：\n{}", failures.join("\n")))
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("无法打开 {}：{error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut output = String::with_capacity(64);
    for byte in digest {
        let _ = write!(output, "{byte:02x}");
    }
    Ok(output)
}

fn extract_archive(archive: &Path, destination: &Path) -> Result<(), String> {
    let output = Command::new("tar.exe")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(destination)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法运行 tar.exe 解压更新包：{error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "解压更新包失败：{}",
            detail.trim().chars().take(600).collect::<String>()
        ));
    }
    Ok(())
}

fn locate_payload(new_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(new_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && is_install_payload(&path) {
            return Some(path);
        }
    }
    if is_install_payload(new_dir) {
        Some(new_dir.to_path_buf())
    } else {
        None
    }
}

fn is_install_payload(root: &Path) -> bool {
    root.join("bin").join("basalt.exe").is_file()
        && root.join("serve").join("server.py").is_file()
        && root.join("pyproject.toml").is_file()
        && root.join("uv.lock").is_file()
}

fn install_work_dir(root: &Path, version: &str) -> PathBuf {
    let safe_version: String = version
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    root.join(format!(
        ".basalt-update-work-{safe_version}-{}-{stamp}",
        std::process::id()
    ))
}

fn archive_entry_names(archive_root: &Path) -> Result<Vec<String>, String> {
    let entries =
        fs::read_dir(archive_root).map_err(|error| format!("无法读取更新包内容：{error}"))?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("models") || name.eq_ignore_ascii_case(".venv") {
            continue;
        }
        names.push(name);
    }
    Ok(names)
}

/// Official release archives do not include the CUDA cuBLAS DLLs. They are
/// installed beside the executable, so replacing `bin` as a whole would remove
/// them on every update. Keep user-installed DLLs that the new archive lacks;
/// when the archive ships a file with the same name, the new file wins.
fn preserve_bin_dlls(root: &Path, backup: &Path) -> io::Result<()> {
    let old_bin = backup.join("bin");
    let new_bin = root.join("bin");
    if !old_bin.is_dir() || !new_bin.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&old_bin)? {
        let entry = entry?;
        let source = entry.path();
        let is_dll = source
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"));
        if !entry.file_type()?.is_file() || !is_dll {
            continue;
        }
        let target = new_bin.join(entry.file_name());
        if !target.exists() {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

fn swap_payload(
    root: &Path,
    archive_root: &Path,
    work: &Path,
    old_moved: &mut Vec<String>,
    new_moved: &mut Vec<String>,
) -> Result<(), String> {
    let backup = work.join("old");
    fs::create_dir_all(&backup).map_err(|error| format!("无法创建旧文件备份目录：{error}"))?;
    let new_names = archive_entry_names(archive_root)?;
    if new_names.is_empty() {
        return Err("更新包中没有可安装的文件。".to_string());
    }
    let mut old_names: BTreeSet<String> = DISTRIBUTION_ENTRIES
        .iter()
        .map(|name| name.to_string())
        .collect();
    for name in &new_names {
        old_names.insert(name.clone());
    }

    for name in &old_names {
        if name.eq_ignore_ascii_case("models") || name.eq_ignore_ascii_case(".venv") {
            continue;
        }
        let target = root.join(name);
        if target.exists() {
            fs::rename(&target, backup.join(name))
                .map_err(|error| format!("无法备份旧文件 {}：{error}", target.display()))?;
            old_moved.push(name.clone());
        }
    }
    for name in &new_names {
        let source = archive_root.join(name);
        let target = root.join(name);
        fs::rename(&source, &target)
            .map_err(|error| format!("无法安装新文件 {}：{error}", target.display()))?;
        new_moved.push(name.clone());
    }
    if let Err(error) = preserve_bin_dlls(root, &backup) {
        return Err(format!("无法保留旧 bin 中的 DLL：{error}"));
    }
    Ok(())
}

fn rollback_swapped(
    root: &Path,
    work: &Path,
    old_moved: &[String],
    new_moved: &[String],
) -> Result<(), String> {
    for name in new_moved {
        let target = root.join(name);
        if target.exists() {
            remove_path_safely(root, &target)
                .map_err(|error| format!("回滚时无法移除新文件 {}：{error}", target.display()))?;
        }
    }
    let backup = work.join("old");
    for name in old_moved {
        let source = backup.join(name);
        let target = root.join(name);
        if name == ".venv" && target.exists() {
            remove_path_safely(root, &target)
                .map_err(|error| format!("回滚时无法移除新的 Python 环境：{error}"))?;
        }
        if source.exists() {
            fs::rename(&source, &target)
                .map_err(|error| format!("回滚时无法恢复 {}：{error}", target.display()))?;
        }
    }
    Ok(())
}

fn remove_path_safely(root: &Path, target: &Path) -> io::Result<()> {
    if !target.exists() {
        return Ok(());
    }
    let root_real = fs::canonicalize(root)?;
    let parent = target.parent().unwrap_or(root);
    let parent_real = fs::canonicalize(parent)?;
    if parent_real != root_real {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "拒绝移除不在 Basalt 根目录下的路径",
        ));
    }
    let metadata = fs::symlink_metadata(target)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        fs::remove_file(target)
    } else {
        fs::remove_dir_all(target)
    }
}

fn cleanup_work(root: &Path, work: &Path) -> io::Result<()> {
    if !work.exists() {
        return Ok(());
    }
    let name = work
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if !name.starts_with(".basalt-update-work-") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "拒绝清理不是更新工作目录的路径",
        ));
    }
    let root_real = fs::canonicalize(root)?;
    let work_real = fs::canonicalize(work)?;
    if work_real.parent() != Some(root_real.as_path()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "拒绝清理 Basalt 根目录之外的路径",
        ));
    }
    fs::remove_dir_all(work_real)
}

fn backup_venv(root: &Path, work: &Path, old_moved: &mut Vec<String>) -> Result<(), String> {
    let venv = root.join(".venv");
    if venv.exists() {
        copy_dir_recursive(&venv, &work.join("old").join(".venv"))
            .map_err(|error| format!("无法备份旧的 Python 环境：{error}"))?;
    }
    old_moved.push(".venv".to_string());
    Ok(())
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = fs::metadata(source)?;
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_dir_recursive(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
    }
    Ok(())
}

fn run_uv_sync(root: &Path, work: &Path, updates: &Path, proxy: &str) -> Result<(), String> {
    let stdout_path = work.join("uv-stdout.log");
    let stderr_path = work.join("uv-stderr.log");
    let stdout =
        File::create(&stdout_path).map_err(|error| format!("无法创建 uv 输出日志：{error}"))?;
    let stderr =
        File::create(&stderr_path).map_err(|error| format!("无法创建 uv 错误日志：{error}"))?;
    let uv_cache = updates.join("uv-cache");
    let uv_python = updates.join("uv-python");
    let _ = fs::create_dir_all(&uv_cache);
    let mut command = Command::new("uv.exe");
    command
        .args(["sync", "--frozen", "--no-progress"])
        .current_dir(root)
        .env("UV_CACHE_DIR", &uv_cache)
        .env("UV_PYTHON_INSTALL_DIR", &uv_python);
    let proxy = proxy.trim();
    if !proxy.is_empty() {
        command
            .env("HTTPS_PROXY", proxy)
            .env("HTTP_PROXY", proxy)
            .env("ALL_PROXY", proxy);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| {
            format!("无法启动 uv.exe：{error}。请先安装 uv 并确认它在 PATH 中，再重试更新。")
        })?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= UV_TIMEOUT {
                    let _ = crate::process::kill_process_tree(child.id());
                    let _ = child.wait();
                    return Err("uv sync 超过 15 分钟，已终止。".to_string());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待 uv sync 失败：{error}"));
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    let detail = tail_file(&stderr_path, 1200)
        .or_else(|| tail_file(&stdout_path, 1200))
        .unwrap_or_default();
    Err(format!(
        "uv sync 失败（退出码 {}）。{}",
        status
            .code()
            .map(|code| code.to_string())
            .unwrap_or_else(|| "未知".to_string()),
        detail
    ))
}

fn tail_file(path: &Path, max_chars: usize) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let tail: String = trimmed.chars().rev().take(max_chars).collect();
    Some(tail.chars().rev().collect())
}

/// Read the installed engine's version, e.g. `v0.10.0`.
pub fn read_local_version(root: &Path) -> Result<String, String> {
    let exe = root.join("bin").join("basalt.exe");
    if !exe.is_file() {
        return Err(format!("找不到 Basalt 引擎：{}", exe.display()));
    }
    let output = Command::new(&exe)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法运行 basalt.exe --version：{error}"))?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_version(&text).ok_or_else(|| "无法识别本机 Basalt 版本号。".to_string())
}

fn parse_version(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let token =
            raw.trim_matches(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '-'));
        let token = token
            .strip_prefix('v')
            .or_else(|| token.strip_prefix('V'))
            .unwrap_or(token);
        let candidate = token.split('-').next().unwrap_or("");
        if version_components(candidate).is_some() {
            return Some(candidate.to_string());
        }
    }
    None
}

fn version_components(version: &str) -> Option<Vec<u64>> {
    let core = version.split('-').next()?;
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() < 2
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return None;
    }
    let numbers: Option<Vec<u64>> = parts.iter().map(|part| part.parse::<u64>().ok()).collect();
    numbers
}

fn compare_versions(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    let mut left_parts = version_components(left)?;
    let mut right_parts = version_components(right)?;
    let length = left_parts.len().max(right_parts.len());
    left_parts.resize(length, 0);
    right_parts.resize(length, 0);
    Some(left_parts.cmp(&right_parts))
}

fn is_newer_version(latest: &str, current: &str) -> Result<bool, String> {
    match compare_versions(latest, current) {
        Some(std::cmp::Ordering::Greater) => Ok(true),
        Some(_) => Ok(false),
        None => Err(format!("无法比较版本 v{latest} 与 v{current}。")),
    }
}

fn version_equivalent(left: &str, right: &str) -> bool {
    compare_versions(left, right) == Some(std::cmp::Ordering::Equal)
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_version_output() {
        assert_eq!(parse_version("v0.10.0\n"), Some("0.10.0".to_string()));
        assert_eq!(
            parse_version("basalt-desktop 0.1.0"),
            Some("0.1.0".to_string())
        );
        assert_eq!(parse_version("no version here"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer_version("0.11.0", "0.10.0").unwrap());
        assert!(!is_newer_version("0.10.0", "0.10.0").unwrap());
        assert!(!is_newer_version("0.9.10", "0.10.0").unwrap());
        assert!(version_equivalent("0.11.0", "0.11"));
        assert!(!version_equivalent("0.11.0", "0.11.1"));
    }

    #[test]
    fn parses_official_release_and_windows_asset() {
        let text = r#"{
          "tag_name": "v0.11.0",
          "html_url": "https://github.com/jesdga95/basalt/releases/tag/v0.11.0",
          "published_at": "2026-12-23T04:11:09Z",
          "assets": [
            {"name":"basalt-v0.11.0-linux-x64.tar.gz","size":111094181,"digest":"sha256:393250d0c20e77e64867fb1edc11b9703d5d31d4ea129343b500070515854fdc","browser_download_url":"https://example.test/linux.tar.gz"},
            {"name":"basalt-v0.11.0-windows-x64.zip","size":106434979,"digest":"sha256:9858b53058cb57808cb44b49049cc90360767dee3efe430eceeefa06fdb1db65","browser_download_url":"https://example.test/windows.zip"}
          ]
        }"#;
        let release = parse_release_json(text).unwrap();
        assert_eq!(release.latest_version, "0.11.0");
        assert_eq!(release.latest_tag, "v0.11.0");
        assert_eq!(release.asset_name, "basalt-v0.11.0-windows-x64.zip");
        assert_eq!(release.asset_size, 106434979);
        assert_eq!(
            release.asset_sha256,
            "9858b53058cb57808cb44b49049cc90360767dee3efe430eceeefa06fdb1db65"
        );
        assert_eq!(release.asset_url, "https://example.test/windows.zip");
    }

    #[test]
    fn rejects_release_without_digest_or_windows_asset() {
        let no_digest = r#"{"tag_name":"v0.11.0","assets":[{"name":"basalt-v0.11.0-windows-x64.zip","size":1,"browser_download_url":"x"}]}"#;
        assert!(parse_release_json(no_digest).is_err());
        let no_windows = r#"{"tag_name":"v0.11.0","assets":[{"name":"basalt-v0.11.0-linux-x64.tar.gz","size":1,"digest":"sha256:9858b53058cb57808cb44b49049cc90360767dee3efe430eceeefa06fdb1db65","browser_download_url":"x"}]}"#;
        assert!(parse_release_json(no_windows).is_err());
    }

    #[test]
    fn swap_and_rollback_preserve_models_and_user_files() {
        let temp_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-temp");
        fs::create_dir_all(&temp_root).unwrap();
        let temp = tempfile::Builder::new()
            .prefix("updater-swap-")
            .tempdir_in(temp_root)
            .unwrap();
        let root = temp.path().join("basalt");
        let archive_root = temp.path().join("new");
        let work = root.join(".basalt-update-work-test");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("models")).unwrap();
        fs::create_dir_all(root.join(".venv")).unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(archive_root.join("bin")).unwrap();
        fs::create_dir_all(archive_root.join("serve")).unwrap();
        fs::create_dir_all(archive_root.join("docs")).unwrap();
        fs::create_dir_all(&work).unwrap();
        fs::write(root.join("bin").join("old.txt"), b"old").unwrap();
        fs::write(root.join("bin").join("basalt.exe"), b"old exe").unwrap();
        fs::write(root.join("bin").join("cublas64_13.dll"), b"old cublas").unwrap();
        fs::write(root.join("bin").join("cublasLt64_13.dll"), b"old cublas lt").unwrap();
        fs::write(root.join("bin").join("fresh.dll"), b"old dll").unwrap();
        fs::write(root.join("models").join("model.basalt"), b"model").unwrap();
        fs::write(root.join(".venv").join("python.txt"), b"old venv").unwrap();
        fs::write(root.join("docs").join("old.md"), b"old docs").unwrap();
        fs::write(root.join("user-custom.txt"), b"user").unwrap();
        fs::write(archive_root.join("bin").join("basalt.exe"), b"new exe").unwrap();
        fs::write(archive_root.join("bin").join("fresh.dll"), b"new dll").unwrap();
        fs::write(archive_root.join("serve").join("server.py"), b"new server").unwrap();
        fs::write(archive_root.join("docs").join("new.md"), b"new docs").unwrap();
        fs::write(archive_root.join("pyproject.toml"), b"new project").unwrap();
        fs::write(archive_root.join("uv.lock"), b"new lock").unwrap();

        let mut old_moved = Vec::new();
        let mut new_moved = Vec::new();
        swap_payload(&root, &archive_root, &work, &mut old_moved, &mut new_moved).unwrap();
        assert_eq!(
            fs::read(root.join("bin").join("basalt.exe")).unwrap(),
            b"new exe"
        );
        assert!(!root.join("bin").join("old.txt").exists());
        assert_eq!(
            fs::read(root.join("bin").join("cublas64_13.dll")).unwrap(),
            b"old cublas"
        );
        assert_eq!(
            fs::read(root.join("bin").join("cublasLt64_13.dll")).unwrap(),
            b"old cublas lt"
        );
        assert_eq!(
            fs::read(root.join("bin").join("fresh.dll")).unwrap(),
            b"new dll"
        );
        assert_eq!(
            fs::read(root.join("models").join("model.basalt")).unwrap(),
            b"model"
        );
        assert_eq!(fs::read(root.join("user-custom.txt")).unwrap(), b"user");
        assert_eq!(
            fs::read(root.join(".venv").join("python.txt")).unwrap(),
            b"old venv"
        );
        assert!(!work.join("old").join(".venv").exists());

        backup_venv(&root, &work, &mut old_moved).unwrap();
        assert_eq!(
            fs::read(work.join("old").join(".venv").join("python.txt")).unwrap(),
            b"old venv"
        );
        fs::write(root.join(".venv").join("python.txt"), b"new venv").unwrap();
        fs::write(root.join(".venv").join("new-package.txt"), b"new").unwrap();

        rollback_swapped(&root, &work, &old_moved, &new_moved).unwrap();
        assert_eq!(
            fs::read(root.join("bin").join("basalt.exe")).unwrap(),
            b"old exe"
        );
        assert_eq!(
            fs::read(root.join(".venv").join("python.txt")).unwrap(),
            b"old venv"
        );
        assert_eq!(
            fs::read(root.join("bin").join("cublas64_13.dll")).unwrap(),
            b"old cublas"
        );
        assert!(!root.join(".venv").join("new-package.txt").exists());
        assert!(!root.join("serve").join("server.py").exists());
        assert_eq!(
            fs::read(root.join("models").join("model.basalt")).unwrap(),
            b"model"
        );
        assert_eq!(fs::read(root.join("user-custom.txt")).unwrap(), b"user");
    }
}
