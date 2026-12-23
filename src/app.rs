use crate::config::{self, AppConfig, CONTEXT_CHOICES, KV_CHOICES};
use crate::health::{self, HealthInfo};
use crate::process::{self, DoctorResult};
use crate::telemetry::{TelemetryCollector, TelemetrySnapshot};
use crate::updater::{self, ReleaseCheck, UpdateProgress, UpdateView};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_LAUNCHER_LOG_LINES: usize = 320;
const MAX_LOG_TAIL_BYTES: u64 = 14_000;

#[derive(Clone, Debug)]
pub enum UserEvent {
    Eval(String),
    SelfTestTick,
}

pub type Shared = Arc<Mutex<AppState>>;

pub struct ManagedServer {
    child: Child,
    pub pid: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitInfo {
    pub pid: u32,
    pub code: Option<i32>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub config: AppConfig,
    pub models: Vec<String>,
    pub context_choices: Vec<String>,
    pub kv_choices: Vec<String>,
    pub health: HealthInfo,
    pub telemetry: Option<TelemetrySnapshot>,
    pub basalt_update: UpdateView,
    pub managed: bool,
    pub managed_pid: Option<u32>,
    pub busy: Option<String>,
    pub launcher_log: Vec<String>,
    pub service_log_tail: String,
    pub service_log_path: String,
    pub engine_log_dir: String,
    pub config_path: String,
    pub last_exit: Option<ExitInfo>,
    pub last_doctor: Option<DoctorResult>,
    pub app_version: String,
}

pub struct AppState {
    pub config: AppConfig,
    pub models: Vec<String>,
    pub health: HealthInfo,
    telemetry: Option<TelemetrySnapshot>,
    basalt_update: UpdateView,
    basalt_update_plan: Option<ReleaseCheck>,
    managed: Option<ManagedServer>,
    exit_notified: bool,
    stop_requested: bool,
    last_exit: Option<ExitInfo>,
    launcher_log: VecDeque<String>,
    service_log_tail: String,
    busy: Option<String>,
    last_doctor: Option<DoctorResult>,
}

impl AppState {
    pub fn new(mut config: AppConfig) -> Self {
        config = config.trimmed();
        let models = config::models_for_root(&config.root);
        if config.model.is_empty() {
            if let Some(first) = models.first() {
                config.model = first.clone();
            }
        }
        let port = config.port_number().unwrap_or(0);
        let console_url = health::url_for(config.port_number().unwrap_or(8080));
        let health = health::probe(port);
        let mut state = Self {
            config,
            models,
            health,
            telemetry: None,
            basalt_update: UpdateView::default(),
            basalt_update_plan: None,
            managed: None,
            exit_notified: false,
            stop_requested: false,
            last_exit: None,
            launcher_log: VecDeque::new(),
            service_log_tail: String::new(),
            busy: None,
            last_doctor: None,
        };
        state.log("即将执行的命令：");
        let command = state.config.display_command();
        state.log(&command);
        state.log("");
        state.log(&format!(
            "控制台地址：{console_url}（启动就绪后自动嵌入本窗口）"
        ));
        state.log("提示：关闭窗口不会停止服务；停止请点“停止服务”。");
        state.refresh_log_tail();
        state
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            config: self.config.clone(),
            models: self.models.clone(),
            context_choices: CONTEXT_CHOICES
                .iter()
                .map(|item| item.to_string())
                .collect(),
            kv_choices: KV_CHOICES.iter().map(|item| item.to_string()).collect(),
            health: self.health.clone(),
            telemetry: self.telemetry.clone(),
            basalt_update: self.basalt_update.clone(),
            managed: self.managed.is_some(),
            managed_pid: self.managed.as_ref().map(|server| server.pid),
            busy: self.busy.clone(),
            launcher_log: self.launcher_log.iter().cloned().collect(),
            service_log_tail: self.service_log_tail.clone(),
            service_log_path: config::server_log_path().to_string_lossy().to_string(),
            engine_log_dir: config::engine_log_dir().to_string_lossy().to_string(),
            config_path: config::config_path().to_string_lossy().to_string(),
            last_exit: self.last_exit.clone(),
            last_doctor: self.last_doctor.clone(),
            app_version: APP_VERSION.to_string(),
        }
    }

    pub fn update_in_progress(&self) -> bool {
        self.busy.as_deref() == Some("update")
    }

    fn log(&mut self, text: &str) {
        while self.launcher_log.len() >= MAX_LAUNCHER_LOG_LINES {
            self.launcher_log.pop_front();
        }
        self.launcher_log.push_back(text.to_string());
    }

    fn refresh_log_tail(&mut self) {
        self.service_log_tail = read_log_tail(&config::server_log_path(), MAX_LOG_TAIL_BYTES);
    }

    fn poll_managed_exit(&mut self) {
        let mut exited = None;
        if let Some(managed) = self.managed.as_mut() {
            match managed.child.try_wait() {
                Ok(Some(status)) => exited = Some((managed.pid, status.code())),
                Ok(None) => {}
                Err(_) => {}
            }
        }
        if let Some((pid, code)) = exited {
            self.managed = None;
            if !self.exit_notified {
                self.exit_notified = true;
                let code_text = code
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "-".to_string());
                if self.stop_requested {
                    self.last_exit = None;
                    self.log(&format!("服务已停止（退出码 {code_text}）。"));
                } else {
                    self.last_exit = Some(ExitInfo { pid, code });
                    self.log(&format!(
                        "启动进程已退出（退出码 {code_text}）。如非主动停止，请查看服务输出定位原因，或先运行 doctor 检查。"
                    ));
                }
            }
            self.stop_requested = false;
        }
    }
}

fn lock_state(shared: &Shared) -> MutexGuard<'_, AppState> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_log_tail(path: &Path, max_bytes: u64) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    if start > 0 {
        let _ = file.seek(SeekFrom::Start(start));
    }
    let mut bytes = Vec::new();
    if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).to_string()
}

pub fn publish(proxy: &EventLoopProxy<UserEvent>, message: &Value) {
    let Ok(encoded) = serde_json::to_string(message) else {
        return;
    };
    let script = format!("window.__basalt && window.__basalt.receive({encoded});");
    let _ = proxy.send_event(UserEvent::Eval(script));
}

fn publish_snapshot(shared: &Shared, proxy: &EventLoopProxy<UserEvent>) {
    let snapshot = lock_state(shared).snapshot();
    publish(proxy, &json!({ "type": "state", "data": snapshot }));
}

/// 后台轮询 `/health` 和服务日志，把状态推给 WebView 壳。
pub fn start_monitor(shared: Shared, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let mut telemetry_collector = TelemetryCollector::new();
        loop {
            let (port, root) = {
                let state = lock_state(&shared);
                (
                    state.config.port_number().unwrap_or(0),
                    state.config.root.clone(),
                )
            };
            let telemetry = telemetry_collector.sample(&root);
            let health = health::probe(port);
            let snapshot = {
                let mut state = lock_state(&shared);
                state.health = health;
                state.telemetry = Some(telemetry);
                state.poll_managed_exit();
                state.refresh_log_tail();
                state.snapshot()
            };
            publish(&proxy, &json!({ "type": "state", "data": snapshot }));
            thread::sleep(Duration::from_millis(850));
        }
    });
}

#[derive(Deserialize)]
struct IncomingRpc {
    id: u64,
    action: String,
    #[serde(default)]
    payload: Value,
}

struct Reply {
    ok: bool,
    code: Option<&'static str>,
    error: Option<String>,
    data: Value,
}

impl Reply {
    fn ok(data: Value) -> Self {
        Self {
            ok: true,
            code: None,
            error: None,
            data,
        }
    }

    fn err(code: &'static str, error: impl Into<String>) -> Self {
        Self {
            ok: false,
            code: Some(code),
            error: Some(error.into()),
            data: Value::Null,
        }
    }

    fn err_data(code: &'static str, error: impl Into<String>, data: Value) -> Self {
        Self {
            ok: false,
            code: Some(code),
            error: Some(error.into()),
            data,
        }
    }
}

pub fn handle_ipc(shared: &Shared, proxy: &EventLoopProxy<UserEvent>, raw: &str) {
    let request: IncomingRpc = match serde_json::from_str(raw) {
        Ok(request) => request,
        Err(error) => {
            publish(
                proxy,
                &json!({
                    "type": "reply",
                    "id": 0,
                    "ok": false,
                    "code": "bad_request",
                    "error": format!("无法解析界面请求：{error}"),
                    "data": null
                }),
            );
            return;
        }
    };

    let reply = dispatch(shared, &request.action, &request.payload);
    publish(
        proxy,
        &json!({
            "type": "reply",
            "id": request.id,
            "ok": reply.ok,
            "code": reply.code,
            "error": reply.error,
            "data": reply.data
        }),
    );
    publish_snapshot(shared, proxy);
}

fn dispatch(shared: &Shared, action: &str, payload: &Value) -> Reply {
    match action {
        "bootstrap" | "get_snapshot" => {
            let snapshot = lock_state(shared).snapshot();
            Reply::ok(json!({ "snapshot": snapshot }))
        }
        "save_config" => save_config(shared, payload),
        "refresh_models" => refresh_models(shared, payload),
        "pick_root" => pick_root(shared, payload),
        "start_service" => start_service(shared, payload),
        "stop_service" => stop_service(shared, payload),
        "run_doctor" => run_doctor(shared, payload),
        "check_basalt_update" => check_basalt_update(shared, payload),
        "install_basalt_update" => install_basalt_update(shared, payload),
        "get_command" => get_command(shared, payload, false),
        "prepare_copy" => get_command(shared, payload, true),
        "open_browser" => open_browser(shared, payload),
        "open_console_log" => open_console_log(),
        "open_engine_log_dir" => open_engine_log_dir(),
        _ => Reply::err("unknown_action", format!("未识别的界面操作：{action}")),
    }
}

fn parse_config_payload(payload: &Value) -> Result<AppConfig, String> {
    let value = payload.get("config").cloned().unwrap_or(Value::Null);
    let config: AppConfig =
        serde_json::from_value(value).map_err(|error| format!("配置数据无效：{error}"))?;
    Ok(config.trimmed())
}

fn same_path(left: &str, right: &str) -> bool {
    left.replace('/', "\\").to_lowercase() == right.replace('/', "\\").to_lowercase()
}

fn save_config(shared: &Shared, payload: &Value) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    let models = config::models_for_root(&config.root);
    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = models;
    }
    if let Err(error) = config.save() {
        return Reply::err("io", format!("保存配置失败：{error}"));
    }
    let snapshot = lock_state(shared).snapshot();
    Reply::ok(json!({ "snapshot": snapshot }))
}

fn refresh_models(shared: &Shared, payload: &Value) -> Reply {
    let mut config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    let models = config::models_for_root(&config.root);
    if !models.iter().any(|model| same_path(model, &config.model)) {
        config.model = models
            .first()
            .cloned()
            .or_else(|| {
                if Path::new(&config.model).is_file() {
                    Some(config.model.clone())
                } else {
                    None
                }
            })
            .unwrap_or_default();
    }

    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = models;
    }
    if let Err(error) = config.save() {
        return Reply::err("io", format!("保存配置失败：{error}"));
    }
    let snapshot = lock_state(shared).snapshot();
    Reply::ok(json!({ "snapshot": snapshot }))
}

fn pick_root(shared: &Shared, payload: &Value) -> Reply {
    let mut config =
        parse_config_payload(payload).unwrap_or_else(|_| lock_state(shared).config.clone());
    let Some(chosen) = crate::dialogs::pick_folder(
        "选择 Basalt 安装目录（其中应有 bin\\basalt.exe 和 models 文件夹）",
    ) else {
        return Reply::ok(json!({ "cancelled": true }));
    };

    config.root = chosen;
    let models = config::models_for_root(&config.root);
    if !models.iter().any(|model| same_path(model, &config.model)) {
        config.model = models.first().cloned().unwrap_or_default();
    }
    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = models;
    }
    if let Err(error) = config.save() {
        return Reply::err("io", format!("保存配置失败：{error}"));
    }
    let snapshot = lock_state(shared).snapshot();
    Reply::ok(json!({ "snapshot": snapshot }))
}

fn get_command(shared: &Shared, payload: &Value, for_copy: bool) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(_) => lock_state(shared).config.clone(),
    };
    let validation = config.validate(true);
    if for_copy {
        if let Err(error) = &validation {
            return Reply::err("invalid", error.clone());
        }
    }
    Reply::ok(json!({
        "command": config.display_command(),
        "doctorCommand": config.doctor_command(),
        "logPath": config::server_log_path().to_string_lossy().to_string(),
        "valid": validation.is_ok(),
        "validationError": validation.err().unwrap_or_default()
    }))
}

fn start_service(shared: &Shared, payload: &Value) -> Reply {
    {
        let mut state = lock_state(shared);
        if let Some(busy) = state.busy.clone() {
            return Reply::err("busy", busy_message(&busy));
        }
        state.busy = Some("start".to_string());
    }
    let reply = start_service_inner(shared, payload);
    lock_state(shared).busy = None;
    reply
}

fn start_service_inner(shared: &Shared, payload: &Value) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    if let Err(error) = config.validate(true) {
        return Reply::err("invalid", error);
    }
    let models = config::models_for_root(&config.root);
    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = models;
    }
    if let Err(error) = config.save() {
        return Reply::err("io", format!("保存配置失败：{error}"));
    }

    let port = config.port_number().unwrap_or(0);
    let fresh = health::probe(port);
    lock_state(shared).health = fresh.clone();
    if fresh.is_basalt() {
        let loading = fresh.state == "loading";
        let message = format!(
            "检测到 Basalt 已在端口 {port} 运行{}，复用现有服务。",
            if loading { "（模型加载中）" } else { "" }
        );
        let mut state = lock_state(shared);
        state.log(&message);
        return Reply::ok(json!({ "attached": true, "message": message }));
    }

    let force = payload
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if fresh.tcp_open && !force {
        let listeners = process::list_listeners(port);
        let who = process::describe_listeners(&listeners);
        let with_who = if who.is_empty() {
            String::new()
        } else {
            format!("（监听进程：{who}）")
        };
        let message = if fresh.state == "other" {
            format!(
                "端口 {port} 上的 /health 不是 Basalt 响应{with_who}。\n\n如果它是转发到 Basalt 的代理，说明 Basalt 可能已在运行，请先取消并在浏览器确认；如果是其他程序占用，新服务会因端口冲突启动失败。\n\n仍要尝试启动吗？"
            )
        } else {
            format!("端口 {port} 已被监听{with_who}，但没有 HTTP 响应。\n\n仍要尝试启动吗？")
        };
        return Reply::err_data(
            "confirm_start",
            message,
            json!({ "listeners": listeners, "health": fresh }),
        );
    }

    let log_path = config::server_log_path();
    let spawn_result = process::spawn_serve(&config, &log_path);
    let mut state = lock_state(shared);
    match spawn_result {
        Ok(child) => {
            let pid = child.id();
            state.managed = Some(ManagedServer { child, pid });
            state.exit_notified = false;
            state.stop_requested = false;
            state.last_exit = None;
            state.log("------------------------------------------------------------");
            state.log(&format!("已启动（PID {pid}）："));
            state.log(&config.display_command());
            state.log(&format!("控制台日志：{}", log_path.display()));
            state.log("模型加载需要一些时间，状态变为“服务运行中”后控制台会自动嵌入。");
            state.refresh_log_tail();
            Reply::ok(json!({ "pid": pid, "message": "已启动服务，正在等待模型就绪。" }))
        }
        Err(error) => {
            let message = format!("启动失败：{error}");
            state.log(&message);
            Reply::err("io", message)
        }
    }
}

fn stop_service(shared: &Shared, payload: &Value) -> Reply {
    {
        let state = lock_state(shared);
        if let Some(busy) = state.busy.as_deref() {
            if busy == "start" || busy == "update" {
                return Reply::err("busy", busy_message(busy));
            }
        }
    }

    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(_) => lock_state(shared).config.clone(),
    };
    let force = payload
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = config.port_number().unwrap_or(0);
    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = config::models_for_root(&config.root);
        let _ = config.save();
        state.poll_managed_exit();
    }

    let managed_pid = {
        let mut state = lock_state(shared);
        state.poll_managed_exit();
        state.managed.as_ref().map(|server| server.pid)
    };
    if let Some(pid) = managed_pid {
        {
            let mut state = lock_state(shared);
            state.log(&format!("正在停止本工具启动的服务进程树（根 PID {pid}）…"));
            state.stop_requested = true;
        }
        let result = process::kill_process_tree(pid);
        let mut state = lock_state(shared);
        match result {
            Ok(_) => {
                state.log("已发送结束指令（taskkill /T /F）。");
                Reply::ok(json!({
                    "pid": pid,
                    "message": "已发送停止指令，正在结束后台服务。"
                }))
            }
            Err(error) => {
                state.stop_requested = false;
                let message = format!("停止服务失败：{error}");
                state.log(&message);
                Reply::err("io", message)
            }
        }
    } else {
        stop_external_or_report(shared, &config, port, force)
    }
}

fn stop_external_or_report(shared: &Shared, config: &AppConfig, port: u16, force: bool) -> Reply {
    let fresh = health::probe(port);
    lock_state(shared).health = fresh.clone();
    let listeners = process::list_listeners(port);
    let who = process::describe_listeners(&listeners);

    if fresh.is_basalt() {
        let Some(candidate) = process::find_external_basalt(port) else {
            let message = if listeners.is_empty() {
                format!(
                    "端口 {port} 有 Basalt 健康响应，但没有找到可确认的 Basalt/Python 监听进程，已跳过停止。"
                )
            } else {
                format!(
                    "端口 {port} 的监听进程是 {who}，但没有匹配到可停止的 Basalt 服务进程。\n\n为避免误杀（例如 node 代理），本工具不会结束它。\n如果 Basalt 是在终端窗口里启动的，请在该窗口按 Ctrl+C 或关闭该窗口。"
                )
            };
            lock_state(shared).log(&message);
            return Reply::ok(json!({ "message": message, "skipped": true }));
        };

        let kill_pid = process::external_kill_pid(&candidate);
        if !force {
            let message = format!(
                "检测到一个不是由本工具启动的 Basalt 服务：\n\n{}（监听 {}，{}）\n\n将结束该进程（PID {}）及其全部子进程。\n确定停止吗？",
                candidate.description(),
                candidate.address,
                config.model,
                kill_pid
            );
            return Reply::err_data(
                "confirm_stop",
                message,
                json!({
                    "pid": kill_pid,
                    "listenerPid": candidate.pid,
                    "name": candidate.name,
                    "address": candidate.address
                }),
            );
        }

        {
            let mut state = lock_state(shared);
            state.log(&format!(
                "正在停止外部 Basalt 服务（PID {kill_pid}）及其进程树…"
            ));
        }
        let result = process::kill_process_tree(kill_pid);
        let mut state = lock_state(shared);
        match result {
            Ok(_) => {
                state.log("已发送结束指令。");
                Reply::ok(json!({
                    "pid": kill_pid,
                    "message": "已发送停止指令，已结束外部 Basalt 服务。"
                }))
            }
            Err(error) => {
                let message = format!("停止外部 Basalt 服务失败：{error}");
                state.log(&message);
                Reply::err("io", message)
            }
        }
    } else {
        let message = if listeners.is_empty() {
            "没有检测到运行中的 Basalt 服务或端口监听。".to_string()
        } else {
            format!("端口 {port} 由 {who} 占用，但未匹配到 Basalt 服务，跳过停止以免误杀。")
        };
        lock_state(shared).log(&message);
        Reply::ok(json!({ "message": message, "skipped": true }))
    }
}

fn run_doctor(shared: &Shared, payload: &Value) -> Reply {
    {
        let mut state = lock_state(shared);
        if let Some(busy) = state.busy.clone() {
            return Reply::err("busy", busy_message(&busy));
        }
        state.busy = Some("doctor".to_string());
    }
    let reply = run_doctor_inner(shared, payload);
    lock_state(shared).busy = None;
    reply
}

fn run_doctor_inner(shared: &Shared, payload: &Value) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    if let Err(error) = config.validate(true) {
        return Reply::err("invalid", error);
    }
    let models = config::models_for_root(&config.root);
    {
        let mut state = lock_state(shared);
        state.config = config.clone();
        state.models = models;
        state.last_doctor = None;
        state.log("------------------------------------------------------------");
        state.log(&format!("执行 doctor 预检：{}", config.doctor_command()));
    }
    if let Err(error) = config.save() {
        return Reply::err("io", format!("保存配置失败：{error}"));
    }

    match process::run_doctor(&config) {
        Ok(result) => {
            let mut state = lock_state(shared);
            state.log(&result.output);
            state.last_doctor = Some(result.clone());
            state.refresh_log_tail();
            Reply::ok(json!({ "doctor": result }))
        }
        Err(error) => {
            let message = format!("doctor 执行失败：{error}");
            lock_state(shared).log(&message);
            Reply::err("io", message)
        }
    }
}

fn busy_message(busy: &str) -> String {
    match busy {
        "doctor" => "正在执行 doctor 预检，请等待完成。".to_string(),
        "start" => "正在启动服务，请稍候。".to_string(),
        "stop" => "正在停止服务，请稍候。".to_string(),
        "update" => "正在检查或更新 Basalt，请稍候。".to_string(),
        _ => "上一个操作尚未完成，请稍候。".to_string(),
    }
}

fn check_basalt_update(shared: &Shared, payload: &Value) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    {
        let mut state = lock_state(shared);
        if let Some(busy) = state.busy.clone() {
            return Reply::err("busy", busy_message(&busy));
        }
        state.busy = Some("update".to_string());
        state.config = config.clone();
        state.models = config::models_for_root(&config.root);
        state.basalt_update.phase = "checking".to_string();
        state.basalt_update.progress_percent = None;
        state.basalt_update.error = None;
        state.basalt_update.message = "正在检查 Basalt 官方最新版本…".to_string();
    }
    if let Err(error) = config.save() {
        let message = format!("保存配置失败：{error}");
        let mut state = lock_state(shared);
        state.busy = None;
        state.basalt_update_plan = None;
        state.basalt_update.available = false;
        state.basalt_update.phase = "error".to_string();
        state.basalt_update.error = Some(message.clone());
        state.basalt_update.message = message.clone();
        return Reply::err("io", message);
    }

    let root_path = config.root.trim().to_string();
    let result = updater::check_for_update(Path::new(&root_path), &config.update_proxy);
    let mut state = lock_state(shared);
    state.busy = None;
    match result {
        Ok(check) => {
            let view = UpdateView::from_check(&check);
            state.log(&format!(
                "Basalt 更新检查：当前 v{}，官方最新 v{}。",
                check.current_version, check.latest_version
            ));
            state.basalt_update_plan = if check.available { Some(check) } else { None };
            state.basalt_update = view.clone();
            Reply::ok(json!({ "update": view }))
        }
        Err(error) => {
            let message = format!("检查更新失败：{error}");
            state.basalt_update_plan = None;
            state.basalt_update.available = false;
            state.basalt_update.phase = "error".to_string();
            state.basalt_update.progress_percent = None;
            state.basalt_update.error = Some(error.clone());
            state.basalt_update.message = message.clone();
            state.log(&message);
            Reply::err("update_check_failed", error)
        }
    }
}

fn install_basalt_update(shared: &Shared, payload: &Value) -> Reply {
    let config = match parse_config_payload(payload) {
        Ok(config) => config,
        Err(error) => return Reply::err("invalid_config", error),
    };
    {
        let mut state = lock_state(shared);
        if let Some(busy) = state.busy.clone() {
            return Reply::err("busy", busy_message(&busy));
        }
        if state.basalt_update_plan.is_none() || !state.basalt_update.available {
            return Reply::err(
                "update_not_checked",
                "请先点击“检查更新”，确认有可用的 Basalt 新版本。",
            );
        }
        state.busy = Some("update".to_string());
        state.config = config.clone();
        state.models = config::models_for_root(&config.root);
        state.basalt_update.phase = "checking".to_string();
        state.basalt_update.progress_percent = None;
        state.basalt_update.error = None;
        state.basalt_update.message = "正在确认官方最新版本…".to_string();
    }
    let reply = install_basalt_update_inner(shared, &config);
    lock_state(shared).busy = None;
    reply
}

fn install_basalt_update_inner(shared: &Shared, config: &AppConfig) -> Reply {
    let root_path = config.root.trim().to_string();
    let root = Path::new(&root_path);
    if root_path.is_empty() || !root.join("bin").join("basalt.exe").is_file() {
        let message = "找不到 Basalt 引擎，请检查 Basalt 安装目录。".to_string();
        let mut state = lock_state(shared);
        state.basalt_update_plan = None;
        state.basalt_update.available = false;
        state.basalt_update.phase = "error".to_string();
        state.basalt_update.error = Some(message.clone());
        state.basalt_update.message = message.clone();
        return Reply::err("invalid", message);
    }
    if let Err(error) = config.save() {
        let message = format!("保存配置失败：{error}");
        let mut state = lock_state(shared);
        state.basalt_update.phase = "error".to_string();
        state.basalt_update.error = Some(message.clone());
        state.basalt_update.message = message.clone();
        return Reply::err("io", message);
    }

    let port = config.port_number().unwrap_or(0);
    let fresh = health::probe(port);
    let managed = {
        let mut state = lock_state(shared);
        state.health = fresh.clone();
        state.managed.is_some()
    };
    if managed || fresh.is_basalt() {
        let message = "请先停止 Basalt 服务，再点击“更新 Basalt”。".to_string();
        let mut state = lock_state(shared);
        state.basalt_update.available = true;
        state.basalt_update.phase = "available".to_string();
        state.basalt_update.progress_percent = None;
        state.basalt_update.error = None;
        state.basalt_update.message = message.clone();
        return Reply::err("service_running", message);
    }

    let check = match updater::check_for_update(root, &config.update_proxy) {
        Ok(check) => check,
        Err(error) => {
            let message = format!("检查更新失败：{error}");
            let mut state = lock_state(shared);
            state.basalt_update_plan = None;
            state.basalt_update.available = false;
            state.basalt_update.phase = "error".to_string();
            state.basalt_update.progress_percent = None;
            state.basalt_update.error = Some(error.clone());
            state.basalt_update.message = message.clone();
            state.log(&message);
            return Reply::err("update_check_failed", error);
        }
    };
    if !check.available {
        let view = UpdateView::from_check(&check);
        let message = format!("当前已是最新版本 v{}。", check.current_version);
        let mut state = lock_state(shared);
        state.log(&message);
        state.basalt_update_plan = None;
        state.basalt_update = view;
        state.basalt_update.phase = "up_to_date".to_string();
        state.basalt_update.message = message.clone();
        return Reply::err("up_to_date", message);
    }

    {
        let mut state = lock_state(shared);
        state.basalt_update_plan = Some(check.clone());
        state.basalt_update = UpdateView::from_check(&check);
        state.basalt_update.phase = "checking".to_string();
        state.basalt_update.progress_percent = None;
        state.basalt_update.message = format!("正在准备更新到 v{}…", check.latest_version);
    }

    let mut progress = |stage: UpdateProgress| {
        let mut state = lock_state(shared);
        apply_update_progress(&mut state.basalt_update, stage);
    };
    let result = updater::install_update(root, &check, &config.update_proxy, &mut progress);

    match result {
        Ok(()) => {
            let mut state = lock_state(shared);
            let message = format!("Basalt 已更新到 v{}。", check.latest_version);
            state.basalt_update_plan = None;
            state.basalt_update.phase = "done".to_string();
            state.basalt_update.available = false;
            state.basalt_update.current_version = Some(check.latest_version.clone());
            state.basalt_update.latest_version = Some(check.latest_version.clone());
            state.basalt_update.latest_tag = Some(check.latest_tag.clone());
            state.basalt_update.progress_percent = None;
            state.basalt_update.error = None;
            state.basalt_update.message = message.clone();
            state.log(&format!(
                "Basalt 更新完成：v{} → v{}。",
                check.current_version, check.latest_version
            ));
            let view = state.basalt_update.clone();
            Reply::ok(json!({ "update": view, "message": message }))
        }
        Err(error) => {
            let message = if error.starts_with("更新失败") {
                error.clone()
            } else {
                format!("更新失败：{error}")
            };
            let mut state = lock_state(shared);
            state.basalt_update.phase = "error".to_string();
            state.basalt_update.progress_percent = None;
            state.basalt_update.error = Some(error);
            state.basalt_update.message = message.clone();
            state.log(&message);
            Reply::err("update_failed", message)
        }
    }
}

fn apply_update_progress(view: &mut UpdateView, progress: UpdateProgress) {
    view.error = None;
    match progress {
        UpdateProgress::Downloading { downloaded, total } => {
            view.phase = "downloading".to_string();
            view.progress_percent = if total > 0 {
                Some((downloaded as f64 / total as f64 * 100.0).clamp(0.0, 100.0))
            } else {
                None
            };
            view.message = format!(
                "正在下载 Basalt 更新包：{:.1} / {:.1} MB",
                downloaded as f64 / 1_048_576.0,
                total as f64 / 1_048_576.0
            );
        }
        UpdateProgress::Verifying => {
            view.phase = "verifying".to_string();
            view.progress_percent = None;
            view.message = "正在校验更新包的 SHA-256…".to_string();
        }
        UpdateProgress::Extracting => {
            view.phase = "extracting".to_string();
            view.progress_percent = None;
            view.message = "正在解压官方更新包…".to_string();
        }
        UpdateProgress::Installing => {
            view.phase = "installing".to_string();
            view.progress_percent = None;
            view.message = "正在备份旧文件并安装新的 Basalt 程序文件…".to_string();
        }
        UpdateProgress::SyncingDependencies => {
            view.phase = "dependencies".to_string();
            view.progress_percent = None;
            view.message = "正在更新 Python 环境（uv sync --frozen）…".to_string();
        }
        UpdateProgress::VerifyingVersion => {
            view.phase = "finalizing".to_string();
            view.progress_percent = None;
            view.message = "正在核验更新后的 Basalt 版本…".to_string();
        }
        UpdateProgress::CleaningUp => {
            view.phase = "cleaning".to_string();
            view.progress_percent = None;
            view.message = "正在清理旧的程序文件…".to_string();
        }
    }
}

fn open_browser(shared: &Shared, payload: &Value) -> Reply {
    let config =
        parse_config_payload(payload).unwrap_or_else(|_| lock_state(shared).config.clone());
    let port = config.port_number().unwrap_or(8080);
    let url = health::url_for(port);
    match open::that_detached(&url) {
        Ok(_) => Reply::ok(json!({ "url": url })),
        Err(error) => Reply::err("io", format!("打开浏览器失败：{error}\n地址：{url}")),
    }
}

fn open_console_log() -> Reply {
    let path = config::server_log_path();
    if !path.is_file() {
        return Reply::err(
            "not_found",
            format!(
                "还没有控制台日志文件：\n{}\n\n点“启动服务”后会自动生成。",
                path.display()
            ),
        );
    }
    match std::process::Command::new("notepad.exe").arg(&path).spawn() {
        Ok(_) => Reply::ok(json!({ "path": path.to_string_lossy() })),
        Err(error) => Reply::err("io", format!("打开日志失败：{error}")),
    }
}

fn open_engine_log_dir() -> Reply {
    let dir = config::engine_log_dir();
    if !dir.is_dir() {
        return Reply::err(
            "not_found",
            format!(
                "引擎日志目录尚未生成：\n{}\n\n成功启动过一次模型后才会出现（里面是 engine.log）。",
                dir.display()
            ),
        );
    }
    match open::that_detached(&dir) {
        Ok(_) => Reply::ok(json!({ "path": dir.to_string_lossy() })),
        Err(error) => Reply::err("io", format!("打开目录失败：{error}")),
    }
}

/// 给命令行 `--check-env` 用的摘要，不启动界面。
pub fn environment_summary(config: &AppConfig) -> Vec<String> {
    let port = config.port_number().unwrap_or(0);
    let health = health::probe(port);
    let legacy_name = match health.state.as_str() {
        "ready" => "BasaltReady",
        "loading" => "BasaltLoading",
        "other" => "OtherService",
        _ => "NoResponse",
    };
    let mut lines = vec![
        format!("Command: {}", config.display_command()),
        format!("Health: {legacy_name}"),
    ];
    if !health.detail.is_empty() {
        lines.push(format!("HealthBody: {}", health.detail));
    }
    if let Some(listener) = process::find_external_basalt(port) {
        lines.push(format!("ExternalBasaltLauncherPid: {}", listener.pid));
        lines.push(format!("Process: {} | {}", listener.name, listener.address));
    } else {
        lines.push("ExternalBasaltLauncherPid: 0".to_string());
    }
    lines
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::process::Command as ProcessCommand;
    use std::time::{Duration, Instant};

    struct KillGuard(Option<u32>);

    impl Drop for KillGuard {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                let _ = process::kill_process_tree(pid);
            }
        }
    }

    fn free_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    fn wait_until(label: &str, timeout: Duration, mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            thread::sleep(Duration::from_millis(80));
        }
        panic!("timed out waiting for {label}");
    }

    fn pid_exists(pid: u32) -> bool {
        let output = ProcessCommand::new("tasklist.exe")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .expect("run tasklist");
        let text = String::from_utf8_lossy(&output.stdout);
        text.contains(&format!("\"{pid}\""))
    }

    fn compile_fake_engine(root: &Path) -> PathBuf {
        let exe = root.join("bin").join("basalt.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::create_dir_all(root.join("models")).unwrap();
        fs::write(root.join("models").join("fake.basalt"), b"fake model").unwrap();
        let link_temp = root.join(".link-temp");
        fs::create_dir_all(&link_temp).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("fake_basalt.rs");
        let compiled = ProcessCommand::new("rustc")
            .arg("--edition=2021")
            .arg("-C")
            .arg("opt-level=0")
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .env("TMP", &link_temp)
            .env("TEMP", &link_temp)
            .status()
            .expect("run rustc for fake engine");
        assert!(compiled.success(), "fake engine did not compile");
        exe
    }

    fn refresh_state(shared: &Shared, port: u16) -> HealthInfo {
        let probe = health::probe(port);
        let mut state = lock_state(shared);
        state.health = probe.clone();
        state.poll_managed_exit();
        state.refresh_log_tail();
        probe
    }

    #[test]
    fn start_doctor_stop_lifecycle_with_fake_engine() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-temp");
        fs::create_dir_all(&base).unwrap();
        let fixture = tempfile::Builder::new()
            .prefix("lifecycle-")
            .tempdir_in(&base)
            .unwrap();
        let root = fixture.path().to_path_buf();
        compile_fake_engine(&root);
        let port = free_port();
        let config = AppConfig {
            root: root.to_string_lossy().to_string(),
            model: root
                .join("models")
                .join("fake.basalt")
                .to_string_lossy()
                .to_string(),
            context: "8192".to_string(),
            kv: "int8".to_string(),
            extra: "--fake-extra value".to_string(),
            spec: String::new(),
            kv_resident: String::new(),
            vram_reserve_mib: String::new(),
            ram_reserve_mib: String::new(),
            port: port.to_string(),
            update_proxy: String::new(),
        };
        let shared = Arc::new(Mutex::new(AppState::new(config.clone())));

        let doctor_reply = dispatch(&shared, "run_doctor", &json!({ "config": config }));
        assert!(doctor_reply.ok, "doctor failed: {:?}", doctor_reply.error);
        assert_eq!(
            doctor_reply
                .data
                .get("doctor")
                .and_then(|d| d.get("success")),
            Some(&Value::Bool(true))
        );
        let doctor_output = doctor_reply
            .data
            .get("doctor")
            .and_then(|d| d.get("output"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert!(doctor_output.contains("fake doctor: driver ok"));
        assert!(doctor_output.contains("fake doctor: stderr marker"));
        assert!(lock_state(&shared).busy.is_none());

        let start_reply = dispatch(&shared, "start_service", &json!({ "config": config }));
        assert!(start_reply.ok, "start failed: {:?}", start_reply.error);
        let pid = start_reply
            .data
            .get("pid")
            .and_then(Value::as_u64)
            .expect("start reply has pid") as u32;
        let mut guard = KillGuard(Some(pid));
        assert!(pid_exists(pid), "fake engine process should be running");

        let deadline = Instant::now() + Duration::from_secs(12);
        let mut probe = HealthInfo::offline(port);
        let mut saw_loading = false;
        while Instant::now() < deadline {
            probe = refresh_state(&shared, port);
            if probe.state == "loading" {
                saw_loading = true;
            }
            if probe.state == "ready" {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            probe.state,
            "ready",
            "fake engine did not become ready; last={:?}; log={}",
            probe,
            lock_state(&shared).service_log_tail
        );
        assert!(saw_loading, "health should expose loading before ready");
        let state_snapshot = lock_state(&shared).snapshot();
        assert!(state_snapshot.managed);
        assert_eq!(state_snapshot.managed_pid, Some(pid));
        assert!(state_snapshot
            .service_log_tail
            .contains("fake basalt serve started"));
        assert!(state_snapshot
            .service_log_tail
            .contains("fake basalt stderr marker"));
        assert_eq!(probe.model.as_deref(), Some("Fake Basalt"));

        let child_pid_path = root.join("fake-child.pid");
        wait_until("fake child pid file", Duration::from_secs(4), || {
            child_pid_path.is_file()
        });
        let child_pid = fs::read_to_string(&child_pid_path)
            .unwrap()
            .trim()
            .parse::<u32>()
            .unwrap();
        assert!(
            pid_exists(child_pid),
            "fake engine child (PID {child_pid}) should be running before stop"
        );

        let stop_reply = dispatch(&shared, "stop_service", &json!({ "config": config }));
        assert!(stop_reply.ok, "stop failed: {:?}", stop_reply.error);

        wait_until(
            "fake engine and child to exit",
            Duration::from_secs(8),
            || {
                let current = refresh_state(&shared, port);
                current.state == "offline"
                    && lock_state(&shared).managed.is_none()
                    && !pid_exists(pid)
                    && !pid_exists(child_pid)
            },
        );
        guard.0 = None;
        let final_state = lock_state(&shared).snapshot();
        assert!(
            final_state.last_exit.is_none(),
            "intentional stop is not a failure"
        );
        assert!(final_state
            .launcher_log
            .iter()
            .any(|line| line.contains("服务已停止")));
    }
}
