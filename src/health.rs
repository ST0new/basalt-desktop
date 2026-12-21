use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthInfo {
    /// ready / loading / other / occupied / offline
    pub state: String,
    pub url: String,
    pub http_status: Option<u16>,
    pub tcp_open: bool,
    pub model: Option<String>,
    pub percent: Option<f64>,
    pub detail: String,
}

impl HealthInfo {
    pub fn offline(port: u16) -> Self {
        Self {
            state: "offline".to_string(),
            url: url_for(port),
            http_status: None,
            tcp_open: false,
            model: None,
            percent: None,
            detail: String::new(),
        }
    }

    pub fn is_basalt(&self) -> bool {
        self.state == "ready" || self.state == "loading"
    }
}

pub fn url_for(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

/// 只把 Basalt 自己的 `/health` 当作就绪依据，避免把同端口的其他 HTTP 服务误判为 Basalt。
pub fn probe(port: u16) -> HealthInfo {
    if port == 0 {
        return HealthInfo::offline(port);
    }

    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(900)) else {
        return HealthInfo::offline(port);
    };

    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(900)));
    let request = format!(
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nUser-Agent: basalt-desktop/{}\r\nConnection: close\r\n\r\n",
        env!("CARGO_PKG_VERSION")
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return HealthInfo {
            state: "occupied".to_string(),
            url: url_for(port),
            http_status: None,
            tcp_open: true,
            model: None,
            percent: None,
            detail: "端口已监听，但无法发送健康检查请求。".to_string(),
        };
    }
    let _ = stream.flush();

    let mut raw = Vec::with_capacity(1024);
    let mut limited = stream.take(512 * 1024);
    let _ = limited.read_to_end(&mut raw);
    if raw.is_empty() {
        return HealthInfo {
            state: "occupied".to_string(),
            url: url_for(port),
            http_status: None,
            tcp_open: true,
            model: None,
            percent: None,
            detail: "端口已监听，但 /health 没有 HTTP 响应。".to_string(),
        };
    }

    let mut info = match parse_http_response(&raw) {
        Some((status, body)) => classify(status, &body),
        None => HealthInfo {
            state: "occupied".to_string(),
            url: url_for(port),
            http_status: None,
            tcp_open: true,
            model: None,
            percent: None,
            detail: "端口已监听，但返回内容不是有效的 HTTP 响应。".to_string(),
        },
    };
    info.url = url_for(port);
    info
}

fn parse_http_response(raw: &[u8]) -> Option<(Option<u16>, String)> {
    let header_end = find_subslice(raw, b"\r\n\r\n")
        .map(|index| (index, index + 4))
        .or_else(|| find_subslice(raw, b"\n\n").map(|index| (index, index + 2)))?;
    let head = String::from_utf8_lossy(&raw[..header_end.0]);
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok());
    let mut chunked = false;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }
    let body_bytes = &raw[header_end.1..];
    let body = if chunked {
        decode_chunked(body_bytes)?
    } else {
        body_bytes.to_vec()
    };
    Some((status, String::from_utf8_lossy(&body).to_string()))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn decode_chunked(mut input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    loop {
        let line_end = find_subslice(input, b"\r\n")?;
        let size_text = std::str::from_utf8(&input[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        input = &input[line_end + 2..];
        if size == 0 {
            return Some(output);
        }
        if input.len() < size + 2 || &input[size..size + 2] != b"\r\n" {
            return None;
        }
        output.extend_from_slice(&input[..size]);
        input = &input[size + 2..];
    }
}

fn classify(status: Option<u16>, body: &str) -> HealthInfo {
    let value = serde_json::from_str::<Value>(body).ok();
    let parsed = value.as_ref().and_then(|value| {
        if value.get("service")?.as_str()? == "basalt" {
            let loaded = value
                .get("loaded")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let model = value
                .get("model")
                .and_then(Value::as_str)
                .filter(|model| !model.is_empty())
                .map(str::to_string);
            let percent = value.get("percent").and_then(Value::as_f64);
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Some((loaded, model, percent, message))
        } else {
            None
        }
    });

    if let Some((loaded, model, percent, message)) = parsed {
        return HealthInfo {
            state: if loaded { "ready" } else { "loading" }.to_string(),
            url: String::new(),
            http_status: status,
            tcp_open: true,
            model,
            percent,
            detail: message,
        };
    }

    // 与旧启动器相同的宽松回退：少数字段顺序/格式化差异也能识别 Basalt。
    let compact: String = body.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.contains("\"service\":\"basalt\"") {
        let loaded = compact.contains("\"loaded\":true");
        return HealthInfo {
            state: if loaded { "ready" } else { "loading" }.to_string(),
            url: String::new(),
            http_status: status,
            tcp_open: true,
            model: None,
            percent: None,
            detail: String::new(),
        };
    }

    let snippet: String = body.trim().chars().take(280).collect();
    HealthInfo {
        state: "other".to_string(),
        url: String::new(),
        http_status: status,
        tcp_open: true,
        model: None,
        percent: None,
        detail: snippet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_basalt_health() {
        let ready = classify(
            Some(200),
            r#"{"status":"ok","model":"Qwen4","loaded":true,"loading":false,"service":"basalt","percent":null}"#,
        );
        assert_eq!(ready.state, "ready");
        assert_eq!(ready.model.as_deref(), Some("Qwen4"));

        let loading = classify(
            Some(503),
            r#"{"status":"loading","service":"basalt","loaded":false,"percent":42.5,"message":"loading the model"}"#,
        );
        assert_eq!(loading.state, "loading");
        assert_eq!(loading.percent, Some(42.5));
        assert_eq!(loading.detail, "loading the model");

        let starting = classify(Some(200), r#"{"status":"starting","service":"basalt"}"#);
        assert_eq!(starting.state, "loading");
    }

    #[test]
    fn classifies_other_and_fallback() {
        let other = classify(Some(200), "<html>hello</html>");
        assert_eq!(other.state, "other");
        assert_eq!(other.http_status, Some(200));

        let fallback = classify(Some(200), "{ \"service\" : \"basalt\", \"loaded\" : true }");
        // This is still valid JSON, so the strict parser handles it; the fallback is only for
        // malformed JSON that still contains the Basalt marker.
        assert_eq!(fallback.state, "ready");
        let fallback_bad = classify(Some(200), r#"{"service":"basalt","loaded":true"#);
        assert_eq!(fallback_bad.state, "ready");
    }

    #[test]
    fn decodes_chunked_utf8_body() {
        let chunks = "7\r\n{\"servi\r\n8\r\nce\":\"bas\r\n5\r\nalt\"}\r\n0\r\n\r\n";
        let decoded = decode_chunked(chunks.as_bytes()).unwrap();
        assert_eq!(
            String::from_utf8(decoded).unwrap(),
            "{\"service\":\"basalt\"}"
        );
    }

    #[test]
    fn probes_a_tiny_http_service() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let body = r#"{"service":"basalt","loaded":true,"model":"test"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });
        let info = probe(port);
        server.join().unwrap();
        assert_eq!(info.state, "ready");
        assert_eq!(info.url, format!("http://127.0.0.1:{port}/"));
    }

    #[test]
    fn unreachable_port_is_offline() {
        // Grab a port and close it so nothing is listening there.
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let info = probe(port);
        assert_eq!(info.state, "offline");
        assert!(!info.tcp_open);
    }
}
