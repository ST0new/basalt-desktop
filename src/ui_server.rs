use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const INDEX_HTML: &str = include_str!("../ui/index.html");
const APP_CSS: &str = include_str!("../ui/app.css");
const APP_JS: &str = include_str!("../ui/app.js");
const FAVICON_SVG: &str = include_str!("../ui/favicon.svg");

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-src http://127.0.0.1:* http://localhost:*; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// 仅提供打包在 exe 内的三份静态资源，只绑定回环地址和系统分配的临时端口。
pub fn start() -> io::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    thread::spawn(move || loop {
        match listener.accept() {
            Ok((stream, _)) => {
                thread::spawn(move || {
                    let _ = stream.set_nonblocking(false);
                    let _ = serve_client(stream);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    });
    Ok(format!("http://127.0.0.1:{port}/"))
}

fn serve_client(mut stream: TcpStream) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(index) = request.windows(4).position(|window| window == b"\r\n\r\n") {
            break Some(index);
        }
        if request.len() > 64 * 1024 {
            break None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break None,
            Ok(read) => request.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break None;
            }
            Err(error) => return Err(error),
        }
    };
    let Some(header_end) = header_end else {
        return Ok(());
    };

    let head = String::from_utf8_lossy(&request[..header_end]);
    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let (status, content_type, body, head_only): (u16, &str, &[u8], bool) =
        if method != "GET" && method != "HEAD" {
            (
                405,
                "text/plain; charset=utf-8",
                b"Method Not Allowed",
                false,
            )
        } else {
            let head_only = method == "HEAD";
            match path {
                "/" | "/index.html" => (
                    200,
                    "text/html; charset=utf-8",
                    INDEX_HTML.as_bytes(),
                    head_only,
                ),
                "/app.css" => (
                    200,
                    "text/css; charset=utf-8",
                    APP_CSS.as_bytes(),
                    head_only,
                ),
                "/app.js" => (
                    200,
                    "text/javascript; charset=utf-8",
                    APP_JS.as_bytes(),
                    head_only,
                ),
                "/favicon.svg" => (
                    200,
                    "image/svg+xml; charset=utf-8",
                    FAVICON_SVG.as_bytes(),
                    head_only,
                ),
                _ => (
                    404,
                    "text/plain; charset=utf-8",
                    b"Not Found".as_slice(),
                    head_only,
                ),
            }
        };
    write_response(&mut stream, status, content_type, body, head_only)?;
    // 先发 FIN 再关闭句柄，避免客户端在 Windows 上偶发收到 ConnectionReset。
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    head_only: bool,
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: {CONTENT_SECURITY_POLICY}\r\nPermissions-Policy: clipboard-write=(self)\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(headers.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    let _ = stream.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn serves_only_embedded_assets_on_loopback() {
        let base = start().unwrap();
        let address = base
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        let mut stream = TcpStream::connect(&address).unwrap();
        stream
            .write_all(b"GET /app.js HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("Content-Security-Policy:"));
        assert!(response.contains("window.__basalt"));
        assert!(base.starts_with("http://127.0.0.1:"));
    }
}
