#![cfg(windows)]
use procwatch_core::actions::ActionError;
use procwatch_platform::{process_control, process_source};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

fn spawn_sleeper() -> Child {
    // `ping -n 30` waits ~30 s and needs no console input (unlike `timeout`).
    Command::new("ping").args(["-n", "30", "127.0.0.1"]).spawn().unwrap()
}

fn exits_within(child: &mut Child, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn alive(pid: u32) -> bool {
    process_source().sample().unwrap().iter().any(|p| p.pid == pid)
}

// Catches End task reporting success without the process actually exiting.
#[test]
fn end_spawned_child() {
    let mut c = spawn_sleeper();
    process_control().end(c.id()).unwrap();
    assert!(exits_within(&mut c, Duration::from_secs(2)));
}

// cmd -> ping: catches End process tree leaving the grandchild running.
#[test]
fn end_tree_kills_grandchild() {
    let mut parent = Command::new("cmd").args(["/c", "ping -n 30 127.0.0.1"]).spawn().unwrap();
    // Setup only, so a generous wait: with every test suite running at once (and on CI machines)
    // cmd can take more than 5 s to start ping, which failed this test before ending anything.
    let end = Instant::now() + Duration::from_secs(25);
    let grandchild = loop {
        let list = process_source().sample().unwrap();
        if let Some(g) = list.iter().find(|p| p.parent == Some(parent.id()) && p.name.eq_ignore_ascii_case("PING.EXE"))
        {
            break g.pid;
        }
        assert!(Instant::now() < end, "ping never started");
        std::thread::sleep(Duration::from_millis(50));
    };
    process_control().end_tree(parent.id(), None, &[(grandchild, None)]).unwrap();
    assert!(exits_within(&mut parent, Duration::from_secs(2)));
    // Poll rather than sleep a fixed time: under load the grandchild can take a moment to vanish.
    let end = Instant::now() + Duration::from_secs(3);
    while alive(grandchild) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(grandchild));
}

// Catches a process that already exited being reported as a generic failure instead of "not
// found". PIDs are multiples of 4 on Windows, so an odd one never exists.
#[test]
fn end_missing_pid_is_not_found() {
    assert_eq!(process_control().end(0x7FFF_FFF1), Err(ActionError::NotFound));
}

// Catches a permission failure reported as some other error, which would hide the
// "run as administrator" offer.
#[test]
fn end_system_is_access_denied() {
    assert_eq!(process_control().end(4), Err(ActionError::AccessDenied));
}

fn start_time(pid: u32) -> Option<u64> {
    process_source().sample().unwrap().into_iter().find(|p| p.pid == pid).and_then(|p| p.start_time)
}

// The start time we saw doesn't match the process now holding the PID; catches ending an
// unrelated program that was given the old PID.
#[test]
fn end_refuses_when_pid_was_reused() {
    let mut c = spawn_sleeper();
    let real = start_time(c.id()).unwrap();
    assert_eq!(process_control().end_checked(c.id(), Some(real + 1)), Err(ActionError::NotFound));
    assert!(alive(c.id()));
    process_control().end_checked(c.id(), Some(real)).unwrap();
    assert!(exits_within(&mut c, Duration::from_secs(2)));
}
