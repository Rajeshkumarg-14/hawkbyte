//! Real-time ETW session for the Microsoft-Windows-Kernel-Network provider.
//!
//! Needs Administrator (or Performance Log Users). Without it `start` returns
//! [`EtwError::AccessDenied`] and never panics. A named session can outlive a crashed
//! process, so `start` stops any stale session of the same name first.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread::JoinHandle;

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    WNODE_FLAG_TRACED_GUID,
};

use crate::payload::{self, NetEvent};

/// Microsoft-Windows-Kernel-Network. Verify with
/// `logman query providers Microsoft-Windows-Kernel-Network`.
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
/// Keywords: 0x10 = IPv4 events, 0x20 = IPv6 events.
const KEYWORDS: u64 = 0x30;
const TRACE_LEVEL_INFORMATION: u8 = 4;
const INVALID_PROCESSTRACE: u64 = u64::MAX;

#[derive(Debug, thiserror::Error)]
pub enum EtwError {
    #[error("access denied: starting ETW capture needs Administrator rights")]
    AccessDenied,
    #[error("ETW call {call} failed with Win32 error {code}")]
    Win32 { call: &'static str, code: u32 },
    #[error("session name is too long")]
    NameTooLong,
    #[error("could not spawn the ETW worker thread: {0}")]
    Thread(String),
}

fn check(call: &'static str, e: WIN32_ERROR) -> Result<(), EtwError> {
    if e == ERROR_SUCCESS {
        Ok(())
    } else if e == ERROR_ACCESS_DENIED {
        Err(EtwError::AccessDenied)
    } else {
        Err(EtwError::Win32 { call, code: e.0 })
    }
}

/// Counters shared with the ETW callback thread.
#[derive(Default)]
struct Shared {
    parsed: AtomicU64,
    dropped: AtomicU64,
}

struct Context {
    tx: SyncSender<NetEvent>,
    shared: Shared,
}

/// A running capture. Dropping it stops the session.
pub struct Capture {
    name: Vec<u16>,
    handle: CONTROLTRACE_HANDLE,
    worker: Option<JoinHandle<()>>,
    ctx: *mut Context,
    rx: Receiver<NetEvent>,
}

// SAFETY: the raw `ctx` pointer is only dereferenced by the ETW callback (read-only atomics and a
// thread-safe SyncSender) and freed in `Drop` after the worker thread has joined.
unsafe impl Send for Capture {}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Buffer holding EVENT_TRACE_PROPERTIES followed by the logger name.
struct Props {
    buf: Vec<u64>, // u64 for 8-byte alignment
    total: usize,
}

impl Props {
    fn new(name_u16_len: usize) -> Self {
        let header = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let total = header + name_u16_len * 2;
        let words = total.div_ceil(8);
        Self {
            buf: vec![0u64; words],
            total,
        }
    }

    fn ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        let p = self.buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        // SAFETY: `buf` is zeroed, 8-byte aligned and at least size_of::<EVENT_TRACE_PROPERTIES>() bytes.
        unsafe {
            (*p).Wnode.BufferSize = self.total as u32;
            (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*p).Wnode.ClientContext = 1; // QPC timestamps
            (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            // Flush partly filled buffers every second so events are delivered promptly
            // instead of waiting for a buffer to fill (otherwise the tail of a transfer lags).
            (*p).FlushTimer = 1;
            (*p).LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        }
        p
    }
}

fn stop_by_name(name: &[u16]) {
    let mut props = Props::new(name.len());
    let p = props.ptr();
    // SAFETY: `p` points to a valid, initialised properties buffer; `name` is NUL-terminated.
    let _ = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            PCWSTR(name.as_ptr()),
            p,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

unsafe extern "system" fn callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // SAFETY: ETW passes a valid EVENT_RECORD for the duration of the callback.
    let rec = unsafe { &*record };
    let ctx_ptr = rec.UserContext.cast::<Context>();
    if ctx_ptr.is_null() {
        return;
    }
    // SAFETY: UserContext is the `Context` we leaked in `start`; it outlives ProcessTrace.
    let ctx = unsafe { &*ctx_ptr };
    let len = usize::from(rec.UserDataLength);
    let data: &[u8] = if rec.UserData.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: ETW guarantees UserData points to UserDataLength readable bytes.
        unsafe { std::slice::from_raw_parts(rec.UserData.cast::<u8>(), len) }
    };
    if let Some(ev) = payload::parse(rec.EventHeader.EventDescriptor.Id, data) {
        ctx.shared.parsed.fetch_add(1, Ordering::Relaxed);
        if ctx.tx.try_send(ev).is_err() {
            ctx.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Capture {
    /// Start capturing. `queue` bounds the in-memory event queue.
    pub fn start(session_name: &str, queue: usize) -> Result<Self, EtwError> {
        if session_name.is_empty() || session_name.len() > 100 {
            return Err(EtwError::NameTooLong);
        }
        let name = wide(session_name);
        stop_by_name(&name); // clear a stale session left by a crash

        let mut props = Props::new(name.len());
        let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
        // SAFETY: `props` and `name` are valid for the call.
        let r = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), props.ptr()) };
        if r == ERROR_ALREADY_EXISTS {
            return Err(EtwError::Win32 {
                call: "StartTraceW(already exists)",
                code: r.0,
            });
        }
        check("StartTraceW", r)?;

        let stop = |h: CONTROLTRACE_HANDLE, name: &[u16]| {
            let mut p = Props::new(name.len());
            let pp = p.ptr();
            // SAFETY: valid buffer and NUL-terminated name.
            let _ =
                unsafe { ControlTraceW(h, PCWSTR(name.as_ptr()), pp, EVENT_TRACE_CONTROL_STOP) };
        };

        // SAFETY: handle came from StartTraceW; provider GUID is a constant.
        let r = unsafe {
            EnableTraceEx2(
                handle,
                &PROVIDER,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION,
                KEYWORDS,
                0,
                0,
                None,
            )
        };
        if let Err(e) = check("EnableTraceEx2", r) {
            stop(handle, &name);
            return Err(e);
        }

        let (tx, rx) = sync_channel(queue.max(1));
        let ctx = Box::into_raw(Box::new(Context {
            tx,
            shared: Shared::default(),
        }));

        let name_for_thread = name.clone();
        let ctx_addr = ctx as usize;
        let worker = std::thread::Builder::new()
            .name("etw-process-trace".into())
            .spawn(move || {
                let mut logfile = EVENT_TRACE_LOGFILEW {
                    LoggerName: PWSTR(name_for_thread.as_ptr().cast_mut()),
                    ..Default::default()
                };
                logfile.Anonymous1.ProcessTraceMode =
                    PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                logfile.Anonymous2.EventRecordCallback = Some(callback);
                logfile.Context = ctx_addr as *mut core::ffi::c_void;
                // SAFETY: `logfile` and the name buffer outlive both calls on this thread.
                let h = unsafe { OpenTraceW(&mut logfile) };
                if h.Value == INVALID_PROCESSTRACE {
                    return;
                }
                // SAFETY: `h` is a valid trace handle; blocks until the session stops.
                let _ = unsafe { ProcessTrace(&[h], None, None) };
                // SAFETY: closes the handle opened above.
                let _ = unsafe { CloseTrace(h) };
            })
            .map_err(|e| {
                stop(handle, &name);
                // SAFETY: the thread never started, so nobody else holds `ctx`.
                drop(unsafe { Box::from_raw(ctx) });
                EtwError::Thread(e.to_string())
            })?;

        Ok(Self {
            name,
            handle,
            worker: Some(worker),
            ctx,
            rx,
        })
    }

    /// Events parsed from the provider since start (including dropped).
    pub fn counters(&self) -> (u64, u64) {
        // SAFETY: `ctx` stays valid until Drop (worker is joined first).
        let c = unsafe { &*self.ctx };
        (
            c.shared.parsed.load(Ordering::Relaxed),
            c.shared.dropped.load(Ordering::Relaxed),
        )
    }

    pub fn events(&self) -> &Receiver<NetEvent> {
        &self.rx
    }

    /// False once the trace worker has stopped: the session was stopped from outside, or
    /// Windows closed it. The caller should stop rather than wait for events that will not come.
    pub fn is_alive(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let mut p = Props::new(self.name.len());
        let pp = p.ptr();
        // SAFETY: valid buffer; stopping the session makes ProcessTrace return.
        let _ = unsafe {
            ControlTraceW(
                self.handle,
                PCWSTR(self.name.as_ptr()),
                pp,
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        // SAFETY: worker joined, so no callback can touch `ctx` any more.
        drop(unsafe { Box::from_raw(self.ctx) });
    }
}
