#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod dialogs;
mod health;
mod process;
mod telemetry;
mod ui_server;
mod updater;

use app::{AppState, UserEvent};
use config::AppConfig;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, Theme, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--self-test") => {
            let Some(report_path) = args.get(1) else {
                attach_parent_console_if_needed();
                eprintln!("用法：BasaltSimpleLauncher.exe --self-test <report.json>");
                std::process::exit(2);
            };
            if let Err(error) = run_gui(Some(PathBuf::from(report_path))) {
                let message = format!("自检启动失败：{error}");
                eprintln!("{message}");
                let report = json!({
                    "ok": false,
                    "reason": message,
                    "appVersion": app::APP_VERSION
                });
                let _ = std::fs::write(
                    report_path,
                    serde_json::to_string_pretty(&report).unwrap_or_default(),
                );
                std::process::exit(2);
            }
            return;
        }
        Some("--print-command") => {
            attach_parent_console_if_needed();
            let cfg = config::load_config();
            println!("{}", cfg.display_command());
            println!("LogFile: {}", config::server_log_path().display());
            return;
        }
        Some("--check-env") => {
            attach_parent_console_if_needed();
            let cfg = config::load_config();
            for line in app::environment_summary(&cfg) {
                println!("{line}");
            }
            return;
        }
        Some("--telemetry") => {
            attach_parent_console_if_needed();
            let cfg = config::load_config();
            let mut collector = telemetry::TelemetryCollector::new();
            let _ = collector.sample(&cfg.root);
            std::thread::sleep(Duration::from_millis(450));
            let sample = collector.sample(&cfg.root);
            println!(
                "{}",
                serde_json::to_string_pretty(&sample).unwrap_or_default()
            );
            return;
        }
        Some("--update-basalt") => {
            attach_parent_console_if_needed();
            let cfg = config::load_config();
            let root = PathBuf::from(cfg.root.trim());
            let port = cfg.port_number().unwrap_or(0);
            if health::probe(port).is_basalt() {
                eprintln!("Basalt 正在端口 {port} 上运行，请先停止服务再更新。");
                std::process::exit(1);
            }
            let check = match updater::check_for_update(&root, &cfg.update_proxy) {
                Ok(check) => check,
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            };
            println!("当前版本：v{}", check.current_version);
            println!("官方最新：v{}", check.latest_version);
            if !check.available {
                println!("已经是最新版本，无需更新。");
                return;
            }
            println!("开始更新到 v{}…", check.latest_version);
            let mut last_percent = -1i32;
            let mut progress = |stage: updater::UpdateProgress| match stage {
                updater::UpdateProgress::Downloading { downloaded, total } => {
                    let percent = if total > 0 {
                        (downloaded as f64 / total as f64 * 100.0).round() as i32
                    } else {
                        0
                    };
                    if percent != last_percent {
                        last_percent = percent;
                        println!("下载更新包：{percent}%");
                    }
                }
                updater::UpdateProgress::Verifying => println!("校验 SHA-256…"),
                updater::UpdateProgress::Extracting => println!("解压更新包…"),
                updater::UpdateProgress::Installing => println!("安装新的程序文件…"),
                updater::UpdateProgress::SyncingDependencies => {
                    println!("更新 Python 环境（uv sync）…")
                }
                updater::UpdateProgress::VerifyingVersion => println!("核验新版本…"),
                updater::UpdateProgress::CleaningUp => println!("清理旧的程序文件…"),
            };
            match updater::install_update(&root, &check, &cfg.update_proxy, &mut progress) {
                Ok(()) => println!("Basalt 已更新到 v{}。", check.latest_version),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--version") => {
            attach_parent_console_if_needed();
            println!("basalt-desktop {}", app::APP_VERSION);
            return;
        }
        Some("--help") | Some("-h") => {
            attach_parent_console_if_needed();
            print_help();
            return;
        }
        Some(arg) if arg.starts_with('-') => {
            attach_parent_console_if_needed();
            eprintln!("未知参数：{arg}\n");
            print_help();
            std::process::exit(2);
        }
        _ => {}
    }

    if let Err(error) = run_gui(None) {
        let message = format!("Basalt 桌面启动器无法启动：\n\n{error}");
        dialogs::show_error("Basalt 桌面启动器", &message);
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn run_gui(self_test_report: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = AppConfig::load_from(&config::config_path());
    let expected_frame_url = format!("http://127.0.0.1:{}/", cfg.port_number().unwrap_or(0));
    let shared = Arc::new(Mutex::new(AppState::new(cfg)));
    let ui_url = ui_server::start()?;
    let allowed_origin = ui_url.trim_end_matches('/').to_string();
    let is_self_test = self_test_report.is_some();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut window_builder = WindowBuilder::new()
        .with_title("Basalt 桌面启动器")
        .with_inner_size(LogicalSize::new(1460.0, 920.0))
        .with_min_inner_size(LogicalSize::new(1040.0, 680.0))
        .with_theme(Some(Theme::Dark))
        .with_window_icon(make_icon());
    if is_self_test {
        window_builder = window_builder.with_visible(false);
    }
    let window = window_builder.build(&event_loop)?;
    if !is_self_test {
        center_window(&window);
    }

    let ipc_shared = shared.clone();
    let ipc_proxy = proxy.clone();
    let navigation_origin = allowed_origin.clone();
    let (self_test_tx, self_test_rx) = mpsc::channel::<String>();
    let mut self_test = self_test_report.map(|report_path| SelfTestContext {
        report_path,
        started: Instant::now(),
        last_request: Instant::now(),
        tx: self_test_tx,
        rx: self_test_rx,
        probes: 0,
        last: Value::Null,
        expected_frame_url,
    });

    let mut webview_data_dir = config::webview_data_dir();
    if is_self_test {
        // Keep the hidden self-test independent from a visible launcher that may be using the main profile.
        webview_data_dir.set_file_name("WebView2SelfTest");
    }
    let _ = std::fs::create_dir_all(&webview_data_dir);
    let mut web_context = WebContext::new(Some(webview_data_dir));
    let mut webview_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(ui_url)
        .with_ipc_handler(move |request| {
            let body = request.body().clone();
            let shared = ipc_shared.clone();
            let proxy = ipc_proxy.clone();
            std::thread::spawn(move || app::handle_ipc(&shared, &proxy, &body));
        })
        .with_navigation_handler(move |url| {
            if url == "about:blank"
                || url == navigation_origin
                || url.starts_with(&format!("{navigation_origin}/"))
                || url.starts_with(&format!("{navigation_origin}?"))
            {
                true
            } else {
                open_external_url(&url);
                false
            }
        })
        .with_new_window_req_handler(|url, _features| {
            open_external_url(&url);
            NewWindowResponse::Deny
        });
    if is_self_test {
        webview_builder = webview_builder.with_initialization_script(SELF_TEST_INIT_SCRIPT);
    }
    let webview = webview_builder.build(&window)?;

    app::start_monitor(shared.clone(), proxy.clone());
    if self_test.is_some() {
        let tick_proxy = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(350));
            if tick_proxy.send_event(UserEvent::SelfTestTick).is_err() {
                break;
            }
        });
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Eval(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::SelfTestTick) => {
                let Some(context) = self_test.as_mut() else {
                    return;
                };
                while let Ok(raw) = context.rx.try_recv() {
                    let parsed = parse_probe_result(&raw);
                    context.last = parsed.clone();
                    context.probes += 1;
                    if self_test_success(&parsed, &context.expected_frame_url) {
                        finish_self_test(context, true, "embedded console ready");
                    }
                    let page_complete =
                        parsed.get("readyState").and_then(Value::as_str) == Some("complete");
                    let has_errors = parsed
                        .get("errors")
                        .and_then(Value::as_array)
                        .map(|errors| !errors.is_empty())
                        .unwrap_or(false);
                    if page_complete
                        && has_errors
                        && context.started.elapsed() > Duration::from_secs(3)
                    {
                        finish_self_test(
                            context,
                            false,
                            "WebView page reported script or CSP errors",
                        );
                    }
                }
                if context.started.elapsed() >= Duration::from_secs(25) {
                    finish_self_test(context, false, "timed out waiting for embedded console");
                }
                if context.last_request.elapsed() >= Duration::from_millis(250) {
                    context.last_request = Instant::now();
                    let tx = context.tx.clone();
                    let _ = webview.evaluate_script_with_callback(SELF_TEST_PROBE, move |result| {
                        let _ = tx.send(result);
                    });
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let updating = shared
                    .lock()
                    .map(|state| state.update_in_progress())
                    .unwrap_or(false);
                if updating {
                    let _ = webview.evaluate_script(
                        "window.dispatchEvent(new Event('basalt-update-close-blocked'));",
                    );
                    *control_flow = ControlFlow::Wait;
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}

struct SelfTestContext {
    report_path: PathBuf,
    started: Instant,
    last_request: Instant,
    tx: mpsc::Sender<String>,
    rx: mpsc::Receiver<String>,
    probes: u32,
    last: Value,
    expected_frame_url: String,
}

const SELF_TEST_INIT_SCRIPT: &str = r#"
(() => {
  window.__selfTestErrors = [];
  window.addEventListener('error', (event) => {
    const message = event && (event.message || (event.error && event.error.message));
    window.__selfTestErrors.push(String(message || 'script error'));
  });
  window.addEventListener('unhandledrejection', (event) => {
    window.__selfTestErrors.push('unhandledrejection: ' + String(event.reason));
  });
  window.addEventListener('securitypolicyviolation', (event) => {
    window.__selfTestErrors.push('csp: ' + event.violatedDirective + ' ' + event.blockedURI);
  });
})();
"#;

const SELF_TEST_PROBE: &str = r#"
JSON.stringify((() => {
  const shell = document.getElementById('consoleShell');
  const frame = document.getElementById('consoleFrame');
  const text = (id) => {
    const element = document.getElementById(id);
    return element ? (element.textContent || '') : '';
  };
  return {
    href: location.href,
    origin: location.origin,
    protocol: location.protocol,
    readyState: document.readyState,
    status: text('statusText'),
    model: text('footerModel'),
    consoleTitle: text('consoleTitle'),
    live: !!(shell && shell.classList.contains('is-live')),
    frameSrc: frame ? (frame.getAttribute('src') || '') : '',
    frameTitle: frame ? (frame.getAttribute('title') || '') : '',
    monitorUpdated: text('monitorUpdated'),
    cpuModel: text('cpuModel'),
    cpuUsage: text('cpuUsage'),
    memoryUsage: text('memoryUsage'),
    gpuCount: (document.getElementById('gpuCards') || { children: [] }).children.length,
    monitorReady: text('monitorUpdated').startsWith('更新于')
      && text('cpuUsage') !== '--'
      && text('memoryUsage') !== '--'
      && text('cpuModel') !== '' && text('cpuModel') !== '等待采样…',
    errors: window.__selfTestErrors || []
  };
})())
"#;

fn parse_probe_result(raw: &str) -> Value {
    let outer = serde_json::from_str::<Value>(raw).unwrap_or(Value::Null);
    match outer {
        Value::String(inner) => {
            serde_json::from_str::<Value>(&inner).unwrap_or(Value::String(inner))
        }
        other => other,
    }
}

fn self_test_success(value: &Value, expected_frame_url: &str) -> bool {
    let error_free = value
        .get("errors")
        .and_then(Value::as_array)
        .map(|errors| errors.is_empty())
        .unwrap_or(false);
    value.get("readyState").and_then(Value::as_str) == Some("complete")
        && value.get("status").and_then(Value::as_str) == Some("服务运行中")
        && value.get("live").and_then(Value::as_bool) == Some(true)
        && value.get("frameSrc").and_then(Value::as_str) == Some(expected_frame_url)
        && value
            .get("origin")
            .and_then(Value::as_str)
            .map(|origin| origin.starts_with("http://127.0.0.1:"))
            .unwrap_or(false)
        && value.get("monitorReady").and_then(Value::as_bool) == Some(true)
        && error_free
}

fn finish_self_test(context: &SelfTestContext, ok: bool, reason: &str) -> ! {
    let report = json!({
        "ok": ok,
        "reason": reason,
        "appVersion": app::APP_VERSION,
        "expectedFrameUrl": context.expected_frame_url,
        "probeCount": context.probes,
        "elapsedMs": context.started.elapsed().as_millis(),
        "result": context.last
    });
    if let Some(parent) = context.report_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match serde_json::to_string_pretty(&report) {
        Ok(text) => {
            if let Err(error) = std::fs::write(&context.report_path, text) {
                eprintln!("无法写入自检报告：{error}");
            }
        }
        Err(error) => eprintln!("无法序列化自检报告：{error}"),
    }
    std::process::exit(if ok { 0 } else { 2 });
}

fn open_external_url(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        let _ = open::that_detached(url);
    }
}

fn center_window(window: &tao::window::Window) {
    let Some(monitor) = window.current_monitor() else {
        return;
    };
    let monitor_size = monitor.size();
    let monitor_position = monitor.position();
    let window_size = window.outer_size();
    let x = monitor_position.x + (monitor_size.width as i32 - window_size.width as i32).max(0) / 2;
    let y =
        monitor_position.y + (monitor_size.height as i32 - window_size.height as i32).max(0) / 2;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

/// 运行时绘制一个 64×64 的深色圆角图标，中央是 Basalt 的暖橙色圆点。
fn make_icon() -> Option<Icon> {
    const SIZE: u32 = 64;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    let center = (SIZE as f32 - 1.0) / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 - center;
            let fy = y as f32 - center;
            let radius = 13.0f32;
            let inside = if fx.abs() > center - radius && fy.abs() > center - radius {
                let corner_x = fx.abs() - (center - radius);
                let corner_y = fy.abs() - (center - radius);
                corner_x * corner_x + corner_y * corner_y <= radius * radius
            } else {
                true
            };
            if !inside {
                continue;
            }
            let index = ((y * SIZE + x) * 4) as usize;
            pixels[index] = 18;
            pixels[index + 1] = 23;
            pixels[index + 2] = 26;
            pixels[index + 3] = 255;

            let distance = (fx * fx + fy * fy).sqrt();
            if distance <= 15.0 {
                let edge = (distance / 15.0).clamp(0.0, 1.0);
                let glow = (1.0 - edge).powf(1.6);
                pixels[index] = (72.0 + 183.0 * glow) as u8;
                pixels[index + 1] = (42.0 + 113.0 * glow) as u8;
                pixels[index + 2] = (27.0 + 70.0 * glow) as u8;
            } else if distance <= 20.0 {
                let mix = (20.0 - distance) / 5.0;
                pixels[index] = (18.0 + 54.0 * mix) as u8;
                pixels[index + 1] = (23.0 + 37.0 * mix) as u8;
                pixels[index + 2] = (26.0 + 24.0 * mix) as u8;
            }
        }
    }
    Icon::from_rgba(pixels, SIZE, SIZE).ok()
}

fn print_help() {
    println!(
        "Basalt 桌面启动器 {}\n\n用法：\n  BasaltSimpleLauncher.exe              打开图形启动器并内嵌 8080 控制台\n  BasaltSimpleLauncher.exe --print-command  打印将要执行的 serve 命令与日志路径\n  BasaltSimpleLauncher.exe --check-env      打印健康检查与外部 Basalt 监听摘要\n  BasaltSimpleLauncher.exe --telemetry      打印一次系统 CPU / 内存 / GPU / 磁盘遥测 JSON\n  BasaltSimpleLauncher.exe --update-basalt  手动检查并更新 Basalt（需先停止服务）\n  BasaltSimpleLauncher.exe --self-test FILE 隐藏窗口验证 WebView2 IPC 与 8080 嵌页（要求服务就绪）\n  BasaltSimpleLauncher.exe --version\n  BasaltSimpleLauncher.exe --help\n\n配置位于 exe 同目录的 basalt-gui.ini（沿用旧版 Key=Value 格式）。\n关闭窗口不会停止服务；停止服务请在界面中操作。",
        app::APP_VERSION
    );
}

fn attach_parent_console_if_needed() {
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    let file_type = unsafe { GetFileType(handle) };
    if file_type == FILE_TYPE_UNKNOWN {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
