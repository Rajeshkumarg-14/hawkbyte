//! Scenario: capture must fail cleanly without admin and succeed (then clean up) with admin.
//! Both branches are valid depending on how the test run is launched; neither may panic.

use hawkbyte_win::etw::{Capture, EtwError};

#[test]
fn start_is_denied_or_succeeds_without_panic() {
    match Capture::start("HawkbyteTestAccess", 16) {
        Ok(cap) => {
            // Elevated run: counters start at zero and drop() stops the session.
            let (parsed, dropped) = cap.counters();
            assert!(dropped <= parsed);
        }
        Err(EtwError::AccessDenied) => {}
        Err(other) => panic!("unexpected error: {other}"),
    }
}

#[test]
fn rejects_bad_session_names() {
    assert!(matches!(Capture::start("", 16), Err(EtwError::NameTooLong)));
    let long = "x".repeat(101);
    assert!(matches!(
        Capture::start(&long, 16),
        Err(EtwError::NameTooLong)
    ));
}

#[test]
fn starting_twice_cleans_up_stale_session() {
    // Whatever the privilege level, a second start with the same name must not hit AlreadyExists.
    let first = Capture::start("HawkbyteTestStale", 16);
    let second = Capture::start("HawkbyteTestStale", 16);
    if let Err(EtwError::Win32 { call, .. }) = &second {
        assert_ne!(*call, "StartTraceW(already exists)");
    }
    drop(first);
    drop(second);
}
