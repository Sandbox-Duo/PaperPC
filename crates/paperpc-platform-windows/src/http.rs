//! Cliente HTTPS mínimo baseado em WinHTTP (API pública do Windows).
//!
//! Usado apenas para obter o catálogo oficial de mods do Windhawk
//! (`https://mods.windhawk.net/catalog.json`) por ação explícita do
//! utilizador. Não descarrega nem executa mods, não segue redirecionamentos
//! para HTTP e aplica limites de tempo e de tamanho.

#![allow(dead_code)]

/// Resultado de uma obtenção HTTP de texto.
pub struct HttpText {
    pub status: u16,
    pub body: String,
}

fn parse_https_url(url: &str) -> Result<(String, String), String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "apenas URLs https:// são permitidas".to_owned())?;
    if rest.is_empty() || rest.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL inválido".to_owned());
    }
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains(':')
        || !authority
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
    {
        return Err(format!("anfitrião inválido em '{url}'"));
    }
    Ok((authority.to_owned(), path.to_owned()))
}

#[cfg(windows)]
mod imp {
    use super::{parse_https_url, HttpText};
    use std::ffi::c_void;
    use std::ptr;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    struct Handle(*mut c_void);

    impl Handle {
        fn new(pointer: *mut c_void) -> Option<Self> {
            if pointer.is_null() {
                None
            } else {
                Some(Self(pointer))
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn error_code() -> u32 {
        unsafe { GetLastError() }
    }

    fn error_message(stage: &str, code: u32) -> String {
        let detail = match code {
            12002 => "tempo esgotado",
            12007 => "nome do servidor não resolvido",
            12029 => "não foi possível ligar ao servidor",
            12057 => "certificado TLS revogado",
            12175 | 12169 => "erro de validação TLS",
            _ => "erro WinHTTP",
        };
        format!("falha de rede ({stage}): {detail} (código {code})")
    }

    pub fn get_text(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<HttpText, String> {
        let (host, path) = parse_https_url(url)?;
        let session = Handle::new(unsafe {
            WinHttpOpen(
                wide("PaperPC/0.1 (Windhawk catalog; read-only)").as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        })
        .ok_or_else(|| error_message("WinHttpOpen", error_code()))?;

        let timeout = timeout_ms.min(i32::MAX as u32) as i32;
        if unsafe { WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout) } == 0 {
            return Err(error_message("WinHttpSetTimeouts", error_code()));
        }

        let host_wide = wide(&host);
        let connection =
            Handle::new(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), 443, 0) })
                .ok_or_else(|| error_message("WinHttpConnect", error_code()))?;

        let verb = wide("GET");
        let path_wide = wide(&path);
        let request = Handle::new(unsafe {
            WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                path_wide.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        })
        .ok_or_else(|| error_message("WinHttpOpenRequest", error_code()))?;

        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &policy as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }

        if unsafe { WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null(), 0, 0, 0) } == 0 {
            return Err(error_message("WinHttpSendRequest", error_code()));
        }
        if unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) } == 0 {
            return Err(error_message("WinHttpReceiveResponse", error_code()));
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        if unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut status_len,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(error_message("WinHttpQueryHeaders", error_code()));
        }

        let mut body = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr() as *mut c_void,
                    buffer.len() as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(error_message("WinHttpReadData", error_code()));
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > max_bytes {
                return Err(format!(
                    "a resposta excedeu o limite de {} MiB",
                    max_bytes / (1024 * 1024)
                ));
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }

        let text =
            String::from_utf8(body).map_err(|_| "a resposta HTTP não é UTF-8 válido".to_owned())?;
        Ok(HttpText {
            status: status.min(u16::MAX as u32) as u16,
            body: text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned(),
        })
    }
}

/// Obtém um recurso HTTPS e devolve o texto e o código de estado.
#[cfg(windows)]
pub fn get_text(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<HttpText, String> {
    imp::get_text(url, max_bytes, timeout_ms)
}

/// Obtém um recurso HTTPS; requer Windows.
#[cfg(not(windows))]
pub fn get_text(_url: &str, _max_bytes: usize, _timeout_ms: u32) -> Result<HttpText, String> {
    Err("obter o catálogo Windhawk requer Windows".to_owned())
}

/// Obtém texto apenas se o estado HTTP for 200.
pub fn get_text_ok(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<String, String> {
    let response = get_text(url, max_bytes, timeout_ms)?;
    if response.status != 200 {
        return Err(format!(
            "o servidor oficial respondeu com HTTP {} para '{url}'",
            response.status
        ));
    }
    Ok(response.body)
}

#[cfg(test)]
mod tests {
    use super::parse_https_url;

    #[test]
    fn accepts_plain_https_urls() {
        assert_eq!(
            parse_https_url("https://mods.windhawk.net/catalog.json").unwrap(),
            ("mods.windhawk.net".to_owned(), "/catalog.json".to_owned())
        );
        assert_eq!(
            parse_https_url("https://example.test").unwrap(),
            ("example.test".to_owned(), "/".to_owned())
        );
    }

    #[test]
    fn rejects_non_https_and_unsafe_urls() {
        assert!(parse_https_url("http://mods.windhawk.net/catalog.json").is_err());
        assert!(parse_https_url("file:///C:/x").is_err());
        assert!(parse_https_url("https://user@host/path").is_err());
        assert!(parse_https_url("https://host:443/path").is_err());
        assert!(parse_https_url("https://host/path\nX: y").is_err());
        assert!(parse_https_url("https://host badge/path").is_err());
        assert!(parse_https_url("").is_err());
    }
}
