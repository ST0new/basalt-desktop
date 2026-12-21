use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|arg| arg == "--fake-child") {
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }

    let subcommand = args.get(1).map(String::as_str).unwrap_or("");
    if subcommand == "doctor" {
        println!("fake doctor: driver ok");
        println!("fake doctor: model ok");
        eprintln!("fake doctor: stderr marker");
        return;
    }
    if subcommand != "serve" {
        eprintln!("fake basalt: unknown subcommand {subcommand}");
        std::process::exit(2);
    }

    let port = value_after(&args, "--port")
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(18080);
    let exe = env::current_exe().expect("current exe");
    let root = exe
        .parent()
        .and_then(|bin| bin.parent())
        .expect("fixture root");

    let child = Command::new(&exe)
        .arg("--fake-child")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn fake child");
    let _ = fs::write(root.join("fake-child.pid"), child.id().to_string());

    println!("fake basalt serve started on port {port}");
    eprintln!("fake basalt stderr marker");
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();

    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind fake basalt port");
    let started = Instant::now();
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            break;
        };
        thread::spawn(move || handle_client(stream, started));
    }
    drop(child);
}

fn value_after<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn handle_client(mut stream: TcpStream, started: Instant) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let mut buffer = [0u8; 4096];
    let read = stream.read(&mut buffer).unwrap_or(0);
    let request = String::from_utf8_lossy(&buffer[..read]);
    let path = request
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");

    let (status, content_type, body) = if path == "/health" {
        let loaded = started.elapsed() >= Duration::from_millis(1400);
        let percent = if loaded { "null" } else { "50.0" };
        let message = if loaded {
            ""
        } else {
            "loading fake model weights"
        };
        let body = format!(
            "{{\"status\":\"ok\",\"service\":\"basalt\",\"loaded\":{loaded},\"loading\":{},\"model\":\"Fake Basalt\",\"percent\":{percent},\"message\":\"{message}\"}}",
            !loaded
        );
        let status = if loaded {
            "200 OK"
        } else {
            "503 Service Unavailable"
        };
        (status, "application/json; charset=utf-8", body)
    } else if path == "/" {
        let body = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Fake Basalt</title></head><body><h1 id=\"fake-console\">Fake Basalt Console</h1></body></html>".to_string();
        ("200 OK", "text/html; charset=utf-8", body)
    } else {
        ("404 Not Found", "text/plain; charset=utf-8", "not found".to_string())
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}
