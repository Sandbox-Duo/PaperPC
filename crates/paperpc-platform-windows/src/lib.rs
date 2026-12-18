//! Execução de processos isolados com Job Objects do Windows.
//!
//! Esta crate existe para dar limites duros (tempo, processos e memória) a
//! código que não deve correr no processo principal. Não concede privilégios.

pub mod audio;
pub mod coverage;
pub mod file_lock;
pub mod image;
pub mod managed_process;
pub mod native_ui;
pub mod net;
pub mod single_instance;
pub mod system;
pub mod video;
pub mod window;

use std::ffi::c_void;
use std::fs::{self, File};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Limites aplicados ao processo e aos seus descendentes.
#[derive(Debug, Clone, Copy)]
pub struct ProcessLimits {
    /// Tempo máximo de parede antes de terminar o Job.
    pub timeout: Duration,
    /// Limite de memória de commit do Job, em bytes.
    pub job_memory_bytes: usize,
}

impl Default for ProcessLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(5),
            job_memory_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolatedRun {
    /// Conteúdo capturado da saída padrão e de erro.
    pub output: String,
    /// Código de saída do processo, se terminou normalmente.
    pub exit_code: Option<i32>,
}

struct JobHandle(HANDLE);

// O handle é usado apenas por esta crate e não é partilhado com código não seguro.
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Executa `program` num Job isolado e devolve a sua saída capturada.
///
/// O Job impede processos adicionais, limita a memória e é terminado se o
/// tempo limite expirar ou se o handle for fechado. A saída é escrita em
/// `output_file` para evitar bloquear num pipe quando o processo é morto.
pub fn run_isolated(
    program: &Path,
    args: &[&str],
    output_file: &Path,
    limits: ProcessLimits,
) -> Result<IsolatedRun, String> {
    if limits.timeout.is_zero() {
        return Err("o tempo limite tem de ser superior a zero".to_owned());
    }
    if limits.job_memory_bytes == 0 {
        return Err("o limite de memória tem de ser superior a zero".to_owned());
    }

    let raw_job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw_job.is_null() {
        return Err(format!(
            "CreateJobObjectW falhou: {}",
            io::Error::last_os_error()
        ));
    }
    let job = JobHandle(raw_job);

    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    info.BasicLimitInformation.ActiveProcessLimit = 1;
    info.JobMemoryLimit = limits.job_memory_bytes;

    let applied = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of_val(&info) as u32,
        )
    };
    if applied == 0 {
        return Err(format!(
            "SetInformationJobObject falhou: {}",
            io::Error::last_os_error()
        ));
    }

    let output = File::create(output_file).map_err(|error| {
        format!(
            "não foi possível criar '{}': {error}",
            output_file.display()
        )
    })?;
    let error_output = output
        .try_clone()
        .map_err(|error| format!("não foi possível duplicar a saída: {error}"))?;

    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(error_output))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("não foi possível iniciar '{}': {error}", program.display()))?;

    let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) };
    if assigned == 0 {
        let _ = child.kill();
        return Err(format!(
            "AssignProcessToJobObject falhou: {}",
            io::Error::last_os_error()
        ));
    }

    let finished = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    let job = Arc::new(job);
    let watchdog = {
        let finished = Arc::clone(&finished);
        let timed_out = Arc::clone(&timed_out);
        let job = Arc::clone(&job);
        thread::spawn(move || {
            let deadline = Instant::now() + limits.timeout;
            loop {
                if finished.load(Ordering::Acquire) {
                    return;
                }
                if Instant::now() >= deadline {
                    timed_out.store(true, Ordering::Release);
                    unsafe {
                        TerminateJobObject(job.0, 1);
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        })
    };

    let status = child
        .wait()
        .map_err(|error| format!("falha ao esperar pelo processo: {error}"))?;
    finished.store(true, Ordering::Release);
    let _ = watchdog.join();

    if timed_out.load(Ordering::Acquire) {
        return Err(format!(
            "processo terminado após exceder o tempo limite de {:?}",
            limits.timeout
        ));
    }

    let bytes = fs::read(output_file)
        .map_err(|error| format!("não foi possível ler '{}': {error}", output_file.display()))?;

    Ok(IsolatedRun {
        output: String::from_utf8_lossy(&bytes).into_owned(),
        exit_code: status.code(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("paperpc-job-{name}-{}.txt", std::process::id()))
    }

    #[test]
    fn captures_output_and_exit_code() {
        let output = output_path("echo");
        let run = run_isolated(
            Path::new("cmd.exe"),
            &["/c", "echo ok"],
            &output,
            ProcessLimits::default(),
        )
        .expect("execução isolada deve funcionar");
        assert!(
            run.output.contains("ok"),
            "saída inesperada: {}",
            run.output
        );
        assert_eq!(run.exit_code, Some(0));
        let _ = fs::remove_file(output);
    }

    #[test]
    fn terminates_process_after_timeout() {
        let output = output_path("timeout");
        let started = Instant::now();
        let error = run_isolated(
            Path::new("cmd.exe"),
            &["/c", "for /L %i in (1,1,10000000) do @rem"],
            &output,
            ProcessLimits {
                timeout: Duration::from_millis(150),
                ..ProcessLimits::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("tempo limite"), "erro inesperado: {error}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "o processo não foi terminado a tempo"
        );
        let _ = fs::remove_file(output);
    }
}
