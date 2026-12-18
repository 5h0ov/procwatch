//! Network adapters that are up: send/receive rates from the interface byte counters, link speed,
//! and IP addresses. Loopback, tunnels and virtual filter interfaces are left out.
use procwatch_core::hardware::Nic;
use procwatch_core::rates::CounterRates;
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetAdaptersAddresses, GetIfEntry2, GetIfTable2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

/// Listing adapters and their IPs is slow (~7 ms); do it occasionally and only read the byte
/// counters of known adapters on each tick.
const RELIST: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct NetReader {
    rates: CounterRates,
    adapters: Vec<Nic>,
    listed_at: Option<Instant>,
}

static CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once since the last call if Windows reported an interface change (connected,
/// disconnected, address changed). Registers for the notification on first use; the callback
/// only sets a flag, so it costs nothing between changes.
fn changes_seen() -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::IpHelper::{
        NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
    };
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    unsafe extern "system" fn on_change(
        _ctx: *const core::ffi::c_void,
        _row: *const MIB_IPINTERFACE_ROW,
        _t: MIB_NOTIFICATION_TYPE,
    ) {
        CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    REGISTERED.call_once(|| {
        let mut handle = HANDLE::default();
        // SAFETY: a plain callback that lives for the process; the handle is never cancelled
        // (the notification is wanted until procwatch exits).
        unsafe {
            let _ = NotifyIpInterfaceChange(AF_UNSPEC, Some(on_change), None, false, &mut handle);
        }
    });
    CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed)
}

fn utf16(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn index_of(n: &Nic) -> u32 {
    n.id.trim_start_matches("nic").parse().unwrap_or(0)
}

impl NetReader {
    pub fn sample(&mut self) -> Vec<Nic> {
        let now = Instant::now();
        // An adapter that connects (Wi-Fi joining a network, a cable plugged in) would otherwise
        // only appear at the next 30 s listing, which looked like a missing page. Windows tells us
        // when any interface changes; then list again at once.
        let changed = changes_seen();
        if changed || self.listed_at.is_none_or(|t| t.elapsed() >= RELIST) {
            self.adapters = list();
            self.listed_at = Some(now);
        }
        let mut out = Vec::with_capacity(self.adapters.len());
        for a in &self.adapters {
            let mut row = MIB_IF_ROW2 { InterfaceIndex: index_of(a), ..Default::default() };
            if unsafe { GetIfEntry2(&mut row) }.is_err() || row.OperStatus != IfOperStatusUp {
                // Gone or down since the last listing; re-list on the next tick.
                self.listed_at = None;
                continue;
            }
            let mut n = a.clone();
            n.send_bps = self.rates.rate(&format!("{}/out", n.id), row.OutOctets, now);
            n.recv_bps = self.rates.rate(&format!("{}/in", n.id), row.InOctets, now);
            n.link_bps = (row.ReceiveLinkSpeed != u64::MAX && row.ReceiveLinkSpeed > 0).then_some(row.ReceiveLinkSpeed);
            out.push(n);
        }
        let keep: Vec<String> = out.iter().flat_map(|n| [format!("{}/out", n.id), format!("{}/in", n.id)]).collect();
        self.rates.retain(&keep.iter().map(String::as_str).collect::<Vec<_>>());
        out
    }
}

/// Physical adapters that are up, with names and IPs (rates filled per tick).
fn list() -> Vec<Nic> {
    let ips = addresses();
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return Vec::new();
    }
    let rows = unsafe { std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) };
    let mut out = Vec::new();
    for r in rows {
        // Bit 0 = HardwareInterface. Skips WFP/QoS filter copies that duplicate each real adapter.
        let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
        if r.OperStatus != IfOperStatusUp
            || !hardware
            || r.Type == IF_TYPE_SOFTWARE_LOOPBACK
            || r.Type == IF_TYPE_TUNNEL
        {
            continue;
        }
        let (ipv4, ipv6) = ips.get(&r.InterfaceIndex).cloned().unwrap_or_default();
        let alias = utf16(&r.Alias);
        out.push(Nic {
            id: format!("nic{}", r.InterfaceIndex),
            name: if alias.is_empty() { utf16(&r.Description) } else { alias },
            ipv4,
            ipv6,
            ..Default::default()
        });
    }
    unsafe { FreeMibTable(table as *const _) };
    out
}

type Ips = (Vec<String>, Vec<String>);

/// IPv4 and IPv6 addresses per interface index.
fn addresses() -> HashMap<u32, Ips> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut len = 16 * 1024u32;
    let mut buf = vec![0u64; len as usize / 8];
    loop {
        let rc =
            unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut len) };
        if rc == 111 {
            // ERROR_BUFFER_OVERFLOW: `len` now holds the size needed.
            buf = vec![0u64; len as usize / 8 + 1];
            continue;
        }
        if rc != 0 {
            return HashMap::new();
        }
        break;
    }
    let mut out = HashMap::new();
    let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !a.is_null() {
        let ad = unsafe { &*a };
        let index = unsafe { ad.Anonymous1.Anonymous.IfIndex };
        let mut ips: Ips = Default::default();
        let mut u = ad.FirstUnicastAddress;
        while !u.is_null() {
            let ua = unsafe { &*u };
            let sa = ua.Address.lpSockaddr;
            if !sa.is_null() {
                match unsafe { (*sa).sa_family } {
                    f if f == AF_INET => {
                        let s = unsafe { &*(sa as *const SOCKADDR_IN) };
                        ips.0.push(Ipv4Addr::from(u32::from_be(unsafe { s.sin_addr.S_un.S_addr })).to_string());
                    }
                    f if f == AF_INET6 => {
                        let s = unsafe { &*(sa as *const SOCKADDR_IN6) };
                        ips.1.push(Ipv6Addr::from(unsafe { s.sin6_addr.u.Byte }).to_string());
                    }
                    _ => {}
                }
            }
            u = ua.Next;
        }
        out.insert(index, ips);
        a = ad.Next;
    }
    out
}
