//! Cliente HTTPS mínimo sobre WinHTTP (apenas pedidos explícitos do utilizador).

use std::ffi::c_void;

use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn split_https_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "apenas URLs https sao permitidas".to_owned())?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("URL invalida".to_owned());
    }
    let host = authority
        .rsplit_once(':')
        .map(|(host, _)| host)
        .unwrap_or(authority);
    if host.is_empty() {
        return Err("URL sem host".to_owned());
    }
    Ok((host.to_owned(), path.to_owned()))
}

/// Executa um pedido HTTPS e devolve o corpo em texto (limite 8 MiB).
pub fn https_request(
    method: &str,
    url: &str,
    headers: Option<&str>,
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<String, String> {
    let (status, body) = https_request_with_status(method, url, headers, body, timeout_ms)?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "HTTP {status}: {}",
            body.chars().take(300).collect::<String>()
        ));
    }
    Ok(body)
}

/// Como [`https_request`], mas devolve também o código HTTP (sem falhar em
/// respostas fora de 2xx), para permitir fallback explícito (ex.: 404 do
/// catálogo localizado para o catálogo por omissão).
fn https_request_bytes_with_status(
    method: &str,
    url: &str,
    headers: Option<&str>,
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<(u16, Vec<u8>), String> {
    let (host, path) = split_https_url(url)?;
    let agent = wide("PaperPC/1.0");
    let verb = wide(method);
    let object = wide(&path);
    let host_wide = wide(&host);
    let headers_wide = headers.map(wide);
    unsafe {
        let session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if session.is_null() {
            return Err(format!(
                "WinHttpOpen falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
        let connect = WinHttpConnect(session, host_wide.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err(format!(
                "WinHttpConnect falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        let request = WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            object.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!(
                "WinHttpOpenRequest falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        let (header_ptr, header_len) = match &headers_wide {
            Some(text) => (text.as_ptr(), (text.len() - 1) as u32),
            None => (std::ptr::null(), 0),
        };
        let (body_ptr, body_len) = match body {
            Some(bytes) => (bytes.as_ptr() as *const c_void, bytes.len() as u32),
            None => (std::ptr::null(), 0),
        };
        let sent = WinHttpSendRequest(
            request, header_ptr, header_len, body_ptr, body_len, body_len, 0,
        );
        if sent == 0 {
            let error = std::io::Error::last_os_error();
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!("WinHttpSendRequest falhou: {error}"));
        }
        if WinHttpReceiveResponse(request, std::ptr::null_mut()) == 0 {
            let error = std::io::Error::last_os_error();
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!("WinHttpReceiveResponse falhou: {error}"));
        }
        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            std::ptr::null_mut(),
        );
        let mut response = Vec::new();
        loop {
            let mut available = 0u32;
            if WinHttpQueryDataAvailable(request, &mut available) == 0 {
                break;
            }
            if available == 0 {
                break;
            }
            let chunk = (available as usize).min(MAX_RESPONSE_BYTES.saturating_sub(response.len()));
            if chunk == 0 {
                break;
            }
            let mut buffer = vec![0u8; chunk];
            let mut read = 0u32;
            if WinHttpReadData(
                request,
                buffer.as_mut_ptr() as *mut c_void,
                chunk as u32,
                &mut read,
            ) == 0
                || read == 0
            {
                break;
            }
            response.extend_from_slice(&buffer[..read as usize]);
        }
        WinHttpCloseHandle(request);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        Ok((status as u16, response))
    }
}

/// Como [`https_request`], mas devolve também o código HTTP (sem falhar em
/// respostas fora de 2xx).
pub fn https_request_with_status(
    method: &str,
    url: &str,
    headers: Option<&str>,
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<(u16, String), String> {
    let (status, bytes) = https_request_bytes_with_status(method, url, headers, body, timeout_ms)?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// Descarrega bytes (imagens, etc.) por HTTPS.
pub fn https_request_bytes(url: &str, timeout_ms: i32) -> Result<Vec<u8>, String> {
    let (status, bytes) = https_request_bytes_with_status("GET", url, None, None, timeout_ms)?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    Ok(bytes)
}

/// Envia um ficheiro por `multipart/form-data` e devolve a resposta textual.
pub fn https_upload_file(
    url: &str,
    field_name: &str,
    file_name: &str,
    bytes: &[u8],
    extra_headers: Option<&str>,
    timeout_ms: i32,
) -> Result<String, String> {
    let boundary = format!(
        "----PaperPCBounDAry{:x}",
        bytes.len() as u64 ^ 0x9E3779B97F4A7C15
    );
    let safe_name = file_name.replace('"', "_");
    let mut body = Vec::with_capacity(bytes.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{safe_name}\"\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let headers = format!(
        "Content-Type: multipart/form-data; boundary={boundary}\r\n{}",
        extra_headers.unwrap_or("")
    );
    https_request("POST", url, Some(&headers), Some(&body), timeout_ms)
}

#[cfg(test)]
mod tests {
    use super::split_https_url;

    #[test]
    fn parses_https_urls() {
        let (host, path) = split_https_url("https://api.gofile.io/servers").unwrap();
        assert_eq!(host, "api.gofile.io");
        assert_eq!(path, "/servers");
        assert!(split_https_url("http://example.com").is_err());
    }
}
