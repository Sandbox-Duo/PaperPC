use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
pub struct TranscriptionPayload {
    pub text: String,
    pub partial: bool,
    pub error: Option<String>,
}

struct Session {
    stop: Arc<AtomicBool>,
    join: thread::JoinHandle<()>,
}

#[derive(Default)]
pub struct SpeechState {
    session: Mutex<Option<Session>>,
}

impl SpeechState {
    pub fn stop(&self) {
        if let Some(session) = self.session.lock().ok().and_then(|mut guard| guard.take()) {
            session.stop.store(true, Ordering::Release);
            let _ = session.join.join();
        }
    }
}

impl Drop for SpeechState {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(app: AppHandle, state: &SpeechState) -> Result<(), String> {
    state.stop();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("notchtiva-speech".to_owned())
        .spawn(move || run_recognition(app, stop_thread))
        .map_err(|error| format!("não foi possível iniciar o reconhecimento de voz: {error}"))?;
    *state
        .session
        .lock()
        .map_err(|_| "estado de voz indisponível".to_owned())? = Some(Session { stop, join });
    Ok(())
}

pub fn stop(state: &SpeechState) {
    state.stop();
}

fn emit_error(app: &AppHandle, message: impl Into<String>) {
    let _ = app.emit(
        "notchtiva://transcription",
        TranscriptionPayload {
            text: String::new(),
            partial: false,
            error: Some(message.into()),
        },
    );
}

#[cfg(target_os = "windows")]
fn run_recognition(app: AppHandle, stop: Arc<AtomicBool>) {
    use windows::core::HSTRING;
    use windows::Media::SpeechRecognition::{
        SpeechRecognitionResultStatus, SpeechRecognitionScenario, SpeechRecognitionTopicConstraint,
        SpeechRecognizer,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let audio = crate::platform::get_audio_state();
    if !audio.audio_service_running {
        emit_error(
            &app,
            "O serviço de áudio do Windows (Audiosrv/AudioEndpointBuilder) não está a correr.",
        );
        return;
    }
    let recognizer = match SpeechRecognizer::new() {
        Ok(recognizer) => recognizer,
        Err(error) => {
            emit_error(&app, format!("SpeechRecognizer indisponível: {error}"));
            return;
        }
    };
    let constraint = match SpeechRecognitionTopicConstraint::Create(
        SpeechRecognitionScenario::Dictation,
        &HSTRING::from(""),
    ) {
        Ok(constraint) => constraint,
        Err(error) => {
            emit_error(&app, format!("constraint de ditado inválido: {error}"));
            return;
        }
    };
    if let Err(error) = recognizer
        .Constraints()
        .and_then(|constraints| constraints.Append(&constraint))
    {
        emit_error(&app, format!("não foi possível adicionar ditado: {error}"));
        return;
    }
    match recognizer.CompileConstraintsAsync().and_then(|op| op.get()) {
        Ok(result) => {
            if result.Status().ok() != Some(SpeechRecognitionResultStatus::Success) {
                emit_error(
                    &app,
                    format!(
                        "o reconhecimento de voz do Windows não tem ditado disponível ({:?})",
                        result.Status()
                    ),
                );
                return;
            }
        }
        Err(error) => {
            emit_error(
                &app,
                format!("não foi possível compilar as constraints de voz: {error}"),
            );
            return;
        }
    }

    use windows::Foundation::TypedEventHandler;
    use windows::Media::SpeechRecognition::{
        SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession,
        SpeechRecognitionHypothesisGeneratedEventArgs,
    };

    let session = match recognizer.ContinuousRecognitionSession() {
        Ok(session) => session,
        Err(error) => {
            emit_error(
                &app,
                format!("sessão contínua de voz indisponível: {error}"),
            );
            let _ = recognizer.Close();
            return;
        }
    };
    let result_app = app.clone();
    let result_handler = TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionResultGeneratedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args {
            if let Ok(result) = args.Result() {
                if result.Status().ok() == Some(SpeechRecognitionResultStatus::Success) {
                    let text = result
                        .Text()
                        .map(|value| value.to_string_lossy())
                        .unwrap_or_default();
                    if !text.trim().is_empty() {
                        let _ = result_app.emit(
                            "notchtiva://transcription",
                            TranscriptionPayload {
                                text: text.trim().to_owned(),
                                partial: false,
                                error: None,
                            },
                        );
                    }
                }
            }
        }
        Ok(())
    });
    if let Err(error) = session.ResultGenerated(&result_handler) {
        emit_error(
            &app,
            format!("não foi possível ouvir resultados de voz: {error}"),
        );
        let _ = recognizer.Close();
        return;
    }
    let hypothesis_app = app.clone();
    let hypothesis_handler = TypedEventHandler::<
        SpeechRecognizer,
        SpeechRecognitionHypothesisGeneratedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args {
            if let Ok(hypothesis) = args.Hypothesis() {
                let text = hypothesis
                    .Text()
                    .map(|value| value.to_string_lossy())
                    .unwrap_or_default();
                if !text.trim().is_empty() {
                    let _ = hypothesis_app.emit(
                        "notchtiva://transcription",
                        TranscriptionPayload {
                            text: text.trim().to_owned(),
                            partial: true,
                            error: None,
                        },
                    );
                }
            }
        }
        Ok(())
    });
    if let Err(error) = recognizer.HypothesisGenerated(&hypothesis_handler) {
        emit_error(&app, format!("hipóteses de voz indisponíveis: {error}"));
        let _ = recognizer.Close();
        return;
    }
    match session.StartAsync().and_then(|op| op.get()) {
        Ok(()) => {}
        Err(error) => {
            emit_error(
                &app,
                format!("não foi possível iniciar o microfone: {error}"),
            );
            let _ = recognizer.Close();
            return;
        }
    }
    while !stop.load(Ordering::Acquire) {
        thread::sleep(std::time::Duration::from_millis(80));
    }
    let _ = session.StopAsync().and_then(|op| op.get());
    let _ = recognizer.Close();
}

#[cfg(not(target_os = "windows"))]
fn run_recognition(app: AppHandle, _stop: Arc<AtomicBool>) {
    emit_error(&app, "reconhecimento de voz só está disponível no Windows");
}
