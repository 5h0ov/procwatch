//! Process list from one `NtQuerySystemInformation(SystemProcessInformation)` call, the same
//! source Task Manager uses. It needs no per-process handle, so protected processes are listed
//! with their numbers too. Facts that need a handle (path, command line, user, ...) are read once
//! per process and cached; see `details.rs`.
use super::details::{self, read_unicode, DescriptionCache, HandleDetails, UnicodeString};
use procwatch_core::model::{Pid, ProcessSample, Status};
use procwatch_core::source::ProcessSource;
use std::collections::{HashMap, HashSet};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;

const SYSTEM_PROCESS_INFORMATION_CLASS: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
/// KTHREAD_STATE Waiting and KWAIT_REASON Suspended.
const THREAD_STATE_WAITING: u32 = 5;
const WAIT_REASON_SUSPENDED: u32 = 5;

/// Full layout of SYSTEM_PROCESS_INFORMATION (the `windows` crate hides several fields as
/// reserved, including private working set and cycle time). Followed in memory by
/// `number_of_threads` SYSTEM_THREAD_INFORMATION records.
#[repr(C)]
struct SysProcInfo {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[repr(C)]
struct SysThreadInfo {
    kernel_time: i64,
    user_time: i64,
    create_time: i64,
    wait_time: u32,
    start_address: usize,
    client_id: [usize; 2],
    priority: i32,
    base_priority: i32,
    context_switches: u32,
    thread_state: u32,
    wait_reason: u32,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(std::mem::size_of::<SysProcInfo>() == 0x100);
    assert!(std::mem::size_of::<SysThreadInfo>() == 0x50);
};

struct WinProcesses {
    buf: Vec<u64>, // u64 for 8-byte alignment
    details: HashMap<(Pid, i64), HandleDetails>,
    descriptions: DescriptionCache,
}

pub fn process_source() -> Box<dyn ProcessSource> {
    Box::new(WinProcesses {
        buf: vec![0; 256 * 1024 / 8],
        details: HashMap::new(),
        descriptions: DescriptionCache::default(),
    })
}

impl ProcessSource for WinProcesses {
    fn sample(&mut self) -> anyhow::Result<Vec<ProcessSample>> {
        self.query()?;
        let mut out = Vec::with_capacity(512);
        let mut seen = Vec::with_capacity(512);
        let base = self.buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            // SAFETY: the kernel filled `buf` with a chain of SYSTEM_PROCESS_INFORMATION records;
            // offsets come from the kernel and stay within the returned length.
            let p = unsafe { &*(base.add(offset) as *const SysProcInfo) };
            let threads = unsafe {
                std::slice::from_raw_parts(
                    base.add(offset + std::mem::size_of::<SysProcInfo>()) as *const SysThreadInfo,
                    p.number_of_threads as usize,
                )
            };
            let pid = p.unique_process_id as Pid;
            let name = if pid == 0 {
                "System Idle Process".to_string()
            } else {
                unsafe { read_unicode(&p.image_name) }.unwrap_or_default()
            };
            let key = (pid, p.create_time);
            seen.push(key);
            let descriptions = &mut self.descriptions;
            let d = self.details.entry(key).or_insert_with(|| details::read(pid, descriptions)).clone();
            let suspended = pid != 0
                && !threads.is_empty()
                && threads
                    .iter()
                    .all(|t| t.thread_state == THREAD_STATE_WAITING && t.wait_reason == WAIT_REASON_SUSPENDED);
            out.push(ProcessSample {
                pid,
                parent: (pid != 0).then_some(p.inherited_from_unique_process_id as Pid),
                name,
                exe_path: d.exe_path,
                cmdline: d.cmdline,
                // The idle process has no real start time; Windows reports a meaningless value for it.
                start_time: (pid != 0 && p.create_time != 0)
                    .then_some(super::filetime_to_unix_ms(p.create_time as u64)),
                // Task Manager's "Memory" column is the private working set.
                private_bytes: Some(p.working_set_private_size as u64),
                commit_bytes: Some(p.private_page_count as u64),
                cpu_time_100ns: Some((p.user_time + p.kernel_time) as u64),
                cpu_cycles: Some(p.cycle_time),
                threads: Some(p.number_of_threads),
                handles: Some(p.handle_count),
                disk_read_bytes: Some(p.read_transfer_count as u64),
                disk_write_bytes: Some(p.write_transfer_count as u64),
                status: if suspended { Status::Suspended } else { Status::Running },
                details: d.details,
                working_set: Some(p.working_set_size as u64),
                peak_working_set: Some(p.peak_working_set_size as u64),
                paged_pool: Some(p.quota_paged_pool_usage as u64),
                nonpaged_pool: Some(p.quota_non_paged_pool_usage as u64),
                page_faults: Some(p.page_fault_count as u64),
                hard_faults: Some(p.hard_fault_count as u64),
                read_ops: Some(p.read_operation_count as u64),
                write_ops: Some(p.write_operation_count as u64),
                base_priority: Some(p.base_priority),
                session_id: Some(p.session_id),
                net_sent_bytes: None,
                net_recv_bytes: None,
            });
            if p.next_entry_offset == 0 {
                break;
            }
            offset += p.next_entry_offset as usize;
        }
        // Network bytes come from a kernel trace, started on first use (administrators only). A
        // process with no traffic yet has 0; without the trace every process stays `None`.
        if crate::caps().process_network && super::net_etw::ensure_started() {
            let live: HashSet<Pid> = out.iter().map(|s| s.pid).collect();
            if let Some(net) = super::net_etw::totals(&live) {
                for s in &mut out {
                    let (sent, recv) = net.get(&s.pid).copied().unwrap_or_default();
                    s.net_sent_bytes = Some(sent);
                    s.net_recv_bytes = Some(recv);
                }
            }
        }
        if self.details.len() > seen.len() * 2 {
            let live: HashSet<_> = seen.into_iter().collect();
            self.details.retain(|k, _| live.contains(k));
        }
        Ok(out)
    }
}

impl WinProcesses {
    fn query(&mut self) -> anyhow::Result<()> {
        loop {
            let mut needed = 0u32;
            let bytes = (self.buf.len() * 8) as u32;
            let status = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_INFORMATION_CLASS,
                    self.buf.as_mut_ptr().cast(),
                    bytes,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let want = (needed as usize).max(bytes as usize) * 5 / 4;
                self.buf = vec![0; want / 8 + 1];
                continue;
            }
            status.ok()?;
            return Ok(());
        }
    }
}

/// Helpers for tests only.
pub mod test_support {
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSuspendProcess(h: windows::Win32::Foundation::HANDLE) -> i32;
        fn NtResumeProcess(h: windows::Win32::Foundation::HANDLE) -> i32;
    }

    pub fn suspend(pid: u32, suspend: bool) {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
        unsafe {
            let h = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid).expect("open for suspend");
            if suspend {
                NtSuspendProcess(h)
            } else {
                NtResumeProcess(h)
            };
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}
