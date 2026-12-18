//! `wakelock="screen"` on Windows (LLP 1125 D11).
//! [PowerSetRequest](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-powersetrequest)
//! needs both requests. The display request prevents dimming and the system
//! request prevents idle sleep while a displayed element holds the lock.
#![allow(unsafe_code)]

#[cfg(windows)]
pub(crate) fn handler() -> impl FnMut(bool) -> Result<(), String> {
    let mut request = Request::new(system::System);
    move |held| request.hold(held)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    System,
    Display,
}

/// The system's power requests, or a test's.
trait Power {
    type Handle;
    /// A new request, not yet set.
    fn create(&mut self) -> Result<Self::Handle, String>;
    /// Set the request (`on`) or clear it.
    fn set(&mut self, request: &Self::Handle, need: Need, on: bool) -> Result<(), String>;
}

/// A window reuses the same power request object across holds.
struct Request<P: Power> {
    power: P,
    request: Option<P::Handle>,
    held: bool,
}

impl<P: Power> Request<P> {
    fn new(power: P) -> Self {
        Request {
            power,
            request: None,
            held: false,
        }
    }

    fn hold(&mut self, on: bool) -> Result<(), String> {
        if on == self.held {
            return Ok(());
        }
        // Return the handle only after both counts have changed. On a partial
        // failure, closing it releases any remaining request.
        let request = match self.request.take() {
            Some(request) => request,
            None => self.power.create()?,
        };
        self.held = false;
        let order = if on {
            [Need::System, Need::Display]
        } else {
            [Need::Display, Need::System]
        };
        for need in order {
            self.power.set(&request, need, on)?;
        }
        self.request = Some(request);
        self.held = on;
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use super::Need;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Power::{
        PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired,
        PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
    use windows::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
    };

    pub(super) struct System;

    /// A request handle, closed when dropped (which clears it).
    pub(super) struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle is this value's, from PowerCreateRequest.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    impl super::Power for System {
        type Handle = Owned;

        fn create(&mut self) -> Result<Owned, String> {
            let mut reason: Vec<u16> = "Keep the screen awake".encode_utf16().chain([0]).collect();
            let context = REASON_CONTEXT {
                Version: POWER_REQUEST_CONTEXT_VERSION,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: PWSTR(reason.as_mut_ptr()),
                },
            };
            // SAFETY: the context and its string outlive the call, which copies them.
            unsafe { PowerCreateRequest(&context) }
                .map(Owned)
                .map_err(|e| format!("the system refused a power request ({e})"))
        }

        fn set(&mut self, request: &Owned, need: Need, on: bool) -> Result<(), String> {
            let kind = match need {
                Need::System => PowerRequestSystemRequired,
                Need::Display => PowerRequestDisplayRequired,
            };
            // SAFETY: a request handle this process made and still owns.
            let result = unsafe {
                match on {
                    true => PowerSetRequest(request.0, kind),
                    false => PowerClearRequest(request.0, kind),
                }
            };
            result.map_err(|e| format!("{need:?} power request failed ({e})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Need::{Display, System};

    #[derive(Default)]
    struct Fake {
        created: usize,
        calls: Vec<(usize, Need, bool)>,
        refuse_create: bool,
        refuse: Option<Need>,
    }

    impl Power for Fake {
        type Handle = usize;

        fn create(&mut self) -> Result<usize, String> {
            self.created += 1;
            if self.refuse_create {
                return Err("refused".into());
            }
            Ok(self.created)
        }

        fn set(&mut self, request: &usize, need: Need, on: bool) -> Result<(), String> {
            self.calls.push((*request, need, on));
            if self.refuse == Some(need) {
                return Err("refused".into());
            }
            Ok(())
        }
    }

    #[test]
    fn one_request_is_made_then_set_and_cleared_as_holders_come_and_go() {
        let mut lock = Request::new(Fake::default());
        for held in [false, true, true, false, false, true] {
            lock.hold(held).unwrap();
        }
        assert_eq!(
            lock.power.calls,
            [
                (1, System, true),
                (1, Display, true),
                (1, Display, false),
                (1, System, false),
                (1, System, true),
                (1, Display, true),
            ]
        );
        assert!(lock.held);
    }

    #[test]
    fn a_refused_request_is_not_held_and_is_asked_again() {
        let mut lock = Request::new(Fake {
            refuse_create: true,
            ..Fake::default()
        });
        assert!(lock.hold(true).is_err());
        assert!(!lock.held && lock.request.is_none());
        lock.power.refuse_create = false;
        lock.power.refuse = Some(Display);
        assert!(lock.hold(true).is_err());
        assert!(!lock.held && lock.request.is_none());
        lock.power.refuse = None;
        lock.hold(true).unwrap();
        assert_eq!(
            lock.power.calls,
            [
                (2, System, true),
                (2, Display, true),
                (3, System, true),
                (3, Display, true),
            ]
        );
    }

    #[test]
    fn a_refused_clear_drops_the_request_before_the_next_hold() {
        for need in [Display, System] {
            let mut lock = Request::new(Fake::default());
            lock.hold(true).unwrap();
            lock.power.refuse = Some(need);
            assert!(lock.hold(false).is_err());
            assert!(!lock.held && lock.request.is_none());
            lock.power.refuse = None;
            lock.hold(true).unwrap();
            assert_eq!(lock.request, Some(2));
        }
    }

    #[cfg(windows)]
    fn execution_state() -> u32 {
        use windows::Win32::System::Power::{
            CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        let mut state = 0u32;
        // SAFETY: SystemExecutionState writes one ULONG.
        let status = unsafe {
            CallNtPowerInformation(
                SystemExecutionState,
                None,
                0,
                Some((&raw mut state).cast()),
                4,
            )
        };
        assert!(status.is_ok(), "{status:?}");
        state & (ES_SYSTEM_REQUIRED.0 | ES_DISPLAY_REQUIRED.0)
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the interactive Windows desktop with no other power requests"]
    fn the_system_reads_both_requests_while_held() {
        assert_eq!(execution_state(), 0, "another process holds a request");
        let mut hold = handler();
        hold(true).unwrap();
        assert_eq!(execution_state(), 3);
        hold(false).unwrap();
        assert_eq!(execution_state(), 0);
        hold(true).unwrap();
        assert_eq!(execution_state(), 3);
        drop(hold);
        assert_eq!(execution_state(), 0, "closing the handle releases both");
    }
}
