//! Counts connections by protocol and lists a few established ones, to compare with `netstat -ano`.
fn main() {
    let list = procwatch_platform::connection_source().list().expect("list connections");
    let n = |p, v6: bool| list.iter().filter(|c| c.protocol == p && c.local.is_ipv6() == v6).count();
    use procwatch_core::connections::{Protocol::*, TcpState};
    println!("TCP v4 {}  TCP v6 {}  UDP v4 {}  UDP v6 {}", n(Tcp, false), n(Tcp, true), n(Udp, false), n(Udp, true));
    println!("established: {}", list.iter().filter(|c| c.state == Some(TcpState::Established)).count());
    for c in list.iter().filter(|c| c.state == Some(TcpState::Established) && c.local.is_ipv4()).take(5) {
        println!("  {:<22} -> {:<22} pid {}", c.local, c.remote.unwrap(), c.pid);
    }
}
