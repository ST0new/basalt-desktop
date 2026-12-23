use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DEFAULT_ROOT: &str = "";
pub const DEFAULT_CONTEXT: &str = "32768";
pub const DEFAULT_KV: &str = "int8";
pub const DEFAULT_EXTRA: &str = "--drafter mtp --ple-io direct --vision dynamic --fit-max-tokens";
pub const DEFAULT_PORT: &str = "8080";

pub const CONTEXT_CHOICES: &[&str] = &[
    "8192", "16384", "32768", "65536", "131072", "262144", "524288", "1048576",
];
pub const KV_CHOICES: &[&str] = &["int8", "fp16", "nvfp4", "k8v4", "k8v5", "fp8"];

/// 与旧版 `basalt-gui.ini` 完全兼容的配置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppConfig {
    pub root: String,
    pub model: String,
    pub context: String,
    pub kv: String,
    pub extra: String,
    pub spec: String,
    pub kv_resident: String,
    pub vram_reserve_mib: String,
    pub ram_reserve_mib: String,
    pub port: String,
    pub update_proxy: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            root: DEFAULT_ROOT.to_string(),
            model: String::new(),
            context: DEFAULT_CONTEXT.to_string(),
            kv: DEFAULT_KV.to_string(),
            extra: DEFAULT_EXTRA.to_string(),
            spec: String::new(),
            kv_resident: String::new(),
            vram_reserve_mib: String::new(),
            ram_reserve_mib: String::new(),
            port: DEFAULT_PORT.to_string(),
            update_proxy: String::new(),
        }
    }
}

impl AppConfig {
    pub fn trimmed(&self) -> Self {
        let mut config = Self {
            root: self.root.trim().to_string(),
            model: self.model.trim().to_string(),
            context: self.context.trim().to_string(),
            kv: self.kv.trim().to_string(),
            extra: self.extra.trim().to_string(),
            spec: self.spec.trim().to_string(),
            kv_resident: self.kv_resident.trim().to_string(),
            vram_reserve_mib: self.vram_reserve_mib.trim().to_string(),
            ram_reserve_mib: self.ram_reserve_mib.trim().to_string(),
            port: self.port.trim().to_string(),
            update_proxy: self.update_proxy.trim().to_string(),
        };
        config.absorb_structured_extra();
        config
    }

    fn absorb_structured_extra(&mut self) {
        let (remaining, found) = extract_structured_extra(&self.extra);
        if let Some(value) = found[0].as_ref() {
            if self.spec.is_empty() {
                self.spec = value.clone();
            }
        }
        if let Some(value) = found[1].as_ref() {
            if self.kv_resident.is_empty() {
                self.kv_resident = value.clone();
            }
        }
        if let Some(value) = found[2].as_ref() {
            if self.vram_reserve_mib.is_empty() {
                self.vram_reserve_mib = value.clone();
            }
        }
        if let Some(value) = found[3].as_ref() {
            if self.ram_reserve_mib.is_empty() {
                self.ram_reserve_mib = value.clone();
            }
        }
        if let Some(remaining) = remaining {
            self.extra = remaining;
        }
    }

    pub fn structured_extra_args(&self) -> Vec<(&'static str, &str)> {
        let mut args = Vec::new();
        for (flag, value) in [
            ("--spec", self.spec.trim()),
            ("--kv-resident", self.kv_resident.trim()),
            ("--vram-reserve-mib", self.vram_reserve_mib.trim()),
            ("--ram-reserve-mib", self.ram_reserve_mib.trim()),
        ] {
            if !value.is_empty() {
                args.push((flag, value));
            }
        }
        args
    }

    pub fn port_number(&self) -> Option<u16> {
        self.port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
    }

    pub fn engine_exe(&self) -> PathBuf {
        Path::new(self.root.trim()).join("bin").join("basalt.exe")
    }

    pub fn validate(&self, need_model: bool) -> Result<(), String> {
        if self.root.trim().is_empty() || !self.engine_exe().is_file() {
            return Err(format!(
                "找不到 basalt.exe：\n{}\n\n请确认 Basalt 目录选择正确（目录下应有 bin\\basalt.exe）。",
                self.engine_exe().display()
            ));
        }

        if need_model && (self.model.trim().is_empty() || !Path::new(self.model.trim()).is_file()) {
            return Err(
                "找不到模型文件，请在“模型文件”下拉框中选择 models 目录下的 .basalt 文件。"
                    .to_string(),
            );
        }

        match self.port.trim().parse::<u32>() {
            Ok(port) if (1..=65535).contains(&port) => {}
            _ => return Err(format!("端口必须是 1-65535 的数字，当前为：{}", self.port)),
        }

        match self.context.trim().parse::<u64>() {
            Ok(context) if context >= 1 => {}
            _ => return Err(format!("上下文必须是正整数，当前为：{}", self.context)),
        }

        if self.kv.trim().is_empty() {
            return Err("请选择 KV 精度（不确定就用 int8，与你之前的命令一致）。".to_string());
        }

        for (label, value) in [
            ("--spec", self.spec.trim()),
            ("--kv-resident", self.kv_resident.trim()),
            ("--vram-reserve-mib", self.vram_reserve_mib.trim()),
            ("--ram-reserve-mib", self.ram_reserve_mib.trim()),
        ] {
            if value.is_empty() {
                continue;
            }
            if !value.chars().all(|ch| ch.is_ascii_digit()) || value.parse::<u64>().is_err() {
                return Err(format!("{label} 必须是非负整数（留空则不追加）。"));
            }
        }

        Ok(())
    }

    /// 界面预览 / 复制用的完整命令（不含日志重定向）。
    pub fn display_command(&self) -> String {
        self.command_line("serve")
    }

    /// doctor 接受与 serve 相同的服务端参数。
    pub fn doctor_command(&self) -> String {
        self.command_line("doctor")
    }

    fn command_line(&self, subcommand: &str) -> String {
        let mut parts = vec![
            quote_arg(&self.engine_exe().to_string_lossy()),
            subcommand.to_string(),
            quote_arg(&self.model),
            "--port".to_string(),
            self.port.trim().to_string(),
            "--max-context".to_string(),
            self.context.trim().to_string(),
            "--kv".to_string(),
            self.kv.trim().to_string(),
        ];
        let extra = self.extra.trim();
        if !extra.is_empty() {
            parts.push(extra.to_string());
        }
        for (flag, value) in self.structured_extra_args() {
            parts.push(flag.to_string());
            parts.push(value.to_string());
        }
        parts.join(" ")
    }
}

/// 按 Windows 命令行规则为一个参数加引号。
pub fn quote_arg(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in value.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..=backslashes {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    // 结尾的反斜杠紧邻右引号，需要成倍转义，否则会转义掉右引号。
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
}

fn structured_extra_slot(flag: &str) -> Option<usize> {
    match flag.to_ascii_lowercase().as_str() {
        "--spec" => Some(0),
        "--kv-resident" => Some(1),
        "--vram-reserve-mib" => Some(2),
        "--ram-reserve-mib" => Some(3),
        _ => None,
    }
}

fn extract_structured_extra(input: &str) -> (Option<String>, [Option<String>; 4]) {
    let Ok(tokens) = split_windows_args(input) else {
        return (None, Default::default());
    };
    let mut kept = Vec::new();
    let mut found: [Option<String>; 4] = Default::default();
    let mut changed = false;
    let mut index = 0usize;
    while index < tokens.len() {
        let token = &tokens[index];
        let (slot, inline) = if let Some((flag, value)) = token.split_once('=') {
            (structured_extra_slot(flag), Some(value))
        } else {
            (structured_extra_slot(token), None)
        };
        let Some(slot) = slot else {
            kept.push(token.clone());
            index += 1;
            continue;
        };
        let value = if let Some(value) = inline {
            Some(value)
        } else if index + 1 < tokens.len() && !tokens[index + 1].starts_with('-') {
            Some(tokens[index + 1].as_str())
        } else {
            None
        };
        let value_is_valid = value.is_some_and(|value| {
            let value = value.trim();
            !value.is_empty()
                && value.chars().all(|ch| ch.is_ascii_digit())
                && value.parse::<u64>().is_ok()
        });
        if value_is_valid {
            let value = value.unwrap_or_default().trim().to_string();
            found[slot] = Some(value);
            changed = true;
            index += if inline.is_some() { 1 } else { 2 };
            continue;
        }
        kept.push(token.clone());
        index += 1;
        if inline.is_none() && value.is_some() && index < tokens.len() {
            kept.push(tokens[index].clone());
            index += 1;
        }
    }
    if changed {
        (Some(join_windows_args(&kept)), found)
    } else {
        (None, found)
    }
}

fn join_windows_args(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| {
            if token.is_empty() || token.chars().any(|ch| ch.is_whitespace() || ch == '"') {
                quote_arg(token)
            } else {
                token.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_windows_args(input: &str) -> Result<Vec<String>, ()> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut started = false;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\\' {
            let start = index;
            while index < chars.len() && chars[index] == '\\' {
                index += 1;
            }
            let count = index - start;
            if index < chars.len() && chars[index] == '"' {
                for _ in 0..count / 2 {
                    current.push('\\');
                }
                if count % 2 == 1 {
                    current.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
                index += 1;
            } else {
                for _ in 0..count {
                    current.push('\\');
                }
            }
            started = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            started = true;
            index += 1;
            continue;
        }
        if ch.is_whitespace() && !in_quotes {
            if started {
                tokens.push(std::mem::take(&mut current));
                started = false;
            }
            index += 1;
            continue;
        }
        current.push(ch);
        started = true;
        index += 1;
    }
    if in_quotes {
        return Err(());
    }
    if started {
        tokens.push(current);
    }
    Ok(tokens)
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    exe_dir().join("basalt-gui.ini")
}

pub fn server_log_path() -> PathBuf {
    exe_dir().join("basalt-gui-server.log")
}

pub fn engine_log_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".cache")
        .join("basalt")
}

/// 应用私有数据（不随源码仓库分发，也不写入 exe 所在目录）。
pub fn app_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(exe_dir)
        .join("BasaltDesktop")
}

/// WebView2 的浏览器缓存放在用户本地应用数据中，不写入 exe 所在目录。
pub fn webview_data_dir() -> PathBuf {
    app_data_dir().join("WebView2")
}

/// 手动更新的下载缓存。
pub fn updates_dir() -> PathBuf {
    app_data_dir().join("updates")
}

pub fn load_config() -> AppConfig {
    AppConfig::load_from(&config_path())
}

impl AppConfig {
    pub fn load_from(path: &Path) -> Self {
        let mut cfg = Self::default();
        if let Ok(text) = fs::read_to_string(path) {
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            for raw in text.lines() {
                let line = raw.trim();
                if line.is_empty()
                    || line.starts_with('#')
                    || line.starts_with(';')
                    || line.starts_with('[')
                {
                    continue;
                }
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let key = key.trim();
                let value = value.trim();
                match key {
                    "Root" => cfg.root = value.to_string(),
                    "Model" => cfg.model = value.to_string(),
                    "Context" => cfg.context = value.to_string(),
                    "Kv" => cfg.kv = value.to_string(),
                    "Extra" => cfg.extra = value.to_string(),
                    "Spec" => cfg.spec = value.to_string(),
                    "KvResident" => cfg.kv_resident = value.to_string(),
                    "VramReserveMib" => cfg.vram_reserve_mib = value.to_string(),
                    "RamReserveMib" => cfg.ram_reserve_mib = value.to_string(),
                    "UpdateProxy" => cfg.update_proxy = value.to_string(),
                    "Port" => cfg.port = value.to_string(),
                    _ => {}
                }
            }
        }

        if cfg.model.trim().is_empty() {
            if let Some(first) = pick_default_model(&cfg.root) {
                cfg.model = first;
            }
        }
        cfg.trimmed()
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&config_path())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        out.push_str("# Basalt 简易启动器配置（可手动编辑）\n");
        let _ = writeln!(out, "Root={}", self.root);
        let _ = writeln!(out, "Model={}", self.model);
        let _ = writeln!(out, "Context={}", self.context);
        let _ = writeln!(out, "Kv={}", self.kv);
        let _ = writeln!(out, "Extra={}", self.extra);
        let _ = writeln!(out, "Spec={}", self.spec);
        let _ = writeln!(out, "KvResident={}", self.kv_resident);
        let _ = writeln!(out, "VramReserveMib={}", self.vram_reserve_mib);
        let _ = writeln!(out, "RamReserveMib={}", self.ram_reserve_mib);
        let _ = writeln!(out, "Port={}", self.port);
        let _ = writeln!(out, "UpdateProxy={}", self.update_proxy);
        fs::write(path, out.as_bytes())
    }
}

pub fn pick_default_model(root: &str) -> Option<String> {
    models_for_root(root).into_iter().next()
}

/// 按文件名（不区分大小写）排序返回 `<root>\models\*.basalt`。
pub fn models_for_root(root: &str) -> Vec<String> {
    let dir = Path::new(root.trim()).join("models");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut models: Vec<(String, String)> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("basalt"))
                .unwrap_or(false)
        })
        .map(|entry| {
            let path = entry.path().to_string_lossy().to_string();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            (name, path)
        })
        .collect();
    models.sort_by(|left, right| left.0.cmp(&right.0));
    models.into_iter().map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_tempdir() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-temp");
        fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    #[test]
    fn load_preserves_legacy_ini_and_picks_default_model() {
        let temp = test_tempdir();
        let models = temp.path().join("models");
        fs::create_dir_all(&models).unwrap();
        fs::write(models.join("b-模型.basalt"), b"x").unwrap();
        fs::write(models.join("A.basalt"), b"x").unwrap();
        fs::write(models.join("notes.txt"), b"x").unwrap();
        let ini = temp.path().join("basalt-gui.ini");
        let text = format!(
            "\u{feff}# comment\n; another\n[ignored]\nRoot={}\nContext=65536\nKv=nvfp4\nExtra=--vision dynamic --fit-max-tokens\nPort=18080\nUnknown=keep-ignored\n",
            temp.path().display()
        );
        fs::write(&ini, text).unwrap();

        let cfg = AppConfig::load_from(&ini);
        assert_eq!(cfg.root, temp.path().to_string_lossy());
        assert_eq!(cfg.context, "65536");
        assert_eq!(cfg.kv, "nvfp4");
        assert_eq!(cfg.port, "18080");
        assert_eq!(cfg.extra, "--vision dynamic --fit-max-tokens");
        assert!(cfg.spec.is_empty());
        assert!(cfg.kv_resident.is_empty());
        assert!(cfg.vram_reserve_mib.is_empty());
        assert!(cfg.ram_reserve_mib.is_empty());
        assert!(cfg.model.ends_with("A.basalt"));
        assert_eq!(cfg.port_number(), Some(18080));
    }

    #[test]
    fn save_and_load_round_trip_without_bom() {
        let temp = test_tempdir();
        let ini = temp.path().join("basalt-gui.ini");
        let cfg = AppConfig {
            root: r"C:\Basalt App".to_string(),
            model: r"C:\Basalt App\models\Qwen.basalt".to_string(),
            context: "131072".to_string(),
            kv: "int8".to_string(),
            extra: "--drafter mtp --vision dynamic".to_string(),
            spec: "5".to_string(),
            kv_resident: "8192".to_string(),
            vram_reserve_mib: "512".to_string(),
            ram_reserve_mib: "4096".to_string(),
            port: "8080".to_string(),
            update_proxy: "socks5h://127.0.0.1:10808".to_string(),
        };
        cfg.save_to(&ini).unwrap();
        let bytes = fs::read(&ini).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(AppConfig::load_from(&ini), cfg);
    }

    #[test]
    fn quotes_windows_arguments() {
        assert_eq!(
            quote_arg(r"C:\Program Files\basalt\bin\basalt.exe"),
            r#""C:\Program Files\basalt\bin\basalt.exe""#
        );
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(
            quote_arg(r"C:\path with space\"),
            r#""C:\path with space\\""#
        );
        assert_eq!(quote_arg("plain"), r#""plain""#);
    }

    #[test]
    fn splits_quoted_extra_arguments() {
        assert_eq!(
            split_windows_args("--vision \"dynamic mode\" --path \"C:\\Program Files\\x\"")
                .unwrap(),
            vec![
                "--vision".to_string(),
                "dynamic mode".to_string(),
                "--path".to_string(),
                r"C:\Program Files\x".to_string()
            ]
        );
        assert!(split_windows_args("--x \"unterminated").is_err());
    }

    #[test]
    fn migrates_structured_engine_flags_from_extra() {
        let cfg = AppConfig {
            extra: "--drafter mtp --vision \"dynamic mode\" --spec 5 --kv-resident=8192 --vram-reserve-mib 512 --ram-reserve-mib 4096 --vram-reserve-mib 512 --unknown keep".to_string(),
            ..AppConfig::default()
        }
        .trimmed();
        assert_eq!(cfg.spec, "5");
        assert_eq!(cfg.kv_resident, "8192");
        assert_eq!(cfg.vram_reserve_mib, "512");
        assert_eq!(cfg.ram_reserve_mib, "4096");
        assert_eq!(
            cfg.extra,
            "--drafter mtp --vision \"dynamic mode\" --unknown keep"
        );
    }

    #[test]
    fn explicit_structured_fields_win_and_remove_extra_duplicates() {
        let cfg = AppConfig {
            extra: "--spec 5 --kv-resident=8192 --fit-max-tokens".to_string(),
            spec: "7".to_string(),
            ..AppConfig::default()
        }
        .trimmed();
        assert_eq!(cfg.spec, "7");
        assert_eq!(cfg.kv_resident, "8192");
        assert_eq!(cfg.extra, "--fit-max-tokens");
    }

    #[test]
    fn leaves_malformed_structured_flags_in_extra() {
        let cfg = AppConfig {
            extra: "--spec abc --kv-resident".to_string(),
            ..AppConfig::default()
        }
        .trimmed();
        assert_eq!(cfg.extra, "--spec abc --kv-resident");
        assert!(cfg.spec.is_empty());
        assert!(cfg.kv_resident.is_empty());
    }

    #[test]
    fn validates_inputs() {
        let temp = test_tempdir();
        fs::create_dir_all(temp.path().join("bin")).unwrap();
        fs::write(temp.path().join("bin").join("basalt.exe"), b"").unwrap();
        let model = temp.path().join("models").join("m.basalt");
        fs::create_dir_all(model.parent().unwrap()).unwrap();
        fs::write(&model, b"").unwrap();

        let mut cfg = AppConfig {
            root: temp.path().to_string_lossy().to_string(),
            model: model.to_string_lossy().to_string(),
            ..AppConfig::default()
        };
        assert!(cfg.validate(true).is_ok());

        cfg.port = "70000".to_string();
        assert!(cfg.validate(true).unwrap_err().contains("端口"));
        cfg.port = "8080".to_string();
        cfg.context = "0".to_string();
        assert!(cfg.validate(true).unwrap_err().contains("上下文"));
        cfg.context = "32768".to_string();
        cfg.kv.clear();
        assert!(cfg.validate(true).unwrap_err().contains("KV"));
        cfg.kv = "int8".to_string();
        cfg.spec = "5".to_string();
        assert!(cfg.validate(true).is_ok());
        cfg.spec = "abc".to_string();
        assert!(cfg.validate(true).unwrap_err().contains("--spec"));
        cfg.spec = "0".to_string();
        assert!(cfg.validate(true).is_ok());
        cfg.spec.clear();
        cfg.model = temp
            .path()
            .join("missing.basalt")
            .to_string_lossy()
            .to_string();
        assert!(cfg.validate(true).unwrap_err().contains("模型"));
        assert!(cfg.validate(false).is_ok());
    }

    #[test]
    fn builds_display_command() {
        let cfg = AppConfig {
            root: r"C:\Program Files\Basalt".to_string(),
            model: r"C:\Program Files\Basalt\models\m.basalt".to_string(),
            context: "32768".to_string(),
            kv: "int8".to_string(),
            extra: "--drafter mtp --vision dynamic".to_string(),
            spec: "5".to_string(),
            kv_resident: "8192".to_string(),
            vram_reserve_mib: "512".to_string(),
            ram_reserve_mib: "4096".to_string(),
            port: "8080".to_string(),
            update_proxy: String::new(),
        };
        let command = cfg.display_command();
        assert!(command.starts_with(
            r#""C:\Program Files\Basalt\bin\basalt.exe" serve "C:\Program Files\Basalt\models\m.basalt" --port 8080 --max-context 32768 --kv int8 --drafter mtp --vision dynamic --spec 5 --kv-resident 8192 --vram-reserve-mib 512 --ram-reserve-mib 4096"#
        ));
        let doctor = cfg.doctor_command();
        assert!(doctor.contains(r#"basalt.exe" doctor "#));
        assert!(doctor.ends_with(
            "--spec 5 --kv-resident 8192 --vram-reserve-mib 512 --ram-reserve-mib 4096"
        ));
    }
}
