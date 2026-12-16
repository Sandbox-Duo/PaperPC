use std::thread;
use std::time::Duration;

use notchtiva_embedded::{start_embedded, EmbeddedNotchtiva};
use paperpc_platform_windows::managed_process::named_event_exists;

pub const NOTCHTIVA_PLUGIN_ID: &str = "notchtiva";
pub const NOTCHTIVA_SINGLE_INSTANCE_EVENT: &str = r"Local\NotchtivaWakeIslandEvent";

/// Notchtiva embedded in the PaperPC process (own Tauri/WebView2 event-loop
/// thread). No separate notchtiva.exe is launched or managed.
pub struct NotchtivaPlugin {
    runtime: Option<EmbeddedNotchtiva>,
    last_exit: Option<Option<i32>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotchtivaRuntimeState {
    Stopped,
    Running,
    Exited(Option<i32>),
    ExternalInstance,
}

impl NotchtivaPlugin {
    pub fn new() -> Self {
        Self {
            runtime: None,
            last_exit: None,
        }
    }

    pub fn runtime_state(&mut self) -> Result<NotchtivaRuntimeState, String> {
        if let Some(runtime) = &self.runtime {
            if runtime.is_running() {
                return Ok(NotchtivaRuntimeState::Running);
            }
            self.runtime.take();
            self.last_exit = Some(None);
            return Ok(NotchtivaRuntimeState::Exited(None));
        }
        if named_event_exists(NOTCHTIVA_SINGLE_INSTANCE_EVENT) {
            return Ok(NotchtivaRuntimeState::ExternalInstance);
        }
        if let Some(code) = self.last_exit {
            return Ok(NotchtivaRuntimeState::Exited(code));
        }
        Ok(NotchtivaRuntimeState::Stopped)
    }

    pub fn start(&mut self) -> Result<(), String> {
        match self.runtime_state()? {
            NotchtivaRuntimeState::Running => return Ok(()),
            NotchtivaRuntimeState::ExternalInstance => {
                return Err(
                    "já existe uma instância Notchtiva em execução fora do PaperPC; fecha-a antes de activar a instância embutida".to_owned(),
                )
            }
            NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::Exited(_) => {}
        }
        let runtime = start_embedded()?;
        // Give the WebView2 window a moment to fail fast if setup was incomplete.
        thread::sleep(Duration::from_millis(250));
        if !runtime.is_running() {
            return Err(
                "o Notchtiva embutido terminou durante o arranque; verifica o WebView2 e tenta novamente"
                    .to_owned(),
            );
        }
        self.last_exit = None;
        self.runtime = Some(runtime);
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.last_exit = None;
        if let Some(mut runtime) = self.runtime.take() {
            runtime.stop();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::{NotchtivaPlugin, NotchtivaRuntimeState};

    #[test]
    fn starts_stopped_without_launching_anything() {
        let mut plugin = NotchtivaPlugin::new();
        let state = plugin.runtime_state().expect("estado deve ser consultável");
        assert!(
            matches!(
                state,
                NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::ExternalInstance
            ),
            "estado inesperado: {state:?}"
        );
    }

    #[test]
    #[ignore = "abre a janela WebView2 embutida do Notchtiva"]
    fn starts_and_stops_embedded_runtime() {
        let mut plugin = NotchtivaPlugin::new();
        plugin.stop().expect("paragem inicial");
        for _ in 0..2 {
            plugin.start().expect("deve arrancar embutido");
            assert_eq!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Running
            );
            thread::sleep(Duration::from_millis(750));
            assert_eq!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Running
            );
            plugin.stop().expect("deve parar");
            assert!(matches!(
                plugin.runtime_state().unwrap(),
                NotchtivaRuntimeState::Stopped | NotchtivaRuntimeState::ExternalInstance
            ));
        }
    }
}
