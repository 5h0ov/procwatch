#![cfg(windows)]
use procwatch_platform::{process_source, system_source};

// Catches a field the process reader silently stops filling (each comes from a different API).
#[test]
fn lists_own_process() {
    let list = process_source().sample().unwrap();
    let me = list.iter().find(|p| p.pid == std::process::id()).expect("own pid listed");
    assert!(me.name.starts_with("windows_process"), "{}", me.name);
    assert!(me.private_bytes.unwrap() > 0);
    assert!(me.cpu_cycles.is_some());
    assert!(me.cpu_time_100ns.is_some());
    assert!(me.start_time.is_some());
    assert!(me.parent.is_some());
    assert!(me.exe_path.as_ref().unwrap().exists());
    assert!(me.cmdline.as_ref().unwrap().contains("windows_process"));
}

// PIDs 0 and 4 can't be opened even by an administrator; catches them being dropped (or the
// whole sample failing) instead of listed with what is readable.
#[test]
fn system_idle_and_system_listed_without_panic() {
    let list = process_source().sample().unwrap();
    assert!(list.iter().any(|p| p.pid == 0));
    assert!(list.iter().any(|p| p.pid == 4));
}

// Catches system-wide CPU and memory figures out of range (wrong units, a per-CPU list that
// doesn't match the CPU count).
#[test]
fn system_sample_sane() {
    let mut s = system_source();
    let a = s.sample().unwrap();
    assert!(a.logical_cpus >= 1);
    assert_eq!(a.per_cpu_percent.len(), a.logical_cpus as usize);
    assert!(a.mem_used <= a.mem_total && a.mem_total > 0);
    assert!(a.mem_commit <= a.mem_commit_limit);
    std::thread::sleep(std::time::Duration::from_millis(200));
    let b = s.sample().unwrap();
    assert!((0.0..=100.0).contains(&b.cpu_busy_percent));
}

// Catches the per-tick cost regressing (e.g. reopening every process each sample).
#[test]
#[ignore = "timing; run with --release -- --ignored"]
fn sampling_twice_is_fast() {
    let mut src = process_source();
    src.sample().unwrap();
    let t = std::time::Instant::now();
    src.sample().unwrap();
    assert!(t.elapsed().as_millis() < 50, "{:?}", t.elapsed());
}

// Catches the details columns (user without the domain, architecture, elevation, session)
// coming back empty or in the wrong form.
#[test]
fn own_process_has_details() {
    let list = process_source().sample().unwrap();
    let me = list.iter().find(|p| p.pid == std::process::id()).unwrap();
    assert!(me.details.user.as_deref().is_some_and(|u| !u.is_empty() && !u.contains('\\')), "{:?}", me.details.user);
    assert_eq!(me.details.arch, Some("x64"));
    assert!(me.details.elevated.is_some());
    assert!(me.working_set.unwrap() >= me.private_bytes.unwrap());
    assert!(me.page_faults.is_some() && me.session_id.is_some() && me.base_priority.is_some());
    assert_eq!(me.status, procwatch_core::model::Status::Running);
}

// Catches the version-resource read (the Description column) failing for System32 programs.
#[test]
fn system_program_has_description() {
    let mut c = std::process::Command::new("ping").args(["-n", "5", "127.0.0.1"]).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let list = process_source().sample().unwrap();
    let p = list.iter().find(|p| p.pid == c.id()).unwrap();
    assert!(
        p.details.description.as_deref().is_some_and(|d| d.to_lowercase().contains("ping")),
        "{:?}",
        p.details.description
    );
    c.kill().unwrap();
    c.wait().unwrap();
}

// Catches a suspended process shown as Running, or staying "Suspended" after it resumes.
#[test]
fn suspended_process_reported() {
    use procwatch_core::model::Status;
    let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    procwatch_platform::test_support::suspend(c.id(), true);
    let list = process_source().sample().unwrap();
    assert_eq!(list.iter().find(|p| p.pid == c.id()).unwrap().status, Status::Suspended);
    procwatch_platform::test_support::suspend(c.id(), false);
    let list = process_source().sample().unwrap();
    assert_eq!(list.iter().find(|p| p.pid == c.id()).unwrap().status, Status::Running);
    c.kill().unwrap();
    c.wait().unwrap();
}

// System Idle reports a zero start time; catches it shown as started in 1601.
#[test]
fn idle_process_has_no_start_time() {
    let list = process_source().sample().unwrap();
    assert_eq!(list.iter().find(|p| p.pid == 0).unwrap().start_time, None);
}
