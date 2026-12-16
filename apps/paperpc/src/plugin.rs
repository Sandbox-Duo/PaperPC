use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use paperpc_platform_windows::managed_process::ManagedProcess;

pub const NOTCHTIVA_PLUGIN_ID: &str = "notchtiva";

pub struct NotchtivaPlugin {
    process: Option<ManagedProcess>,
}

pub enum NotchtivaRuntimeState {
    Missing(PathBuf),
    Stopped,
    Running,
    Exited(Option<i32>),
}

impl NotchtivaPlugin {
    pub fn new() -> Self {
        Self { process: None }
    }

    pub fn executable_path() -> Result<PathBuf, String> {
        if let Some(path) = std::env::var_os("PAPERPC_NOTCHTIVA_EXE") {
            if path.is_empty() {
                return Err("PAPERPC_NOTCHTIVA_EXE está vazio".to_owned());
            }
            return Ok(PathBuf::from(path));
        }

        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| {
                "APPDATA não está definido; não é possível localizar plugins".to_owned()
            })?;
        Ok(app_data
            .join("PaperPC")
            .join("plugins")
            .join(NOTCHTIVA_PLUGIN_ID)
            .join("notchtiva.exe"))
    }

    pub fn runtime_state(&mut self) -> Result<NotchtivaRuntimeState, String> {
        if let Some(process) = &mut self.process {
            match process.try_wait()? {
                None => return Ok(NotchtivaRuntimeState::Running),
                Some(status) => {
                    self.process.take();
                    return Ok(NotchtivaRuntimeState::Exited(status.code()));
                }
            }
        }

        let path = Self::executable_path()?;
        if !path.is_file() {
            return Ok(NotchtivaRuntimeState::Missing(path));
        }
        Ok(NotchtivaRuntimeState::Stopped)
    }

    pub fn start(&mut self) -> Result<(), String> {
        match self.runtime_state()? {
            NotchtivaRuntimeState::Running => return Ok(()),
            NotchtivaRuntimeState::Missing(path) => {
                return Err(format!(
                    "Notchtiva não está instalado em '{}'. Segue as instruções de instalação na página Plugins.",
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
            return Err(format!(
                "Notchtiva terminou durante o arranque (código {:?}); fecha uma instância standalone e tenta novamente",
                status.code()
            ));
        }
        self.process = Some(process);
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        if let Some(mut process) = self.process.take() {
            process.stop()?;
        }
        Ok(())
    }
}
