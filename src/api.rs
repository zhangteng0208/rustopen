//! curl 粘贴解析 + 最小 HTTP 客户端。
//!
//! 「API 视图」的素材是浏览器 Network 面板里「Copy as cURL」的一整行命令。
//! 这里把它拆成方法、地址、请求头和请求体，再用系统自带的 WinHTTP 真发一次，
//! 把状态码、响应头和响应体原样交回界面。
//!
//! 不引入任何新依赖：WinHTTP 随系统提供，TLS 也是系统的；解析器就是几十行
//! 手写的分词，够应付 curl/bash/PowerShell/cmd 四种复制格式。

/// 一条从 curl 里拆出来的请求。
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// `-m/--max-time` 给的秒数；没有就用默认值。
    pub timeout_secs: Option<u64>,
}

impl Request {
    /// 取某个头（大小写不敏感）。界面上要按名字挑 Authorization 之类时用。
    #[allow(dead_code)]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// 主机名，用于在界面上显示「请求发往哪里」。
    pub fn host(&self) -> &str {
        let rest = self
            .url
            .strip_prefix("https://")
            .or_else(|| self.url.strip_prefix("http://"))
            .unwrap_or(&self.url);
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        &rest[..end]
    }
}

/// 一次真的回来的响应。
#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u16,
    /// 原始响应头（每行一条，含状态行之后的 `K: V`）。
    pub headers: Vec<String>,
    pub body: String,
    pub bytes: usize,
    pub elapsed_ms: u64,
    /// 响应体超过上限被截断。
    pub truncated: bool,
}

impl Response {
    pub fn has_json_body(&self) -> bool {
        let head = self.body.trim_start();
        head.starts_with('{') || head.starts_with('[')
    }

    /// JSON 响应按缩进重排；解析失败就原样返回，绝不吞掉用户的数据。
    pub fn pretty_body(&self) -> String {
        if !self.has_json_body() {
            return self.body.clone();
        }
        match serde_json::from_str::<serde_json::Value>(&self.body) {
            Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| self.body.clone()),
            Err(_) => self.body.clone(),
        }
    }
}

// ---------------------------------------------------------------- 解析

/// 把粘进来的整段文本变成一条请求。错误信息要能指导用户改。
pub fn parse_curl(input: &str) -> Result<Request, String> {
    let joined = join_continuations(input);
    let tokens = tokenize(&joined);
    if tokens.is_empty() {
        return Err("还没有内容：把浏览器里复制的 curl 整行粘进来".to_string());
    }

    let mut index = 0;
    if looks_like_curl(&tokens[0]) {
        index = 1;
    } else if !tokens[0].starts_with('-') && !tokens[0].starts_with("http") {
        // 既不是 curl 也不是地址，多半粘错了东西。
        return Err(format!(
            "第一段既不是 curl 也不是 http(s) 地址：{}",
            clip(&tokens[0], 60)
        ));
    }

    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut chunks: Vec<String> = Vec::new();
    let mut timeout_secs: Option<u64> = None;
    let mut wants_json = false;

    while index < tokens.len() {
        let raw = tokens[index].as_str();
        // `--data-raw={"a":1}` 这种等号写法先拆开，后面统一按「参数 + 取值」处理。
        let (name, inline) = match raw.split_once('=') {
            Some((head, tail)) if head.starts_with("--") => (head, Some(tail.to_string())),
            _ => (raw, None),
        };

        // 取值：优先用等号后的部分，否则吃下一个 token。
        let value = |slot: &mut usize| -> Option<String> {
            if let Some(text) = inline.clone() {
                return Some(text);
            }
            *slot += 1;
            tokens.get(*slot).cloned()
        };

        match name {
            "-X" | "--request" => {
                if let Some(text) = value(&mut index) {
                    let text = text.trim().to_uppercase();
                    if text.is_empty() {
                        return Err("-X 后面没有方法名".to_string());
                    }
                    method = Some(text);
                }
            }
            "-H" | "--header" => {
                if let Some(text) = value(&mut index) {
                    push_header(&mut headers, &text);
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-ascii" | "--data-binary" | "--data-urlencode" => {
                if let Some(text) = value(&mut index) {
                    chunks.push(text);
                }
            }
            "--json" => {
                if let Some(text) = value(&mut index) {
                    chunks.push(text);
                    wants_json = true;
                }
            }
            "-u" | "--user" => {
                if let Some(text) = value(&mut index) {
                    let encoded = base64(text.as_bytes());
                    push_header(&mut headers, &format!("Authorization: Basic {encoded}"));
                }
            }
            "-b" | "--cookie" => {
                if let Some(text) = value(&mut index) {
                    push_header(&mut headers, &format!("Cookie: {text}"));
                }
            }
            "-A" | "--user-agent" => {
                if let Some(text) = value(&mut index) {
                    push_header(&mut headers, &format!("User-Agent: {text}"));
                }
            }
            "-e" | "--referer" => {
                if let Some(text) = value(&mut index) {
                    push_header(&mut headers, &format!("Referer: {text}"));
                }
            }
            "--url" => {
                if let Some(text) = value(&mut index) {
                    url = Some(text);
                }
            }
            "-m" | "--max-time" | "--connect-timeout" => {
                if let Some(text) = value(&mut index) {
                    if let Ok(secs) = text.trim().parse::<u64>() {
                        timeout_secs = Some(secs.clamp(1, 600));
                    }
                }
            }
            "-F" | "--form" | "--form-string" => {
                return Err("暂不支持 multipart 表单（-F）；请改发 JSON 或 urlencoded".to_string());
            }
            // 带值但这里不关心的开关：吃掉它的值，别让它污染 URL。
            "-o" | "--output" | "-T" | "--upload-file" | "-w" | "--write-out" | "-x"
            | "--proxy" | "--resolve" | "--cert" | "--key" | "-E" | "--cacert" | "-K"
            | "--config" | "--connect-to" | "-HOST" => {
                let _ = value(&mut index);
            }
            // 无值开关：直接忽略（-s -S -L -k -v -i -N --compressed --insecure …）。
            _ if name.starts_with('-') => {}
            _ => {
                if url.is_none() {
                    url = Some(raw.to_string());
                }
            }
        }
        index += 1;
    }

    let url = url.ok_or_else(|| "curl 里没有找到 http(s) 地址".to_string())?;
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("只支持 http/https 地址：{}", clip(&url, 80)));
    }

    let body = if chunks.is_empty() {
        None
    } else {
        Some(chunks.join("&"))
    };

    if wants_json {
        if !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("content-type")) {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        if !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("accept")) {
            headers.push(("Accept".to_string(), "application/json".to_string()));
        }
    }

    let method = method.unwrap_or_else(|| {
        if body.is_some() {
            "POST".to_string()
        } else {
            "GET".to_string()
        }
    });

    Ok(Request {
        method,
        url,
        headers,
        body,
        timeout_secs,
    })
}

fn looks_like_curl(token: &str) -> bool {
    let name = token
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(token)
        .to_ascii_lowercase();
    name == "curl" || name == "curl.exe"
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}…")
}

/// `-H` 的值可以是 `K: V`，也可以（少见的）`K;` 表示空值。
fn push_header(headers: &mut Vec<(String, String)>, text: &str) {
    let text = text.trim();
    match text.split_once(':') {
        Some((name, value)) => {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            if !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case(name)) {
                headers.push((name.to_string(), value.trim().to_string()));
            }
        }
        None => {
            // `K;` / `K:` 都当空值头，保持 curl 的语义。
            let name = text.trim_end_matches([';', ':']).trim();
            if !name.is_empty() && !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case(name)) {
                headers.push((name.to_string(), String::new()));
            }
        }
    }
}

/// 把 `\` + 换行（bash）与 `^` + 换行（cmd）拼回一行。
fn join_continuations(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        let cursor = current == '\\' || current == '^';
        if cursor && chars.get(index + 1) == Some(&'\n') {
            out.push(' ');
            index += 2;
            continue;
        }
        if cursor && chars.get(index + 1) == Some(&'\r') && chars.get(index + 2) == Some(&'\n') {
            out.push(' ');
            index += 3;
            continue;
        }
        out.push(current);
        index += 1;
    }
    out
}

/// 按 shell 的引号规则分词：单引号原样、双引号认 `\"` 与 `\\`、反引号原样。
fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut pending = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                pending = true;
                // bash 单引号内不能转义；PowerShell 用 '' 表示一个 '。
                while let Some(d) = chars.next() {
                    if d == '\'' {
                        if chars.peek() == Some(&'\'') {
                            chars.next();
                            current.push('\'');
                            continue;
                        }
                        break;
                    }
                    current.push(d);
                }
            }
            '`' => {
                pending = true;
                for d in chars.by_ref() {
                    if d == '`' {
                        break;
                    }
                    current.push(d);
                }
            }
            '"' => {
                pending = true;
                while let Some(d) = chars.next() {
                    if d == '"' {
                        break;
                    }
                    if d == '\\' {
                        // 只消费 \" 与 \\：JSON 里的 \n 必须原样保住。
                        match chars.peek() {
                            Some('"') => {
                                chars.next();
                                current.push('"');
                            }
                            Some('\\') => {
                                chars.next();
                                current.push('\\');
                            }
                            _ => current.push('\\'),
                        }
                        continue;
                    }
                    current.push(d);
                }
            }
            c if c.is_whitespace() => {
                if pending {
                    tokens.push(std::mem::take(&mut current));
                    pending = false;
                }
            }
            '\\' => match chars.next() {
                Some(next) => {
                    pending = true;
                    current.push(next);
                }
                None => break,
            },
            other => {
                pending = true;
                current.push(other);
            }
        }
    }
    if pending {
        tokens.push(current);
    }
    tokens
}

/// `-u user:pass` 要变成 `Authorization: Basic`，手写一份够用的 base64。
fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let a = chunk[0] as u32;
        let b = chunk.get(1).copied().unwrap_or(0) as u32;
        let c = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (a << 16) | (b << 8) | c;
        out.push(TABLE[(triple >> 18) as usize & 0x3f] as char);
        out.push(TABLE[(triple >> 12) as usize & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(triple >> 6) as usize & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[triple as usize & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

/// WinHTTP 自己会写这几个头，跟着 curl 一起传过去会被拒绝（头已存在）。
fn skip_header(name: &str) -> bool {
    const RESERVED: [&str; 6] = [
        "host",
        "content-length",
        "connection",
        "transfer-encoding",
        "accept-encoding",
        "expect",
    ];
    RESERVED.iter().any(|item| item.eq_ignore_ascii_case(name))
}

/// 请求行 + 头的可读形式，界面「解析结果」直接按行铺开。
pub fn request_lines(request: &Request) -> Vec<String> {
    let mut lines = vec![format!("{} {}", request.method, request.url)];
    for (name, value) in &request.headers {
        lines.push(format!("{name}: {value}"));
    }
    lines
}

// ---------------------------------------------------------------- 发送

/// 响应体上限：够看接口返回，又不至于把一屏文本卡死。
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

#[cfg(windows)]
mod transport {
    use super::{Response, Request, MAX_BODY_BYTES};
    use crate::update::{split_url, SplitUrl};
    use std::ffi::c_void;
    use std::time::Instant;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
        INTERNET_DEFAULT_HTTP_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RAW_HEADERS_CRLF,
        WINHTTP_QUERY_STATUS_CODE,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn last_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    pub fn send(request: &Request) -> Result<Response, String> {
        let parts: SplitUrl = split_url(&request.url)?;
        let agent = wide("RustOpen-api");
        let session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        if session.is_null() {
            return Err(format!("初始化 WinHTTP 失败：{}", last_error()));
        }
        let session = Handle(session);

        let secs = request.timeout_secs.unwrap_or(30).clamp(1, 600) as i32;
        unsafe { WinHttpSetTimeouts(session.0, 5000, 5000, secs * 1000, secs * 1000) };

        let protocols: u32 =
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        unsafe {
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                &protocols as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        unsafe {
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &redirect as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };

        let host = wide(&parts.host);
        let port = if parts.port == 0 {
            if parts.secure {
                INTERNET_DEFAULT_HTTPS_PORT
            } else {
                INTERNET_DEFAULT_HTTP_PORT
            }
        } else {
            parts.port
        };
        let connection = unsafe { WinHttpConnect(session.0, host.as_ptr(), port, 0) };
        if connection.is_null() {
            return Err(format!("连接 {}:{} 失败：{}", parts.host, port, last_error()));
        }
        let connection = Handle(connection);

        let verb = wide(&request.method);
        let target = wide(&parts.path);
        let handle = unsafe {
            WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                if parts.secure { WINHTTP_FLAG_SECURE } else { 0 },
            )
        };
        if handle.is_null() {
            return Err(format!("创建请求失败：{}", last_error()));
        }
        let handle = Handle(handle);

        let mut header_text = String::new();
        for (name, value) in &request.headers {
            if super::skip_header(name) {
                continue;
            }
            header_text.push_str(name);
            header_text.push_str(": ");
            header_text.push_str(value);
            header_text.push_str("\r\n");
        }
        let header_wide = wide(&header_text);
        // WinHTTP 的 dwHeadersLength 是「字符数」，不是字节数；末尾 \0 不算。
        let header_len = header_wide.len().saturating_sub(1);

        let body = request.body.clone().unwrap_or_default();
        let body_wide: Vec<u8> = body.as_bytes().to_vec();
        let started = Instant::now();
        let sent = unsafe {
            WinHttpSendRequest(
                handle.0,
                if header_len == 0 {
                    std::ptr::null()
                } else {
                    header_wide.as_ptr()
                },
                header_len as u32,
                if body_wide.is_empty() {
                    std::ptr::null()
                } else {
                    body_wide.as_ptr() as *const c_void
                },
                body_wide.len() as u32,
                body_wide.len() as u32,
                0,
            )
        };
        if sent == 0 {
            return Err(format!("发送请求失败：{}", last_error()));
        }
        if unsafe { WinHttpReceiveResponse(handle.0, std::ptr::null_mut()) } == 0 {
            return Err(format!("读取响应失败：{}", last_error()));
        }

        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let queried = unsafe {
            WinHttpQueryHeaders(
                handle.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 {
            return Err(format!("读不到 HTTP 状态码：{}", last_error()));
        }

        let headers = read_headers(handle.0);

        let mut collected: Vec<u8> = Vec::new();
        let mut truncated = false;
        loop {
            let mut available: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(handle.0, &mut available) } == 0 {
                return Err(format!("读取响应体失败：{}", last_error()));
            }
            if available == 0 {
                break;
            }
            let chunk = available.min(64 * 1024) as usize;
            let mut buffer = vec![0u8; chunk];
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    handle.0,
                    buffer.as_mut_ptr() as *mut c_void,
                    chunk as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(format!("下载中断：{}", last_error()));
            }
            if read == 0 {
                break;
            }
            collected.extend_from_slice(&buffer[..read as usize]);
            if collected.len() >= MAX_BODY_BYTES {
                truncated = true;
                break;
            }
        }
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let bytes = collected.len();

        Ok(Response {
            status: status as u16,
            headers,
            body: decode_body(&collected),
            bytes,
            elapsed_ms,
            truncated,
        })
    }

    fn read_headers(handle: *mut c_void) -> Vec<String> {
        let mut size: u32 = 0;
        let probe = unsafe {
            WinHttpQueryHeaders(
                handle,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
            )
        };
        // 第一次必然失败并回填所需字节数（ERROR_INSUFFICIENT_BUFFER = 122）。
        if probe != 0 || size == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; (size as usize / 2) + 2];
        let mut bytes = size;
        let ok = unsafe {
            WinHttpQueryHeaders(
                handle,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                std::ptr::null(),
                buffer.as_mut_ptr() as *mut c_void,
                &mut bytes,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        let text = String::from_utf16_lossy(&buffer);
        text.split("\r\n")
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    /// 响应体可能是 JSON、HTML、图片或一串二进制。能当文本读就读，读不了就给十六进制预览。
    fn decode_body(bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        let looks_binary = bytes
            .iter()
            .take(2048)
            .any(|byte| *byte == 0 || (*byte < 0x09))
            || std::str::from_utf8(bytes).is_err();
        if !looks_binary {
            return String::from_utf8_lossy(bytes).to_string();
        }
        let mut out = String::from("（二进制响应，显示前 512 字节的十六进制）\n");
        for (row, chunk) in bytes.chunks(16).take(32).enumerate() {
            let mut hex = String::new();
            let mut ascii = String::new();
            for byte in chunk {
                hex.push_str(&format!("{byte:02x} "));
                ascii.push(if byte.is_ascii_graphic() { *byte as char } else { '.' });
            }
            out.push_str(&format!("{row:04x}  {hex:<48} {ascii}\n"));
        }
        out
    }
}

/// 阻塞发送。界面必须把它放进后台线程，否则整帧卡住。
pub fn send(request: &Request) -> Result<Response, String> {
    #[cfg(windows)]
    {
        transport::send(request)
    }
    #[cfg(not(windows))]
    {
        let _ = request;
        Err("API 测试目前只在 Windows 上可用".to_string())
    }
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    /// 真联网的冒烟测试：默认不跑，手动 `cargo test api:: -- --ignored` 才发。
    #[test]
    #[ignore = "需要联网"]
    fn https_get_reaches_github() {
        let request = parse_curl(
            "curl 'https://api.github.com/repos/zhangteng0208/rustopen' -H 'accept: application/vnd.github+json'",
        )
        .expect("应当解析成功");
        let response = send(&request).expect("应当发出请求");
        assert!(response.status == 200 || response.status == 403, "状态码 {}", response.status);
        assert!(!response.body.is_empty(), "响应体不该为空");
        assert!(response.elapsed_ms > 0);
    }

    #[test]
    fn chrome_style_curl_is_split_into_parts() {
        // Chrome「Copy as cURL (bash)」的典型形状：反斜杠续行 + 单引号。
        let input = "curl 'https://api.example.com/v1/items?page=2' \\\n  -H 'accept: application/json' \\\n  -H 'authorization: Bearer abc.def' \\\n  --data-raw '{\"name\":\"a\"}'";
        let request = parse_curl(input).expect("应当解析成功");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://api.example.com/v1/items?page=2");
        assert_eq!(request.header("accept"), Some("application/json"));
        assert_eq!(request.header("authorization"), Some("Bearer abc.def"));
        assert_eq!(request.body.as_deref(), Some("{\"name\":\"a\"}"));
        assert_eq!(request.host(), "api.example.com");
    }

    #[test]
    fn explicit_method_and_empty_body_win() {
        let request = parse_curl("curl -X DELETE https://example.com/a/1").expect("应当解析成功");
        assert_eq!(request.method, "DELETE");
        assert!(request.body.is_none());
    }

    #[test]
    fn powershell_quotes_and_cmd_carets_are_understood() {
        // PowerShell 里引号是双引号，续行是 `；cmd 的续行是 ^。
        let ps = "curl \"https://example.com/search?q=hi\" ^\r\n  -H \"X-Trace: 1\"";
        let request = parse_curl(ps).expect("应当解析成功");
        assert_eq!(request.url, "https://example.com/search?q=hi");
        assert_eq!(request.header("X-Trace"), Some("1"));

        let quoted = "curl 'https://example.com/x' -d '{\"text\": \"it''s\"}'";
        let request = parse_curl(quoted).expect("应当解析成功");
        assert_eq!(request.body.as_deref(), Some("{\"text\": \"it's\"}"));
    }

    #[test]
    fn json_flag_adds_content_type_and_multiple_data_join() {
        let request =
            parse_curl("curl https://example.com/j --json '{\"a\":1}' --json '{\"b\":2}'")
                .expect("应当解析成功");
        assert_eq!(request.body.as_deref(), Some("{\"a\":1}&{\"b\":2}"));
        assert_eq!(request.header("content-type"), Some("application/json"));
        assert_eq!(request.header("accept"), Some("application/json"));
    }

    #[test]
    fn basic_auth_becomes_a_header() {
        let request = parse_curl("curl -u alice:secret https://example.com").expect("应当解析成功");
        assert_eq!(
            request.header("authorization"),
            Some("Basic YWxpY2U6c2VjcmV0")
        );
    }

    #[test]
    fn output_proxy_and_timeout_arguments_are_consumed() {
        let request = parse_curl(
            "curl -sS -o out.json -x http://127.0.0.1:7890 -m 12 https://example.com/a",
        )
        .expect("应当解析成功");
        assert_eq!(request.url, "https://example.com/a");
        assert_eq!(request.timeout_secs, Some(12));
    }

    #[test]
    fn troubles_are_reported_in_words() {
        assert!(parse_curl("").unwrap_err().contains("还没有内容"));
        assert!(parse_curl("wget https://example.com").is_err());
        assert!(parse_curl("curl ftp://example.com").unwrap_err().contains("http"));
        assert!(parse_curl("curl https://example.com -F a=b")
            .unwrap_err()
            .contains("multipart"));
    }

    #[test]
    fn json_bodies_are_pretty_printed_only_when_they_parse() {
        let response = Response {
            body: "{\"a\":1,\"b\":[1,2]}".to_string(),
            ..Default::default()
        };
        assert!(response.pretty_body().contains("\n"));
        let broken = Response {
            body: "{not json".to_string(),
            ..Default::default()
        };
        assert_eq!(broken.pretty_body(), "{not json");
    }
}