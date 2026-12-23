use serde::Serialize;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::GetSystemTimes;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GPU_REFRESH_INTERVAL: Duration = Duration::from_millis(1500);
const NVIDIA_TIMEOUT: Duration = Duration::from_millis(2500);
const NVIDIA_QUERY_FIELDS: &str = "index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,power.limit,fan.speed,utilization.memory";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetrySnapshot {
    pub sampled_at_ms: u64,
    pub cpu: CpuTelemetry,
    pub memory: MemoryTelemetry,
    pub gpus: Vec<GpuTelemetry>,
    pub gpu_error: Option<String>,
    pub disk: Option<DiskTelemetry>,
    pub uptime_seconds: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuTelemetry {
    pub usage_percent: f64,
    pub model: String,
    pub logical_cores: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTelemetry {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub usage_percent: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    pub index: u32,
    pub name: String,
    pub utilization_percent: f64,
    pub memory_used_mib: f64,
    pub memory_total_mib: f64,
    pub memory_utilization_percent: Option<f64>,
    pub temperature_c: Option<f64>,
    pub power_watts: Option<f64>,
    pub power_limit_watts: Option<f64>,
    pub fan_percent: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskTelemetry {
    pub path: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub usage_percent: f64,
}

#[derive(Clone, Copy, Debug)]
struct CpuTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

pub struct TelemetryCollector {
    cpu_model: String,
    logical_cores: u32,
    previous_cpu: Option<CpuTimes>,
    gpus: Vec<GpuTelemetry>,
    gpu_error: Option<String>,
    last_gpu_refresh: Option<Instant>,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        Self {
            cpu_model: read_cpu_model(),
            logical_cores: std::thread::available_parallelism()
                .map(|count| count.get() as u32)
                .unwrap_or(0),
            previous_cpu: None,
            gpus: Vec::new(),
            gpu_error: None,
            last_gpu_refresh: None,
        }
    }

    pub fn sample(&mut self, root: &str) -> TelemetrySnapshot {
        let now = Instant::now();
        if self
            .last_gpu_refresh
            .map(|last| now.duration_since(last) >= GPU_REFRESH_INTERVAL)
            .unwrap_or(true)
        {
            match query_nvidia_gpus() {
                Ok(gpus) => {
                    self.gpus = gpus;
                    self.gpu_error = None;
                }
                Err(error) => {
                    self.gpus.clear();
                    self.gpu_error = Some(error);
                }
            }
            self.last_gpu_refresh = Some(now);
        }

        let current_cpu = read_cpu_times();
        let cpu_usage_percent = match (self.previous_cpu, current_cpu) {
            (Some(previous), Some(current)) => cpu_usage_percent(previous, current),
            _ => 0.0,
        };
        if let Some(current) = current_cpu {
            self.previous_cpu = Some(current);
        }

        let memory = read_memory().unwrap_or(MemoryTelemetry {
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
            usage_percent: 0.0,
        });

        TelemetrySnapshot {
            sampled_at_ms: unix_milliseconds(),
            cpu: CpuTelemetry {
                usage_percent: sanitize_percent(cpu_usage_percent),
                model: self.cpu_model.clone(),
                logical_cores: self.logical_cores,
            },
            memory,
            gpus: self.gpus.clone(),
            gpu_error: self.gpu_error.clone(),
            disk: read_disk(root),
            uptime_seconds: unsafe { GetTickCount64() / 1000 },
        }
    }
}

fn sanitize_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

fn unix_milliseconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn filetime_value(filetime: FILETIME) -> u64 {
    ((filetime.dwHighDateTime as u64) << 32) | filetime.dwLowDateTime as u64
}

fn read_cpu_times() -> Option<CpuTimes> {
    let mut idle = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = idle;
    let mut user = idle;
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    Some(CpuTimes {
        idle: filetime_value(idle),
        kernel: filetime_value(kernel),
        user: filetime_value(user),
    })
}

fn cpu_usage_percent(previous: CpuTimes, current: CpuTimes) -> f64 {
    let idle = current.idle.saturating_sub(previous.idle);
    let kernel = current.kernel.saturating_sub(previous.kernel);
    let user = current.user.saturating_sub(previous.user);
    let total = kernel.saturating_add(user);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle);
    sanitize_percent(busy as f64 / total as f64 * 100.0)
}

fn read_memory() -> Option<MemoryTelemetry> {
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return None;
    }
    let total = status.ullTotalPhys;
    let available = status.ullAvailPhys.min(total);
    let used = total.saturating_sub(available);
    let usage_percent = if total > 0 {
        sanitize_percent(used as f64 / total as f64 * 100.0)
    } else {
        0.0
    };
    Some(MemoryTelemetry {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        usage_percent,
    })
}

fn read_cpu_model() -> String {
    let subkey = to_wide("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    let value_name = to_wide("ProcessorNameString");
    let mut buffer = [0u16; 256];
    let mut size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 || size == 0 {
        return "未知处理器".to_string();
    }
    let units = (size as usize / std::mem::size_of::<u16>()).min(buffer.len());
    let length = buffer[..units]
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units);
    let model = String::from_utf16_lossy(&buffer[..length])
        .trim()
        .to_string();
    if model.is_empty() {
        "未知处理器".to_string()
    } else {
        model
    }
}

fn read_disk(root: &str) -> Option<DiskTelemetry> {
    let configured = Path::new(root.trim());
    let fallback = crate::config::exe_dir();
    let target = if configured.is_dir() {
        configured
    } else {
        fallback.as_path()
    };
    let path = to_wide(&target.to_string_lossy());
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, &mut free) };
    if ok == 0 || total == 0 {
        return None;
    }
    let used = total.saturating_sub(free);
    let usage_percent = sanitize_percent(used as f64 / total as f64 * 100.0);
    Some(DiskTelemetry {
        path: target.to_string_lossy().to_string(),
        total_bytes: total,
        used_bytes: used,
        free_bytes: free,
        usage_percent,
    })
}

fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn query_nvidia_gpus() -> Result<Vec<GpuTelemetry>, String> {
    let query = format!("--query-gpu={NVIDIA_QUERY_FIELDS}");
    let mut child = Command::new("nvidia-smi.exe")
        .arg(query)
        .args(["--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("无法启动 nvidia-smi：{error}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stdout {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = stderr {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= NVIDIA_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("nvidia-smi 执行失败：{error}"));
            }
        }
    };
    let stdout_bytes = stdout_reader.join().unwrap_or_default();
    let stderr_bytes = stderr_reader.join().unwrap_or_default();
    let Some(status) = status else {
        return Err("nvidia-smi 响应超时（2.5 秒）".to_string());
    };
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
        let detail = if detail.is_empty() {
            format!("退出码 {:?}", status.code())
        } else {
            detail.chars().take(240).collect()
        };
        return Err(format!("nvidia-smi 返回错误：{detail}"));
    }
    let text = String::from_utf8_lossy(&stdout_bytes);
    let gpus = parse_nvidia_output(&text);
    if gpus.is_empty() {
        return Err("nvidia-smi 未返回可识别的 GPU 指标".to_string());
    }
    Ok(gpus)
}

fn parse_nvidia_output(text: &str) -> Vec<GpuTelemetry> {
    text.lines().filter_map(parse_gpu_row).collect()
}

fn parse_gpu_row(line: &str) -> Option<GpuTelemetry> {
    let columns: Vec<&str> = line.split(',').map(str::trim).collect();
    if columns.len() < 10 {
        return None;
    }
    let index = columns[0].parse::<u32>().ok()?;
    let name = columns[1].trim();
    if name.is_empty() {
        return None;
    }
    let required = |column: usize| -> Option<f64> { parse_finite(columns[column]) };
    let optional = |column: usize| -> Option<f64> { parse_finite(columns[column]) };
    Some(GpuTelemetry {
        index,
        name: name.to_string(),
        utilization_percent: sanitize_percent(required(2)?),
        memory_used_mib: required(3)?.max(0.0),
        memory_total_mib: required(4)?.max(0.0),
        memory_utilization_percent: optional(9).map(sanitize_percent),
        temperature_c: optional(5),
        power_watts: optional(6),
        power_limit_watts: optional(7),
        fan_percent: optional(8).map(sanitize_percent),
    })
}

fn parse_finite(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_usage_from_filetime_deltas() {
        let previous = CpuTimes {
            idle: 100,
            kernel: 200,
            user: 100,
        };
        let current = CpuTimes {
            idle: 125,
            kernel: 250,
            user: 150,
        };
        // delta total = (250-200) + (150-100) = 100; busy = 100 - 25 = 75.
        assert!((cpu_usage_percent(previous, current) - 75.0).abs() < 0.001);
        assert_eq!(cpu_usage_percent(previous, previous), 0.0);
    }

    #[test]
    fn parses_nvidia_gpu_csv_with_optional_na_fields() {
        let text = "\
0, NVIDIA GeForce RTX 5060 Laptop GPU, 18, 6678, 8151, 51.62, 14.59, [N/A], [N/A], 32
1, NVIDIA RTX PRO, 0, 1024, 24576, 34, 10.0, 140.0, 0, 4
";
        let gpus = parse_nvidia_output(text);
        assert_eq!(gpus.len(), 2);
        let first = &gpus[0];
        assert_eq!(first.index, 0);
        assert_eq!(first.name, "NVIDIA GeForce RTX 5060 Laptop GPU");
        assert!((first.utilization_percent - 18.0).abs() < 0.001);
        assert!((first.memory_used_mib - 6678.0).abs() < 0.001);
        assert_eq!(first.temperature_c, Some(51.62));
        assert_eq!(first.power_watts, Some(14.59));
        assert_eq!(first.power_limit_watts, None);
        assert_eq!(first.fan_percent, None);
        assert_eq!(first.memory_utilization_percent, Some(32.0));
        assert_eq!(gpus[1].power_limit_watts, Some(140.0));
        assert_eq!(gpus[1].fan_percent, Some(0.0));
    }

    #[test]
    fn ignores_malformed_or_missing_gpu_rows() {
        assert!(parse_nvidia_output("").is_empty());
        assert!(parse_nvidia_output("No devices were found\n").is_empty());
        assert!(parse_nvidia_output("0, GPU, N/A, 1, 2, 3, 4, 5, 6, 7\n").is_empty());
    }

    #[test]
    fn sanitizes_out_of_range_values() {
        assert_eq!(sanitize_percent(-3.0), 0.0);
        assert_eq!(sanitize_percent(103.0), 100.0);
        assert_eq!(sanitize_percent(f64::NAN), 0.0);
    }
}
