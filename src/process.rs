use crate::config::AppConfig;
use serde::Serialize;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenerInfo {
    pub pid: u32,
    pub name: String,
    pub address: String,
}

impl ListenerInfo {
    pub fn is_loopback(&self) -> bool {
        self.address.starts_with("127.") || self.address.starts_with("[::1]")
    }

    pub fn description(&self) -> String {
        if self.name.is_empty() {
            format!("PID {}", self.pid)
        } else {
            format!("{} (PID {})", self.name, self.pid)
        }
    }
}

#[derive(Clone, Debug)]
struct ProcessEntry {
    pid: u32,
    parent_pid: u32,
    name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorResult {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub output: String,
}

fn process_snapshot() -> Vec<ProcessEntry> {
    let mut entries = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return entries;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snapshot, &mut entry) != 0;
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(entry.szExeFile.len());
            entries.push(ProcessEntry {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..len]),
            });
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    entries
}

/// 读取 `netstat -ano -p tcp` 的 LISTENING 行，并用 Toolhelp 快照补齐进程名。
pub fn list_listeners(port: u16) -> Vec<ListenerInfo> {
    let output = Command::new("netstat.exe")
        .args(["-ano", "-p", "tcp"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let names = process_snapshot();
    let mut listeners = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5
            || !parts[0].eq_ignore_ascii_case("TCP")
            || !parts[3].eq_ignore_ascii_case("LISTENING")
        {
            continue;
        }
        let Some((_, port_text)) = parts[1].rsplit_once(':') else {
            continue;
        };
        if port_text.parse::<u16>().ok() != Some(port) {
            continue;
        }
        let Ok(pid) = parts[parts.len() - 1].parse::<u32>() else {
            continue;
        };
        let name = names
            .iter()
            .find(|entry| entry.pid == pid)
            .map(|entry| entry.name.clone())
            .unwrap_or_default();
        listeners.push(ListenerInfo {
            pid,
            name,
            address: parts[1].to_string(),
        });
    }
    listeners.sort_by_key(|listener| (!listener.is_loopback(), listener.pid));
    listeners.dedup_by(|left, right| left.pid == right.pid);
    listeners
}

pub fn describe_listeners(listeners: &[ListenerInfo]) -> String {
    let mut descriptions = Vec::new();
    for listener in listeners {
        let description = listener.description();
        if !descriptions.contains(&description) {
            descriptions.push(description);
        }
    }
    descriptions.join("、")
}

/// 只在回环监听且进程名是 Basalt/Python 时，才把它视为可确认停止的外部服务。
pub fn find_external_basalt(port: u16) -> Option<ListenerInfo> {
    list_listeners(port).into_iter().find(|listener| {
        listener.is_loopback()
            && (listener.name.eq_ignore_ascii_case("basalt.exe")
                || listener.name.eq_ignore_ascii_case("python.exe"))
    })
}

/// 外部 `basalt.exe serve` 的监听者通常是 Python 子进程；能找到 Basalt 父进程时优先结束父进程树。
pub fn external_kill_pid(candidate: &ListenerInfo) -> u32 {
    if candidate.name.eq_ignore_ascii_case("basalt.exe") {
        return candidate.pid;
    }
    let entries = process_snapshot();
    let mut current = candidate.pid;
    for _ in 0..12 {
        let Some(entry) = entries.iter().find(|entry| entry.pid == current) else {
            break;
        };
        if entry.parent_pid == 0 || entry.parent_pid == current {
            break;
        }
        let Some(parent) = entries.iter().find(|item| item.pid == entry.parent_pid) else {
            break;
        };
        if parent.name.eq_ignore_ascii_case("basalt.exe") {
            return parent.pid;
        }
        current = parent.pid;
    }
    candidate.pid
}

pub fn kill_process_tree(pid: u32) -> Result<String, String> {
    let result = Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match result {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).to_string();
            let error = String::from_utf8_lossy(&output.stderr);
            if !error.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&error);
            }
            let text = text.trim().to_string();
            if output.status.success() {
                Ok(text)
            } else if text.is_empty() {
                Err(format!("taskkill 退出码 {:?}", output.status.code()))
            } else {
                Err(text)
            }
        }
        Err(error) => Err(format!("无法运行 taskkill：{error}")),
    }
}

/// 直接启动 basalt.exe，把 stdout/stderr 追加到旧版同名的服务日志。
pub fn spawn_serve(cfg: &AppConfig, log_path: &Path) -> io::Result<Child> {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let _ = writeln!(
        log,
        "\n----- 启动 Basalt 服务 -----\n{}",
        cfg.display_command()
    );
    let log_for_stdout = log.try_clone()?;

    let mut command = Command::new(cfg.engine_exe());
    command
        .arg("serve")
        .arg(&cfg.model)
        .arg("--port")
        .arg(cfg.port.trim())
        .arg("--max-context")
        .arg(cfg.context.trim())
        .arg("--kv")
        .arg(cfg.kv.trim());
    append_extra_args(&mut command, &cfg.extra);
    for (flag, value) in cfg.structured_extra_args() {
        command.arg(flag).arg(value);
    }
    command
        .current_dir(&cfg.root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_for_stdout))
        .stderr(Stdio::from(log))
        .creation_flags(CREATE_NO_WINDOW);
    command.spawn()
}

pub fn run_doctor(cfg: &AppConfig) -> io::Result<DoctorResult> {
    let started = Instant::now();
    let mut command = Command::new(cfg.engine_exe());
    command
        .arg("doctor")
        .arg(&cfg.model)
        .arg("--port")
        .arg(cfg.port.trim())
        .arg("--max-context")
        .arg(cfg.context.trim())
        .arg("--kv")
        .arg(cfg.kv.trim());
    append_extra_args(&mut command, &cfg.extra);
    for (flag, value) in cfg.structured_extra_args() {
        command.arg(flag).arg(value);
    }
    command
        .current_dir(&cfg.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = command.spawn()?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });

    let timeout = Duration::from_secs(180);
    let mut timed_out = false;
    let status: Option<ExitStatus> = loop {
        match child.try_wait() {
            Ok(Some(done)) => break Some(done),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    let _ = kill_process_tree(child.id());
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(120));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    };

    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    let mut output = String::from_utf8_lossy(&stdout).to_string();
    let error_text = String::from_utf8_lossy(&stderr);
    if !error_text.trim().is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str("[stderr]\n");
        output.push_str(&error_text);
    }
    let exit_code = status.and_then(|value| value.code());
    if timed_out {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str("doctor 执行超过 180 秒，已终止。");
    } else {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        let note = if exit_code == Some(0) {
            "通过"
        } else {
            "发现问题，见上"
        };
        let _ = write!(
            output,
            "[退出码] {}（{}）",
            exit_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "-".to_string()),
            note
        );
    }

    Ok(DoctorResult {
        success: !timed_out && exit_code == Some(0),
        exit_code,
        timed_out,
        duration_ms: started.elapsed().as_millis() as u64,
        output: output.trim().to_string(),
    })
}

fn append_extra_args(command: &mut Command, extra: &str) {
    let extra = extra.trim();
    if extra.is_empty() {
        return;
    }
    // 原样追加用户配置的附加参数；CreateProcess 不经过 shell，因此不会把 & | 等当成命令分隔符。
    command.raw_arg(format!(" {extra}"));
}
