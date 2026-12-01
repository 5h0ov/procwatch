//! Signed-in users, from Windows' session list (what Task Manager's Users tab shows).
use procwatch_core::users::UserSession;
use windows::core::PWSTR;
use windows::Win32::System::RemoteDesktop::{
    WTSActive, WTSDomainName, WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
    WTS_INFO_CLASS, WTS_SESSION_INFOW,
};

fn query(session: u32, class: WTS_INFO_CLASS) -> Option<String> {
    let mut buf = PWSTR::null();
    let mut bytes = 0u32;
    unsafe { WTSQuerySessionInformationW(None, session, class, &mut buf, &mut bytes) }.ok()?;
    let s = unsafe { buf.to_string() }.ok();
    unsafe { WTSFreeMemory(buf.0 as *mut _) };
    s.filter(|s| !s.is_empty())
}

/// Sessions with someone signed in (session 0, where services run, has no user and is skipped).
pub fn user_sessions() -> Vec<UserSession> {
    let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0u32;
    if unsafe { WTSEnumerateSessionsW(None, 0, 1, &mut list, &mut count) }.is_err() {
        return Vec::new();
    }
    let sessions = unsafe { std::slice::from_raw_parts(list, count as usize) };
    let out = sessions
        .iter()
        .filter_map(|s| {
            let user = query(s.SessionId, WTSUserName)?;
            Some(UserSession {
                session_id: s.SessionId,
                user,
                domain: query(s.SessionId, WTSDomainName),
                active: s.State == WTSActive,
            })
        })
        .collect();
    unsafe { WTSFreeMemory(list as *mut _) };
    out
}
