//! Child-process helpers.
//!
//! The release build is a windowless GUI app (`windows_subsystem = "windows"`),
//! so on Windows every spawned console tool (ffmpeg, ffprobe, resourcecompiler,
//! vpk-helper, curl, tar, reg) would otherwise pop its own console window — a
//! compile run flashes dozens of them. `quiet()` creates the command with
//! CREATE_NO_WINDOW so children run invisibly; their stdout/stderr are still
//! captured normally via `.output()`. Dev builds have a console the children
//! would inherit, which is why this only ever showed up in the packaged exe.
//!
//! Do NOT use this for processes that are *supposed* to show a window (the
//! dedicated server console in `host.rs` uses CREATE_NEW_CONSOLE instead).

use std::ffi::OsStr;
use std::process::Command;

/// `Command::new`, but the child gets no console window on Windows.
pub fn quiet(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    hide_window(&mut cmd);
    cmd
}

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_cmd: &mut Command) {}

// ---------------------------------------------------------------------------
// Process trees.
//
// A tool started with CREATE_NO_WINDOW that raises a prompt (Steam not
// signed in, a second Workshop Tools instance holding a lock) waits forever
// on a window nobody can see, and killing just the tool leaves any helpers it
// started alive - holding our output pipes open and blocking the next run.
// `ProcTree` puts the child in a Job Object: every process it starts joins
// the job, `kill_all` ends them together, dropping the guard ends whatever is
// still running, and the job's CPU accounting tells "busy" from "idle".

/// Guard over a child process and everything it starts.
pub struct ProcTree {
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
}

// The job handle is a kernel object handle: safe to use from any thread.
unsafe impl Send for ProcTree {}

impl ProcTree {
    /// Put `child` (and any process it starts from now on) in a new job.
    /// Never fails: without a job the guard is a no-op and callers fall back
    /// to plain `Child::kill`.
    #[cfg(windows)]
    pub fn attach(child: &std::process::Child) -> ProcTree {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return ProcTree { job };
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, child.as_raw_handle() as _);
            ProcTree { job }
        }
    }

    #[cfg(not(windows))]
    pub fn attach(_child: &std::process::Child) -> ProcTree {
        ProcTree {}
    }

    /// Total CPU seconds every process in the tree has used so far. None
    /// when unknown (no job, not Windows) - callers then skip idle checks.
    #[cfg(windows)]
    pub fn cpu_secs(&self) -> Option<f64> {
        use windows_sys::Win32::System::JobObjects::*;
        if self.job.is_null() {
            return None;
        }
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            let ok = QueryInformationJobObject(
                self.job,
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            );
            // 100 ns units.
            (ok != 0).then(|| (info.TotalUserTime + info.TotalKernelTime) as f64 / 1e7)
        }
    }

    #[cfg(not(windows))]
    pub fn cpu_secs(&self) -> Option<f64> {
        None
    }

    /// End every process in the tree now.
    #[cfg(windows)]
    pub fn kill_all(&self) {
        if !self.job.is_null() {
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 1);
            }
        }
    }

    #[cfg(not(windows))]
    pub fn kill_all(&self) {}
}

impl Drop for ProcTree {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE: closing the last handle ends any process still
        // in the job (helpers that outlived the tool).
        #[cfg(windows)]
        if !self.job.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.job);
            }
        }
    }
}

/// Running processes whose executable file name is `exe_name` (case-
/// insensitive, e.g. "resourcecompiler.exe"), with their full image path when
/// it can be read. Empty off Windows.
#[cfg(windows)]
pub fn processes_named(exe_name: &str) -> Vec<(u32, Option<std::path::PathBuf>)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let want = exe_name.to_ascii_lowercase();
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase();
            if name == want {
                out.push((e.th32ProcessID, image_path(e.th32ProcessID)));
            }
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(not(windows))]
pub fn processes_named(_exe_name: &str) -> Vec<(u32, Option<std::path::PathBuf>)> {
    Vec::new()
}

#[cfg(windows)]
fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| std::ffi::OsString::from_wide(&buf[..len as usize]).into())
    }
}

/// End one process by id. true = it is gone (or was already).
#[cfg(windows)]
pub fn terminate_pid(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return image_path(pid).is_none();
        }
        let ok = TerminateProcess(h, 1);
        CloseHandle(h);
        ok != 0
    }
}

#[cfg(not(windows))]
pub fn terminate_pid(_pid: u32) -> bool {
    false
}

/// Same file on disk? Case-insensitive, separator-agnostic, canonical when
/// both resolve (Windows paths only differ by case and slashes here).
pub fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| {
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        p.to_string_lossy()
            .trim_start_matches(r"\?\")
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}
