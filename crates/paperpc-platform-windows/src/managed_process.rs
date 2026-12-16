use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

struct JobHandle(HANDLE);

// Job handles remain valid when ownership moves with the managed child process.
unsafe impl Send for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// A child process whose descendants are terminated when it is stopped or dropped.
pub struct ManagedProcess {
    child: Child,
    job: JobHandle,
}

impl ManagedProcess {
    pub fn spawn(program: &Path, args: &[&str]) -> Result<Self, String> {
        let raw_job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw_job.is_null() {
            return Err(format!(
                "CreateJobObjectW falhou: {}",
                io::Error::last_os_error()
            ));
        }
        let job = JobHandle(raw_job);

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let applied = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            )
        };
        if applied == 0 {
            return Err(format!(
                "SetInformationJobObject falhou: {}",
                io::Error::last_os_error()
            ));
        }

        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        if let Some(parent) = program
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            command.current_dir(parent);
        }
        let mut child = command.spawn().map_err(|error| {
            format!("não foi possível iniciar '{}': {error}", program.display())
        })?;

        let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) };
        if assigned == 0 {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("AssignProcessToJobObject falhou: {error}"));
        }

        Ok(Self { child, job })
    }

    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, String> {
        self.child
            .try_wait()
            .map_err(|error| format!("falha ao consultar o processo: {error}"))
    }

    pub fn stop(&mut self) -> Result<(), String> {
        if self.try_wait()?.is_some() {
            return Ok(());
        }

        let terminated = unsafe { TerminateJobObject(self.job.0, 1) };
        if terminated == 0 {
            let error = io::Error::last_os_error();
            if self.try_wait()?.is_some() {
                return Ok(());
            }
            return Err(format!("TerminateJobObject falhou: {error}"));
        }

        self.child
            .wait()
            .map(|_| ())
            .map_err(|error| format!("falha ao esperar pelo processo terminado: {error}"))
    }
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("Não foi possível terminar o processo gerido: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ManagedProcess;
    use std::path::Path;
    use std::thread;
    use std::time::{Duration, Instant};

    fn command_processor() -> std::path::PathBuf {
        std::env::var_os("ComSpec")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("cmd.exe"))
    }

    #[test]
    fn stops_the_process_and_its_job() {
        let mut process = ManagedProcess::spawn(
            Path::new(&command_processor()),
            &["/c", "timeout /t 15 /nobreak >nul"],
        )
        .expect("deve iniciar o processo de teste");

        assert!(process.try_wait().unwrap().is_none());
        process.stop().expect("deve terminar o processo gerido");
        assert!(process.try_wait().unwrap().is_some());
    }

    #[test]
    fn observes_a_process_that_exits_normally() {
        let mut process = ManagedProcess::spawn(Path::new(&command_processor()), &["/c", "exit 0"])
            .expect("deve iniciar o processo de teste");
        let deadline = Instant::now() + Duration::from_secs(3);

        while process.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "o processo não terminou");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
