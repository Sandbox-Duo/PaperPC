use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DISCORD_CLIENT_ID: &str = "1583114858373578926";
const DISCORD_IPC_RETRY: Duration = Duration::from_secs(3);
const DISCORD_PRESENCE_REFRESH: Duration = Duration::from_secs(60);

enum Command {
    SetEnabled(bool),
    Shutdown,
}

pub struct DiscordRpcController {
    command_tx: Sender<Command>,
    status_rx: Receiver<String>,
    worker: Option<JoinHandle<()>>,
}

impl DiscordRpcController {
    pub fn new(enabled: bool) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let (status_tx, status_rx) = mpsc::channel();
        let worker = thread::spawn(move || run_worker(command_rx, status_tx, enabled));
        Self {
            command_tx,
            status_rx,
            worker: Some(worker),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.command_tx.send(Command::SetEnabled(enabled));
    }

    pub fn take_status(&self) -> Option<String> {
        self.status_rx.try_recv().ok()
    }
}

impl Drop for DiscordRpcController {
    fn drop(&mut self) {
        let _ = self.command_tx.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_worker(commands: Receiver<Command>, statuses: Sender<String>, initially_enabled: bool) {
    #[cfg(windows)]
    run_windows_worker(commands, statuses, initially_enabled);

    #[cfg(not(windows))]
    {
        let _ = initially_enabled;
        let _ = statuses.send("Discord Rich Presence só está disponível no Windows.".to_owned());
        while !matches!(commands.recv(), Ok(Command::Shutdown) | Err(_)) {}
    }
}

#[cfg(windows)]
fn run_windows_worker(
    commands: Receiver<Command>,
    statuses: Sender<String>,
    initially_enabled: bool,
) {
    use std::fs::File;
    use std::time::Instant;

    let mut enabled = initially_enabled;
    let mut connection: Option<File> = None;
    let start_timestamp = unix_timestamp();
    let mut last_publish = Instant::now();
    let mut last_status = String::new();

    loop {
        let wait = if !enabled {
            DISCORD_IPC_RETRY
        } else if connection.is_some() {
            Duration::from_millis(500)
        } else {
            DISCORD_IPC_RETRY
        };
        match commands.recv_timeout(wait) {
            Ok(Command::SetEnabled(next)) => {
                if enabled && !next {
                    if let Some(mut pipe) = connection.take() {
                        let _ = publish(&mut pipe, std::process::id(), None);
                    }
                    update_status(
                        &statuses,
                        &mut last_status,
                        "Discord Rich Presence desactivado.".to_owned(),
                    );
                }
                enabled = next;
                if !enabled {
                    connection = None;
                }
            }
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(mut pipe) = connection.take() {
                    let _ = publish(&mut pipe, std::process::id(), None);
                }
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        if !enabled {
            continue;
        }

        if connection.is_none() {
            match connect_discord() {
                Ok(pipe) => {
                    connection = Some(pipe);
                    last_publish = Instant::now();
                    match publish(
                        connection.as_mut().expect("connection was just set"),
                        std::process::id(),
                        Some(start_timestamp),
                    ) {
                        Ok(()) => update_status(
                            &statuses,
                            &mut last_status,
                            "Discord Rich Presence activo.".to_owned(),
                        ),
                        Err(error) => {
                            connection = None;
                            update_status(&statuses, &mut last_status, error);
                        }
                    }
                }
                Err(error) => update_status(&statuses, &mut last_status, error),
            }
            continue;
        }

        if last_publish.elapsed() >= DISCORD_PRESENCE_REFRESH {
            let result = publish(
                connection.as_mut().expect("active connection must exist"),
                std::process::id(),
                Some(start_timestamp),
            );
            match result {
                Ok(()) => last_publish = Instant::now(),
                Err(error) => {
                    connection = None;
                    update_status(&statuses, &mut last_status, error);
                }
            }
        }
    }
}

fn update_status(statuses: &Sender<String>, last_status: &mut String, status: String) {
    if *last_status != status {
        *last_status = status.clone();
        let _ = statuses.send(status);
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn build_activity(start_timestamp: Option<u64>) -> Option<serde_json::Value> {
    start_timestamp.map(|start| {
        serde_json::json!({
            "type": 3,
            "details": "Beautiful WINDOWS",
            "state": "Style + Performance + Open Source",
            "timestamps": { "start": start },
            "buttons": [
                {
                    "label": "Visit website",
                    "url": "https://sandbox-duo.github.io/PaperPC/"
                },
                {
                    "label": "GitHub Project",
                    "url": "https://github.com/Sandbox-Duo/PaperPC"
                }
            ],
            "instance": true
        })
    })
}

#[cfg(windows)]
fn connect_discord() -> Result<std::fs::File, String> {
    let mut last_error = None;
    for pipe_index in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{pipe_index}");
        let mut pipe = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
        {
            Ok(pipe) => pipe,
            Err(error) => {
                last_error = Some(error.to_string());
                continue;
            }
        };
        let handshake = serde_json::json!({
            "v": 1,
            "client_id": DISCORD_CLIENT_ID,
        });
        if let Err(error) = write_packet(&mut pipe, 0, &handshake) {
            last_error = Some(error.to_string());
            continue;
        }
        let response = match read_packet(&mut pipe) {
            Ok((opcode, response)) if opcode == 1 => response,
            Ok((opcode, _)) => {
                last_error = Some(format!(
                    "Resposta inesperada do Discord RPC: opcode {opcode}."
                ));
                continue;
            }
            Err(error) => {
                last_error = Some(error.to_string());
                continue;
            }
        };
        if response.get("evt").and_then(serde_json::Value::as_str) != Some("READY") {
            last_error = Some("O Discord não aceitou a ligação Rich Presence.".to_owned());
            continue;
        }
        return Ok(pipe);
    }
    Err(last_error.unwrap_or_else(|| {
        "Discord não detectado; o Rich Presence tentará ligar novamente.".to_owned()
    }))
}

#[cfg(windows)]
fn publish(
    pipe: &mut std::fs::File,
    process_id: u32,
    start_timestamp: Option<u64>,
) -> Result<(), String> {
    let nonce = format!("paperpc-{process_id}-{}", unix_timestamp());
    let payload = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": process_id,
            "activity": build_activity(start_timestamp),
        },
        "nonce": nonce,
    });
    write_packet(pipe, 1, &payload)
        .map_err(|error| format!("Falha ao enviar Discord Rich Presence: {error}"))?;

    let (opcode, response) = read_packet(pipe)?;
    if opcode != 1 {
        return Err(format!(
            "Resposta inesperada do Discord RPC ao actualizar presença: opcode {opcode}."
        ));
    }
    if response.get("evt").and_then(serde_json::Value::as_str) == Some("ERROR") {
        return Err(format!(
            "Discord rejeitou a presença Rich Presence: {}",
            response.get("data").unwrap_or(&response)
        ));
    }
    if response.get("nonce").and_then(serde_json::Value::as_str) != Some(nonce.as_str()) {
        return Err("Resposta do Discord RPC não corresponde à actualização enviada.".to_owned());
    }
    Ok(())
}

#[cfg(windows)]
fn write_packet(
    pipe: &mut std::fs::File,
    opcode: u32,
    payload: &serde_json::Value,
) -> std::io::Result<()> {
    use std::io::Write;

    let encoded =
        serde_json::to_vec(payload).map_err(|error| std::io::Error::other(error.to_string()))?;
    let length = u32::try_from(encoded.len())
        .map_err(|_| std::io::Error::other("Discord RPC payload is too large"))?;
    pipe.write_all(&opcode.to_le_bytes())?;
    pipe.write_all(&length.to_le_bytes())?;
    pipe.write_all(&encoded)?;
    pipe.flush()
}

#[cfg(windows)]
fn read_packet(pipe: &mut std::fs::File) -> Result<(u32, serde_json::Value), String> {
    use std::io::Read;

    let mut header = [0; 8];
    pipe.read_exact(&mut header)
        .map_err(|error| format!("Falha ao ler resposta do Discord RPC: {error}"))?;
    let opcode = u32::from_le_bytes(header[..4].try_into().expect("four-byte opcode"));
    let length = u32::from_le_bytes(header[4..].try_into().expect("four-byte payload length"));
    if length > 1024 * 1024 {
        return Err("Resposta do Discord RPC excede o limite permitido.".to_owned());
    }
    let mut encoded = vec![0; length as usize];
    pipe.read_exact(&mut encoded)
        .map_err(|error| format!("Falha ao ler resposta do Discord RPC: {error}"))?;
    let response = serde_json::from_slice(&encoded)
        .map_err(|error| format!("Resposta inválida do Discord RPC: {error}"))?;
    Ok((opcode, response))
}

#[cfg(test)]
mod tests {
    use super::{unix_timestamp, DISCORD_CLIENT_ID};

    #[test]
    fn discord_application_id_is_numeric_and_timestamp_is_current_epoch() {
        assert!(DISCORD_CLIENT_ID.parse::<u64>().is_ok());
        assert!(unix_timestamp() > 1_700_000_000);
    }

    #[test]
    fn activity_contains_both_profile_buttons_and_is_an_instance() {
        let activity = super::build_activity(Some(1)).expect("enabled activity");

        assert_eq!(activity["instance"], true);
        assert_eq!(
            activity["buttons"],
            serde_json::json!([
                {
                    "label": "Visit website",
                    "url": "https://sandbox-duo.github.io/PaperPC/"
                },
                {
                    "label": "GitHub Project",
                    "url": "https://github.com/Sandbox-Duo/PaperPC"
                }
            ])
        );
    }

    #[test]
    fn clearing_activity_does_not_send_profile_buttons() {
        assert!(super::build_activity(None).is_none());
    }
}
