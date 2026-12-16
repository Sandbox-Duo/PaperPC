use std::ffi::OsString;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use paperpc_platform_windows::managed_process::ManagedProcess;

pub const NOTCHTIVA_PLUGIN_ID: &str = "notchtiva";
pub const NOTCHTIVA_EXE_NAME: &str = "notchtiva.exe";
pub const NOTCHTIVA_EXE_ENV: &str = "PAPERPC_NOTCHTIVA_EXE";

pub struct NotchtivaPlugin {
    process: Option<ManagedProcess>,
    last_exit: Option<Option<i32>>,
}

pub enum NotchtivaRuntimeState {
    Missing(PathBuf),
    Stopped,
    Running,
    Exited(Option<i32>),
}

impl NotchtivaPlugin {
    pub fn new() -> Self {
        Self {
            process: None,
            last_exit: None,
        }
    }

    pub fn default_install_path() -> Result<PathBuf, String> {
        Self::resolve_executable_path(None, std::env::var_os("APPDATA"))
    }

    pub fn executable_path() -> Result<PathBuf, String> {
        Self::resolve_executable_path(
            std::env::var_os(NOTCHTIVA_EXE_ENV),
            std::env::var_os("APPDATA"),
        )
    }

    fn resolve_executable_path(
        override_path: Option<OsString>,
        appdata: Option<OsString>,
    ) -> Result<PathBuf, String> {
        if let Some(path) = override_path {
            if path.is_empty() {
                return Err(format!("{NOTCHTIVA_EXE_ENV} está vazio"));
            }
            return Ok(PathBuf::from(path));
        }

        let app_data = appdata.map(PathBuf::from).ok_or_else(|| {
            "APPDATA não está definido; não é possível localizar plugins".to_owned()
        })?;
        Ok(app_data
            .join("PaperPC")
            .join("plugins")
            .join(NOTCHTIVA_PLUGIN_ID)
            .join(NOTCHTIVA_EXE_NAME))
    }

    pub fn runtime_state(&mut self) -> Result<NotchtivaRuntimeState, String> {
        if let Some(process) = &mut self.process {
            match process.try_wait()? {
                None => return Ok(NotchtivaRuntimeState::Running),
                Some(status) => {
                    self.process.take();
                    let code = status.code();
                    self.last_exit = Some(code);
                    return Ok(NotchtivaRuntimeState::Exited(code));
                }
            }
        }

        let path = Self::executable_path()?;
        if !path.is_file() {
            self.last_exit = None;
            return Ok(NotchtivaRuntimeState::Missing(path));
        }
        if let Some(code) = self.last_exit {
            return Ok(NotchtivaRuntimeState::Exited(code));
        }
        Ok(NotchtivaRuntimeState::Stopped)
    }

    pub fn start(&mut self) -> Result<(), String> {
        match self.runtime_state()? {
            NotchtivaRuntimeState::Running => return Ok(()),
            NotchtivaRuntimeState::Missing(path) => {
                return Err(format!(
                    "Notchtiva não está instalado em '{}'. Instala-o localmente ou define {NOTCHTIVA_EXE_ENV}; vê as instruções na página Plugins.",
                    path.display()
                ))
            }
            NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::Exited(_) => {}
        }

        let path = Self::executable_path()?;
        let path = std::fs::canonicalize(&path)
            .map_err(|error| format!("não foi possível resolver '{}': {error}", path.display()))?;
        let mut process = ManagedProcess::spawn(&path, &[])?;
        thread::sleep(Duration::from_millis(250));
        if let Some(status) = process.try_wait()? {
            let detail = if status.success() {
                "provavelmente já existe uma instância standalone aberta; fecha-a e tenta novamente"
            } else {
                "verifica a instalação e tenta novamente"
            };
            return Err(format!(
                "Notchtiva terminou durante o arranque (código {:?}): {detail}",
                status.code()
            ));
        }
        self.last_exit = None;
        self.process = Some(process);
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.last_exit = None;
        if let Some(mut process) = self.process.take() {
            process.stop()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{NotchtivaPlugin, NOTCHTIVA_EXE_ENV};

    #[test]
    fn override_path_takes_precedence_over_appdata() {
        let path = NotchtivaPlugin::resolve_executable_path(
            Some(OsString::from(r"C:\custom\notchtiva.exe")),
            Some(OsString::from(r"C:\Users\test\AppData\Roaming")),
        )
        .expect("o caminho explícito deve ser aceite");

        assert_eq!(path, PathBuf::from(r"C:\custom\notchtiva.exe"));
    }

    #[test]
    fn empty_override_is_rejected() {
        let error = NotchtivaPlugin::resolve_executable_path(
            Some(OsString::new()),
            Some(OsString::from(r"C:\Users\test\AppData\Roaming")),
        )
        .expect_err("um override vazio deve falhar");

        assert!(error.contains(NOTCHTIVA_EXE_ENV));
    }

    #[test]
    fn default_path_uses_appdata_plugin_directory() {
        let path = NotchtivaPlugin::resolve_executable_path(
            None,
            Some(OsString::from(r"C:\Users\test\AppData\Roaming")),
        )
        .expect("APPDATA deve definir o caminho predefinido");

        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\test\AppData\Roaming")
                .join("PaperPC")
                .join("plugins")
                .join("notchtiva")
                .join("notchtiva.exe")
        );
    }

    #[test]
    fn missing_appdata_without_override_is_reported() {
        let error = NotchtivaPlugin::resolve_executable_path(None, None)
            .expect_err("sem APPDATA e sem override deve falhar");

        assert!(error.contains("APPDATA"));
    }
}
