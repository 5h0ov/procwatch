//! Bytes each process sent and received over the network, from the kernel's own network events
//! (ETW provider Microsoft-Windows-Kernel-Network). Windows keeps no per-process network counter;
//! Task Manager's Network column comes from the same kind of kernel trace. Starting a kernel
//! trace session needs administrator rights, so this runs only when procwatch is elevated.
//!
//! One real-time session ("procwatch-net") feeds a thread that only adds numbers into a map;
//! the process reader copies the map once per update. Sessions outlive the process that started
//! them, so `stop` must run at exit, and a session left over by a crash is stopped and restarted.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE,
    EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};

/// Microsoft-Windows-Kernel-Network.
const KERNEL_NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
/// KERNEL_NETWORK_KEYWORD_IPV4 | KERNEL_NETWORK_KEYWORD_IPV6 (the provider's manifest).
const KEYWORDS_IPV4_IPV6: u64 = 0x10 | 0x20;
const SESSION_NAME: &str = "procwatch-net";

/// Data events in the provider's manifest (`wevtutil gp Microsoft-Windows-Kernel-Network /ge /gm`):
/// TCPv4 sent 10 / received 11, TCPv6 26 / 27, UDPv4 42 / 43, UDPv6 58 / 59. Their opcodes match
/// the classic kernel TcpIp/UdpIp Send (10) and Recv (11) events that System Informer counts.
/// Not counted: connect, accept, disconnect, reconnect, and above all retransmit (14 / 30) and
/// "copied data on behalf of user" (18 / 34), which repeat bytes already counted as sent or received.
const SENT: [u16; 4] = [10, 26, 42, 58];
const RECEIVED: [u16; 4] = [11, 27, 43, 59];

/// Cumulative (sent, received) bytes by PID since the session started, up to `SETTLE` ago.
static TOTALS: LazyLock<Mutex<HashMap<u32, (u64, u64)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Events not yet in `TOTALS`: (timestamp as FILETIME, PID, sent?, bytes).
static PENDING: Mutex<Vec<(i64, u32, bool, u32)>> = Mutex::new(Vec::new());
/// Windows hands real-time events over in batches, not always on time: counted on arrival, a
/// second that received several seconds' worth showed 4x the real rate (a 16.8 Mbps download
/// read 67 Mbps) and the next ones nothing. So bytes are counted by when they happened (each
/// event's own timestamp) and only up to this long ago, by when that period's events have all
/// arrived: steady, exact rates, a moment late (Task Manager's column lags too).
const SETTLE_MS: i64 = 1500;

/// Moves events older than `SETTLE_MS` from `PENDING` into `TOTALS`.
fn settle(totals: &mut HashMap<u32, (u64, u64)>) {
    // A real-time consumer gets timestamps already converted to FILETIME (100 ns since 1601),
    // whatever clock the session records with (no PROCESS_TRACE_MODE_RAW_TIMESTAMP), so "now" is
    // read on the same clock. (Comparing with QPC ticks counted nothing: every event looked new.)
    // SAFETY: no arguments; returns the current time.
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime() };
    let now = ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64;
    let cutoff = now - SETTLE_MS * 10_000;
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|&(ts, pid, sent, size)| {
        if ts > cutoff {
            return true;
        }
        let e = totals.entry(pid).or_default();
        if sent {
            e.0 += size as u64;
        } else {
            e.1 += size as u64;
        }
        false
    });
}
static RUNNING: AtomicBool = AtomicBool::new(false);
/// (bytes, events) per event id since the session started (diagnostics: `net_check`).
#[allow(clippy::declare_interior_mutable_const)]
const ZERO: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));
static BY_ID: [(AtomicU64, AtomicU64); 64] = [ZERO; 64];

/// Every PID's (sent, received) bytes so far, including PIDs that match no process (diagnostics).
pub fn raw_totals() -> HashMap<u32, (u64, u64)> {
    let mut m = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    settle(&mut m);
    m.clone()
}

/// Non-zero (event id, bytes, events) counted so far.
pub fn by_event_id() -> Vec<(u16, u64, u64)> {
    (0..64u16)
        .filter_map(|i| {
            let (b, n) = &BY_ID[i as usize];
            let n = n.load(Ordering::Relaxed);
            (n > 0).then(|| (i, b.load(Ordering::Relaxed), n))
        })
        .collect()
}
static TRIED: AtomicBool = AtomicBool::new(false);
/// The session's control handle, for `stop`.
static SESSION: AtomicU64 = AtomicU64::new(0);

/// Starts the session the first time it's asked for (only when elevated; the caller checks).
/// Returns whether it is running.
pub fn ensure_started() -> bool {
    if !TRIED.swap(true, Ordering::SeqCst) {
        RUNNING.store(start().is_some(), Ordering::SeqCst);
    }
    RUNNING.load(Ordering::SeqCst)
}

/// The totals so far, and forgets PIDs not in `live` (ended processes; a reused PID then starts
/// from zero, and the rate code skips its first reading by start time anyway). `None` while no
/// session runs, so no number is ever made up.
pub fn totals(live: &std::collections::HashSet<u32>) -> Option<HashMap<u32, (u64, u64)>> {
    if !RUNNING.load(Ordering::Relaxed) {
        return None;
    }
    let mut m = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    settle(&mut m);
    m.retain(|pid, _| live.contains(pid));
    Some(m.clone())
}

/// EVENT_TRACE_PROPERTIES followed by room for the session name, as StartTraceW and ControlTraceW
/// want it. `u64`s keep it aligned.
fn properties() -> Vec<u64> {
    let size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 1024;
    let mut buf = vec![0u64; size.div_ceil(8)];
    // SAFETY: the buffer is zeroed, aligned and larger than the struct.
    let p = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    p.Wnode.BufferSize = (buf.len() * 8) as u32;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // QueryPerformanceCounter timestamps: cheapest, and only byte counts are read anyway.
    p.Wnode.ClientContext = 1;
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    // Hand events over once a second (the default waits until a buffer fills).
    p.FlushTimer = 1;
    p.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    buf
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn start() -> Option<()> {
    let name = wide(SESSION_NAME);
    let mut handle = CONTROLTRACE_HANDLE::default();
    let mut props = properties();
    // SAFETY: `props` is a properly sized EVENT_TRACE_PROPERTIES buffer; `name` is NUL-terminated.
    let mut err = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), props.as_mut_ptr() as _) };
    if err == ERROR_ALREADY_EXISTS {
        // Left over from a procwatch that was force-killed: stop it and start afresh.
        stop_leftover();
        props = properties();
        err = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), props.as_mut_ptr() as _) };
    }
    if err != ERROR_SUCCESS {
        return None;
    }
    SESSION.store(handle.Value, Ordering::SeqCst);
    stop_on_any_exit();
    let enabled = unsafe {
        EnableTraceEx2(
            handle,
            &KERNEL_NETWORK,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_INFORMATION as u8,
            KEYWORDS_IPV4_IPV6,
            0,
            0,
            None,
        )
    };
    if enabled != ERROR_SUCCESS {
        stop();
        return None;
    }
    let mut logger = wide(SESSION_NAME);
    let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(logger.as_mut_ptr()), ..Default::default() };
    log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    log.Anonymous2.EventRecordCallback = Some(on_event);
    // SAFETY: `log` is filled in for a real-time, event-record consumer; OpenTraceW copies what it needs.
    let trace = unsafe { OpenTraceW(&mut log) };
    // INVALID_PROCESSTRACE_HANDLE: all ones (only the low 32 bits on 32-bit Windows).
    if trace.Value == u64::MAX || trace.Value == u32::MAX as u64 {
        stop();
        return None;
    }
    let spawned = std::thread::Builder::new().name("procwatch-net-etw".into()).spawn(move || {
        let trace = PROCESSTRACE_HANDLE { Value: trace.Value };
        // Blocks, calling `on_event`, until the session is stopped.
        unsafe {
            let _ = ProcessTrace(&[trace], None, None);
            let _ = CloseTrace(trace);
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        stop();
        return None;
    }
    Some(())
}

/// Sessions outlive the process that started them, so every way out stops it, not just a normal
/// exit: Ctrl+C, Ctrl+Break, closing the console, sign-out and shutdown (console handler, which
/// GUI processes also receive for sign-out and shutdown), and a panic. Only a forced kill
/// (`taskkill /F`, End task) runs no code at all; that session is replaced at the next elevated
/// start, and Windows removes it at restart. A session with no reader just drops events: nothing is
/// written anywhere, and only an administrator could attach to it.
fn stop_on_any_exit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        unsafe extern "system" fn on_ctrl(_kind: u32) -> windows::core::BOOL {
            stop();
            // Not handled: the default action (ending the process) still follows.
            false.into()
        }
        // SAFETY: a plain function pointer that lives for the whole process.
        unsafe {
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), true);
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            stop();
            previous(info);
        }));
    });
}

/// Stops a session with our name that no handle of ours points to (one left by a killed procwatch).
fn stop_leftover() {
    let name = wide(SESSION_NAME);
    let mut props = properties();
    // SAFETY: `props` is a properly sized EVENT_TRACE_PROPERTIES buffer; `name` is NUL-terminated.
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            props.as_mut_ptr() as _,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

/// Stops the session, so none stays behind in the system after procwatch exits.
pub fn stop() {
    let h = SESSION.swap(0, Ordering::SeqCst);
    if h == 0 {
        return;
    }
    RUNNING.store(false, Ordering::SeqCst);
    let mut props = properties();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE { Value: h },
            PCWSTR::null(),
            props.as_mut_ptr() as _,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

/// Called by ProcessTrace for every event: no logging, just a push onto a queue that keeps its
/// capacity between drains (so no allocation once it has grown to a second's worth).
unsafe extern "system" fn on_event(ev: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record for the duration of the call.
    let ev = unsafe { &*ev };
    if ev.EventHeader.ProviderId != KERNEL_NETWORK {
        return;
    }
    let id = ev.EventHeader.EventDescriptor.Id;
    let sent = SENT.contains(&id);
    if !sent && !RECEIVED.contains(&id) {
        return;
    }
    // Every data event starts with PID (UInt32) then size (UInt32): the provider's templates
    // (e.g. "TcpIpOrUdpIpArgs": PID, size, daddr, saddr, dport, sport, ...), the same layout as
    // the classic TcpIp_TypeGroup1 events.
    if ev.UserDataLength < 8 || ev.UserData.is_null() {
        return;
    }
    let d = ev.UserData as *const u8;
    // SAFETY: at least 8 bytes of user data were checked above; they may be unaligned.
    let (pid, size) = unsafe { ((d as *const u32).read_unaligned(), (d.add(4) as *const u32).read_unaligned()) };
    // Bytes and events per event id, for `net_check` to show what Windows actually sends.
    if let Some(slot) = BY_ID.get(id as usize) {
        slot.0.fetch_add(size as u64, Ordering::Relaxed);
        slot.1.fetch_add(1, Ordering::Relaxed);
    }
    // Queued with its own time; `settle` counts it once its second is complete (see `SETTLE_MS`).
    // The queue is drained every update, so it holds at most a couple of seconds of events.
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push((ev.EventHeader.TimeStamp, pid, sent, size));
}
