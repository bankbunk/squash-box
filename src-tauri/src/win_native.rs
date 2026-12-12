use std::path::Path;
use std::process::Command;

use crate::models::{AfterFinishAction, CpuPriority};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
#[cfg(windows)]
const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;

pub fn configure_hidden_command(cmd: &mut Command, priority: Option<&CpuPriority>) {
    #[cfg(windows)]
    {
        let p_flag = match priority {
            Some(CpuPriority::Eco) => IDLE_PRIORITY_CLASS,
            Some(CpuPriority::Background) => BELOW_NORMAL_PRIORITY_CLASS,
            Some(CpuPriority::Normal) | None => NORMAL_PRIORITY_CLASS,
        };
        cmd.creation_flags(CREATE_NO_WINDOW | p_flag);
    }
    #[cfg(not(windows))]
    {
        let _ = (cmd, priority);
    }
}

pub fn configure_tokio_hidden_command(
    cmd: &mut tokio::process::Command,
    priority: Option<&CpuPriority>,
) {
    #[cfg(windows)]
    {
        let p_flag = match priority {
            Some(CpuPriority::Eco) => IDLE_PRIORITY_CLASS,
            Some(CpuPriority::Background) => BELOW_NORMAL_PRIORITY_CLASS,
            Some(CpuPriority::Normal) | None => NORMAL_PRIORITY_CLASS,
        };
        cmd.creation_flags(CREATE_NO_WINDOW | p_flag);
    }
    #[cfg(not(windows))]
    {
        let _ = (cmd, priority);
    }
}

pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("explorer.exe");
        if path.is_dir() {
            cmd.arg(path);
        } else {
            cmd.arg(format!("/select,{}", path.display()));
        }
        cmd.spawn()
            .map_err(|e| format!("Failed opening Explorer: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn open_with_default_app(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("Video file no longer exists on disk.".into());
    }
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let mut target: Vec<u16> = path.as_os_str().encode_wide().collect();
        target.push(0);
        let res = win_ffi::ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
        if res <= 32 {
            return Err(format!("Could not open file in default player (code {res})."));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(windows)]
mod win_ffi {
    use core::ffi::c_void;

    pub type Handle = *mut c_void;

    pub const PROCESS_TERMINATE: u32 = 0x0001;
    pub const PROCESS_SET_QUOTA: u32 = 0x0100;
    pub const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

    pub const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    pub const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    pub const ES_CONTINUOUS: u32 = 0x8000_0000;
    pub const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct JobObjectBasicLimitInformation {
        pub per_process_user_time_limit: i64,
        pub per_job_user_time_limit: i64,
        pub limit_flags: u32,
        pub minimum_working_set_size: usize,
        pub maximum_working_set_size: usize,
        pub active_process_limit: u32,
        pub affinity: usize,
        pub priority_class: u32,
        pub scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct IoCounters {
        pub read_operation_count: u64,
        pub write_operation_count: u64,
        pub other_operation_count: u64,
        pub read_transfer_count: u64,
        pub write_transfer_count: u64,
        pub other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct JobObjectExtendedLimitInformation {
        pub basic_limit_information: JobObjectBasicLimitInformation,
        pub io_info: IoCounters,
        pub process_memory_limit: usize,
        pub job_memory_limit: usize,
        pub peak_process_memory_used: usize,
        pub peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> Handle;
        pub fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        pub fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> i32;
        pub fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> Handle;
        pub fn TerminateProcess(h_process: Handle, u_exit_code: u32) -> i32;
        pub fn CloseHandle(h_object: Handle) -> i32;
        pub fn SetThreadExecutionState(es_flags: u32) -> u32;
        pub fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        pub fn NtSuspendProcess(process_handle: Handle) -> i32;
        pub fn NtResumeProcess(process_handle: Handle) -> i32;
    }

    #[link(name = "powrprof")]
    extern "system" {
        pub fn SetSuspendState(b_hibernate: u8, b_force: u8, b_wakeup_events_disabled: u8) -> u8;
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn MessageBeep(u_type: u32) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        pub fn ShellExecuteW(
            hwnd: Handle,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }
}

/// Ensures every spawned FFmpeg process terminates cleanly if Squash Box exits or crashes.
pub struct JobGuard {
    #[cfg(windows)]
    handle: win_ffi::Handle,
}

unsafe impl Send for JobGuard {}
unsafe impl Sync for JobGuard {}

impl JobGuard {
    pub fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            let job = win_ffi::CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if !job.is_null() {
                let mut info = win_ffi::JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = win_ffi::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = win_ffi::SetInformationJobObject(
                    job,
                    win_ffi::JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<win_ffi::JobObjectExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    win_ffi::CloseHandle(job);
                    return Self {
                        handle: std::ptr::null_mut(),
                    };
                }
            }
            Self { handle: job }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    pub fn assign_pid(&self, pid: u32) {
        #[cfg(windows)]
        unsafe {
            if self.handle.is_null() {
                return;
            }
            let proc_handle = win_ffi::OpenProcess(
                win_ffi::PROCESS_SET_QUOTA | win_ffi::PROCESS_TERMINATE,
                0,
                pid,
            );
            if !proc_handle.is_null() {
                let _ = win_ffi::AssignProcessToJobObject(self.handle, proc_handle);
                win_ffi::CloseHandle(proc_handle);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.handle.is_null() {
                win_ffi::CloseHandle(self.handle);
            }
        }
    }
}

pub fn suspend_process(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        let h = win_ffi::OpenProcess(win_ffi::PROCESS_SUSPEND_RESUME, 0, pid);
        if h.is_null() {
            return false;
        }
        let status = win_ffi::NtSuspendProcess(h);
        win_ffi::CloseHandle(h);
        status == 0
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

pub fn resume_process(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        let h = win_ffi::OpenProcess(win_ffi::PROCESS_SUSPEND_RESUME, 0, pid);
        if h.is_null() {
            return false;
        }
        let status = win_ffi::NtResumeProcess(h);
        win_ffi::CloseHandle(h);
        status == 0
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

pub fn terminate_process(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        let h = win_ffi::OpenProcess(win_ffi::PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = win_ffi::TerminateProcess(h, 1);
        win_ffi::CloseHandle(h);
        ok != 0
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

pub fn set_sleep_prevention(active: bool) {
    #[cfg(windows)]
    unsafe {
        let flags = if active {
            win_ffi::ES_CONTINUOUS | win_ffi::ES_SYSTEM_REQUIRED
        } else {
            win_ffi::ES_CONTINUOUS
        };
        win_ffi::SetThreadExecutionState(flags);
    }
    #[cfg(not(windows))]
    {
        let _ = active;
    }
}

pub fn free_disk_bytes(dir: &Path) -> Option<u64> {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
        wide.push(0);
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        let ok = win_ffi::GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free);
        if ok != 0 {
            Some(avail)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        None
    }
}

pub fn execute_after_finish(action: &AfterFinishAction) -> Result<(), String> {
    #[cfg(windows)]
    match action {
        AfterFinishAction::Nothing => Ok(()),
        AfterFinishAction::Beep => {
            unsafe {
                win_ffi::MessageBeep(0x0000_0040);
            }
            Ok(())
        }
        AfterFinishAction::Sleep => {
            set_sleep_prevention(false);
            unsafe {
                win_ffi::SetSuspendState(0, 0, 0);
            }
            Ok(())
        }
        AfterFinishAction::Shutdown => {
            set_sleep_prevention(false);
            let mut cmd = Command::new("shutdown.exe");
            cmd.args(["/s", "/t", "5", "/c", "Squash Box completed all encodes."]);
            configure_hidden_command(&mut cmd, None);
            cmd.spawn()
                .map_err(|e| format!("Failed initiating shutdown: {e}"))?;
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = action;
        Ok(())
    }
}

pub fn detect_gpu_name() -> Option<String> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let class_key = hklm
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}")
            .ok()?;

        let mut gpus: Vec<String> = Vec::new();
        for sub in class_key.enum_keys().flatten() {
            if sub.len() == 4 && sub.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(dev) = class_key.open_subkey(&sub) {
                    if let Ok(desc) = dev.get_value::<String, _>("DriverDesc") {
                        let trimmed = desc.trim().to_string();
                        let low = trimmed.to_ascii_lowercase();
                        if !trimmed.is_empty()
                            && !low.contains("basic display")
                            && !low.contains("virtual")
                            && !low.contains("remote")
                        {
                            gpus.push(trimmed);
                        }
                    }
                }
            }
        }
        // Prefer discrete NVIDIA / AMD Radeon RX / Intel Arc if multiple adapters exist (e.g. Optimus laptop)
        gpus.sort_by_key(|name| {
            let low = name.to_ascii_lowercase();
            if low.contains("rtx") || low.contains("gtx") || low.contains("radeon rx") || low.contains("arc") {
                0
            } else if low.contains("nvidia") || low.contains("amd") {
                1
            } else {
                2
            }
        });
        gpus.into_iter().next()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;

    #[test]
    fn job_object_struct_size_matches_win64() {
        assert_eq!(
            std::mem::size_of::<win_ffi::JobObjectBasicLimitInformation>(),
            64
        );
        assert_eq!(std::mem::size_of::<win_ffi::IoCounters>(), 48);
        assert_eq!(
            std::mem::size_of::<win_ffi::JobObjectExtendedLimitInformation>(),
            144
        );
    }

    #[test]
    fn job_guard_creates_valid_object() {
        let g = JobGuard::new();
        assert!(!g.handle.is_null());
    }
}
