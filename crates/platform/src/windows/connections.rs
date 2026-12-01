//! TCP and UDP connections with their owning process, from the IP helper tables (what TCPView and
//! `netstat -ano` read). Closing works for IPv4 TCP only, and needs administrator rights.
use procwatch_core::actions::ActionError;
use procwatch_core::connections::{
    ipv4_from_net, ipv4_to_net, ipv6, port_from_net, port_to_net, Connection, ConnectionSource, Protocol, TcpState,
};
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, SetTcpEntry, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_LH, MIB_TCPROW_LH_0,
    MIB_TCPROW_OWNER_PID, MIB_TCP_STATE_DELETE_TCB, MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID,
    TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

pub fn connection_source() -> Box<dyn ConnectionSource> {
    Box::new(WinConnections)
}

struct WinConnections;

/// Fetches a table with the usual "ask for the size, then read" dance (retrying if it grew), and
/// returns its rows. Every table here starts with a u32 row count; rows begin 4 bytes in, except
/// that 8-byte-aligned buffers keep the cast to row types sound.
fn table<R: Copy>(fetch: impl Fn(Option<*mut core::ffi::c_void>, *mut u32) -> u32) -> Vec<R> {
    let mut size = 0u32;
    for _ in 0..4 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8).max(1)];
        let r = fetch(Some(buf.as_mut_ptr().cast()), &mut size);
        if r == ERROR_INSUFFICIENT_BUFFER.0 {
            continue;
        }
        if r != NO_ERROR.0 {
            return Vec::new();
        }
        let base = buf.as_ptr() as *const u8;
        let count = unsafe { *(base as *const u32) } as usize;
        // Rows start right after the count, aligned for the row type.
        let offset = std::mem::align_of::<R>().max(4);
        let rows = unsafe { std::slice::from_raw_parts(base.add(offset) as *const R, count) };
        return rows.to_vec();
    }
    Vec::new()
}

fn v6(addr: [u8; 16], port: u32, scope: u32) -> SocketAddr {
    SocketAddr::V6(SocketAddrV6::new(ipv6(addr), port_from_net(port), 0, scope))
}

impl ConnectionSource for WinConnections {
    fn list(&mut self) -> Result<Vec<Connection>, ActionError> {
        let mut out = Vec::new();
        let tcp4: Vec<MIB_TCPROW_OWNER_PID> =
            table(|b, s| unsafe { GetExtendedTcpTable(b, s, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0) });
        for r in tcp4 {
            let state = TcpState::from_mib(r.dwState);
            out.push(Connection {
                protocol: Protocol::Tcp,
                local: SocketAddr::new(IpAddr::V4(ipv4_from_net(r.dwLocalAddr)), port_from_net(r.dwLocalPort)),
                remote: (state != Some(TcpState::Listen))
                    .then(|| SocketAddr::new(IpAddr::V4(ipv4_from_net(r.dwRemoteAddr)), port_from_net(r.dwRemotePort))),
                state,
                pid: r.dwOwningPid,
            });
        }
        let tcp6: Vec<MIB_TCP6ROW_OWNER_PID> =
            table(|b, s| unsafe { GetExtendedTcpTable(b, s, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0) });
        for r in tcp6 {
            let state = TcpState::from_mib(r.dwState);
            out.push(Connection {
                protocol: Protocol::Tcp,
                local: v6(r.ucLocalAddr, r.dwLocalPort, r.dwLocalScopeId),
                remote: (state != Some(TcpState::Listen))
                    .then(|| v6(r.ucRemoteAddr, r.dwRemotePort, r.dwRemoteScopeId)),
                state,
                pid: r.dwOwningPid,
            });
        }
        let udp4: Vec<MIB_UDPROW_OWNER_PID> =
            table(|b, s| unsafe { GetExtendedUdpTable(b, s, false, AF_INET.0 as u32, UDP_TABLE_OWNER_PID, 0) });
        for r in udp4 {
            out.push(Connection {
                protocol: Protocol::Udp,
                local: SocketAddr::new(IpAddr::V4(ipv4_from_net(r.dwLocalAddr)), port_from_net(r.dwLocalPort)),
                remote: None,
                state: None,
                pid: r.dwOwningPid,
            });
        }
        let udp6: Vec<MIB_UDP6ROW_OWNER_PID> =
            table(|b, s| unsafe { GetExtendedUdpTable(b, s, false, AF_INET6.0 as u32, UDP_TABLE_OWNER_PID, 0) });
        for r in udp6 {
            out.push(Connection {
                protocol: Protocol::Udp,
                local: v6(r.ucLocalAddr, r.dwLocalPort, r.dwLocalScopeId),
                remote: None,
                state: None,
                pid: r.dwOwningPid,
            });
        }
        Ok(out)
    }

    fn can_close(&self, c: &Connection) -> bool {
        c.protocol == Protocol::Tcp && c.local.is_ipv4() && c.remote.is_some() && c.state != Some(TcpState::Listen)
    }

    fn close(&self, c: &Connection) -> Result<(), ActionError> {
        let (SocketAddr::V4(l), Some(SocketAddr::V4(r))) = (c.local, c.remote) else {
            return Err(ActionError::Unsupported);
        };
        let row = MIB_TCPROW_LH {
            Anonymous: MIB_TCPROW_LH_0 { State: MIB_TCP_STATE_DELETE_TCB },
            dwLocalAddr: ipv4_to_net(*l.ip()),
            dwLocalPort: port_to_net(l.port()),
            dwRemoteAddr: ipv4_to_net(*r.ip()),
            dwRemotePort: port_to_net(r.port()),
        };
        match unsafe { SetTcpEntry(&row) } {
            0 => Ok(()),
            // Windows answers 317 ("not supported") as well as access denied when not elevated.
            e if e == ERROR_ACCESS_DENIED.0 || e == 317 => Err(ActionError::AccessDenied),
            e => Err(ActionError::Other(
                windows::core::Error::from(windows::Win32::Foundation::WIN32_ERROR(e).to_hresult()).message(),
            )),
        }
    }
}
