//! Network connections per process, like TCPView or Resource Monitor: TCP and UDP over IPv4 and
//! IPv6 with local and remote addresses and the TCP state.
use crate::actions::ActionError;
use crate::model::Pid;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protocol {
    Tcp,
    Udp,
}

/// TCP states (RFC 793), numbered as Windows reports them (`MIB_TCP_STATE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TcpState {
    Closed,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
    DeleteTcb,
}

impl TcpState {
    pub fn from_mib(v: u32) -> Option<Self> {
        use TcpState::*;
        Some(match v {
            1 => Closed,
            2 => Listen,
            3 => SynSent,
            4 => SynReceived,
            5 => Established,
            6 => FinWait1,
            7 => FinWait2,
            8 => CloseWait,
            9 => Closing,
            10 => LastAck,
            11 => TimeWait,
            12 => DeleteTcb,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        use TcpState::*;
        match self {
            Closed => "Closed",
            Listen => "Listening",
            SynSent => "Connecting",
            SynReceived => "Accepting",
            Established => "Established",
            FinWait1 | FinWait2 | Closing | LastAck => "Closing",
            CloseWait => "Close wait",
            TimeWait => "Time wait",
            DeleteTcb => "Deleted",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub protocol: Protocol,
    pub local: SocketAddr,
    /// TCP only; listening sockets have none.
    pub remote: Option<SocketAddr>,
    /// TCP only.
    pub state: Option<TcpState>,
    pub pid: Pid,
}

pub trait ConnectionSource: Send {
    fn list(&mut self) -> Result<Vec<Connection>, ActionError>;

    /// Closes a TCP connection (Windows: IPv4 only, and needs administrator rights).
    fn close(&self, _c: &Connection) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    fn can_close(&self, _c: &Connection) -> bool {
        false
    }
}

/// A port as Windows' IP helper tables store it: network byte order in the low 16 bits.
pub fn port_from_net(v: u32) -> u16 {
    u16::from_be(v as u16)
}

/// An IPv4 address stored as a u32 holding the bytes in network order (as read on a
/// little-endian machine).
pub fn ipv4_from_net(v: u32) -> Ipv4Addr {
    Ipv4Addr::from(v.to_le_bytes())
}

pub fn ipv6(bytes: [u8; 16]) -> Ipv6Addr {
    Ipv6Addr::from(bytes)
}

/// Back to the stored form, for closing a connection.
pub fn ipv4_to_net(a: Ipv4Addr) -> u32 {
    u32::from_le_bytes(a.octets())
}

pub fn port_to_net(p: u16) -> u32 {
    p.to_be() as u32
}

/// "Any address" or no remote: listening and unconnected sockets.
pub fn is_unspecified(a: &SocketAddr) -> bool {
    match a.ip() {
        IpAddr::V4(v) => v.is_unspecified() && a.port() == 0,
        IpAddr::V6(v) => v.is_unspecified() && a.port() == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 127.0.0.1:443 as GetExtendedTcpTable stores it on x86: a swapped address would show the
    // wrong remote host and a swapped port 47873 instead of 443.
    #[test]
    fn byte_order_matches_windows_tables() {
        assert_eq!(ipv4_from_net(0x0100_007F), Ipv4Addr::new(127, 0, 0, 1));
        assert_eq!(port_from_net(0xBB01), 443);
        // Closing a connection must hand Windows back exactly what it gave.
        assert_eq!(ipv4_to_net(Ipv4Addr::new(192, 168, 1, 20)), 0x1401_A8C0);
        assert_eq!(port_from_net(port_to_net(50123)), 50123);
        assert_eq!(ipv4_from_net(ipv4_to_net(Ipv4Addr::new(8, 8, 4, 4))), Ipv4Addr::new(8, 8, 4, 4));
    }
}
