//! Keep a BAT and the processes it creates in a private Windows job until
//! startup is verified. A failed launch cannot leave its child in the next run.
use super::*;
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use windows_sys::Win32::System::JobObjects::*;

pub(super) struct Launch {
    job: Handle,
    pub child: Child,
    committed: bool,
}
fn limit(job: &Handle, flags: u32) -> Result<()> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = flags;
    if unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const _ as _,
            size_of_val(&info) as _,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
// The BAT must not create a child before it belongs to the job. Windows
// std::process::Child retains the process handle but closes the thread handle.
fn start_suspended_child(pid: u32) -> Result<()> {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as _,
            ..Default::default()
        };
        let mut more = Thread32First(snap.0, &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == pid {
                let thread = Handle(OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    entry.th32ThreadID,
                ));
                ensure!(
                    GetProcessIdOfThread(thread.0) == pid && ResumeThread(thread.0) == 1,
                    "не удалось продолжить запуск"
                );
                return Ok(());
            }
            more = Thread32Next(snap.0, &mut entry);
        }
    }
    bail!("нет потока запуска")
}
impl Launch {
    pub fn spawn(command: &mut Command) -> Result<Self> {
        let job = Handle(unsafe { CreateJobObjectW(null(), null()) });
        ensure!(!job.0.is_null(), "нет группы для запуска");
        limit(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        let mut child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } == 0 {
            let error = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error).context("не удалось ограничить запуск");
        }
        let launch = Self {
            job,
            child,
            committed: false,
        };
        start_suspended_child(launch.child.id())?;
        Ok(launch)
    }
    pub fn wait(&mut self, token: Option<&cancel::Token>, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        loop {
            if let Some(t) = token {
                t.check()?
            }
            if let Some(status) = self.child.try_wait()? {
                ensure!(status.success(), "ошибка запуска bat · {status}");
                return Ok(());
            }
            ensure!(start.elapsed() < timeout, "Истекло время запуска");
            thread::sleep(ms(25))
        }
    }
    pub fn check(&self, pid: u32) -> Result<()> {
        let process = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
        let mut member = 0;
        ensure!(
            unsafe { IsProcessInJob(process.0, self.job.0, &mut member) } != 0 && member != 0,
            "процесс запущен другой операцией"
        );
        Ok(())
    }
    pub fn commit(mut self) -> Result<()> {
        limit(&self.job, 0)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        unsafe {
            // Wait for the process list to drain before recovery starts.
            if TerminateJobObject(self.job.0, 1) == 0 {
                return;
            }
            let start = Instant::now();
            let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            while QueryInformationJobObject(
                self.job.0,
                JobObjectBasicAccountingInformation,
                &mut stats as *mut _ as _,
                size_of_val(&stats) as _,
                null_mut(),
            ) != 0
                && stats.ActiveProcesses != 0
                && start.elapsed() < ms(2500)
            {
                thread::sleep(ms(10));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn waiting() -> Result<Launch> {
        Launch::spawn(
            hidden(sys("cmd.exe"))
                .args(["/d", "/q", "/c", "set /p hz_wait="])
                .stdin(std::process::Stdio::piped()),
        )
    }
    #[test]
    fn cancelled_or_timed_out_launch_terminates_only_its_own_job() -> Result<()> {
        for cancelled in [false, true] {
            let mut launch = waiting()?;
            let pid = launch.child.id();
            launch.check(pid)?;
            assert!(launch.check(std::process::id()).is_err());
            let h = Handle(unsafe { OpenProcess(0x100000, 0, pid) });
            let token = cancel::USER.child();
            if cancelled {
                token.stop();
            }
            let e = launch.wait(Some(&token), ms(75)).unwrap_err();
            assert_eq!(e.is::<cancel::Cancelled>(), cancelled);
            drop(launch);
            assert_eq!(unsafe { WaitForSingleObject(h.0, 1000) }, 0);
        }
        Ok(())
    }
    #[test]
    fn committed_launch_survives_job_handle_close() -> Result<()> {
        let mut launch = waiting()?;
        let mut input = launch.child.stdin.take().unwrap();
        let process = Handle(unsafe { OpenProcess(0x100000, 0, launch.child.id()) });
        launch.commit()?;
        assert_eq!(unsafe { WaitForSingleObject(process.0, 100) }, WAIT_TIMEOUT);
        input.write_all(b"done\r\n")?;
        drop(input);
        assert_eq!(unsafe { WaitForSingleObject(process.0, 2000) }, 0);
        Ok(())
    }
}
