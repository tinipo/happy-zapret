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
    let bytes = u32::try_from(size_of_val(&info))?;
    // SAFETY: job is live and the pointer and byte count describe the
    // extended limits structure expected by this information class.
    if unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            bytes,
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
    // SAFETY: owned handles outlive the enumeration. Thread32First/Next
    // write to a correctly sized local entry. Only resume a verified owner.
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error()).context("нет снимка потоков запуска");
        }
        let mut entry = THREADENTRY32 {
            dwSize: u32::try_from(size_of::<THREADENTRY32>())?,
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
                    !thread.0.is_null()
                        && GetProcessIdOfThread(thread.0) == pid
                        && ResumeThread(thread.0) == 1,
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
        // SAFETY: null arguments request a private unnamed job with default ACL.
        let job = Handle(unsafe { CreateJobObjectW(null(), null()) });
        ensure!(!job.0.is_null(), "нет группы для запуска");
        limit(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        let mut child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        // SAFETY: job and child handles remain live until assignment completes.
        if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } == 0 {
            let error = std::io::Error::last_os_error();
            // A suspended process cannot exit normally. Never wait without
            // a deadline if Windows rejected the assignment or termination.
            if let Err(kill) = child.kill() {
                if child.try_wait()?.is_none() {
                    bail!("не удалось ограничить запуск ({error}) и завершить процесс ({kill})");
                }
            }
            ensure!(
                // SAFETY: child still owns the process handle and the wait is bounded.
                unsafe { WaitForSingleObject(child.as_raw_handle(), 2500) } == WAIT_OBJECT_0,
                "не удалось подтвердить остановку запуска ({error})"
            );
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
        // SAFETY: this opens a non-inheritable process handle, owned by Handle.
        let process = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
        if process.0.is_null() {
            return Err(std::io::Error::last_os_error()).context("не удалось проверить процесс");
        }
        let mut member = 0;
        ensure!(
            // SAFETY: both handles are valid and member is a writable BOOL.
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
        // SAFETY: this launch owns the job until after Drop. Accounting
        // writes only to the correctly sized local record while the job drains.
        unsafe {
            // Wait for the process list to drain before recovery starts.
            if TerminateJobObject(self.job.0, 1) == 0 {
                return;
            }
            let start = Instant::now();
            let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let Ok(bytes) = u32::try_from(size_of_val(&stats)) else {
                return;
            };
            while QueryInformationJobObject(
                self.job.0,
                JobObjectBasicAccountingInformation,
                (&raw mut stats).cast(),
                bytes,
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
