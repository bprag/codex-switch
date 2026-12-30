//! Opt in with CODEX_SWITCH_TRACE=1. Events include a random trace ID, thread ID,
//! static phase names and timings. Intervals can overlap across threads.
use std::{
    cell::Cell,
    io::Write,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone, Copy, Default)]
pub struct Trace(Option<(Uuid, Instant)>);

thread_local! {
    static ACTIVE: Cell<Trace> = const { Cell::new(Trace(None)) };
}

impl Trace {
    pub fn start() -> Self {
        if std::env::var_os("CODEX_SWITCH_TRACE").as_deref() != Some("1".as_ref()) {
            return Self::default();
        }
        let trace = Self(Some((Uuid::new_v4(), Instant::now())));
        trace.mark("switch.start");
        trace
    }

    pub fn enabled(self) -> bool {
        self.0.is_some()
    }

    pub fn mark(self, phase: &'static str) {
        self.log(phase, "event", None, None);
    }

    fn log(self, phase: &'static str, event: &str, since: Option<Instant>, cpu: Option<u64>) {
        let Some((id, start)) = self.0 else { return };
        let now = Instant::now();
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let _ = writeln!(
            std::io::stderr().lock(),
            "switch_trace id={id} unix_ms={} t_us={} thread={:?} phase={phase} event={event} dur_us={} cpu_us={}",
            wall.as_millis(),
            now.duration_since(start).as_micros(),
            std::thread::current().id(),
            since.map_or(0, |t| now.duration_since(t).as_micros()),
            cpu.map_or(-1, i128::from)
        );
    }

    pub fn enter(self) -> impl Drop {
        struct Reset(Trace);
        impl Drop for Reset {
            fn drop(&mut self) {
                ACTIVE.set(self.0);
            }
        }
        Reset(ACTIVE.replace(self))
    }
}

pub fn current() -> Trace {
    ACTIVE.get()
}

pub struct Span {
    trace: Trace,
    phase: &'static str,
    start: Option<Instant>,
    cpu: Option<(std::thread::ThreadId, u64)>,
}

#[cfg(target_os = "macos")]
fn thread_cpu_us() -> Option<u64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: ts is writable and the clock measures the calling thread only.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    (status == 0).then(|| ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1000)
}

#[cfg(windows)]
fn thread_cpu_us() -> Option<u64> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentThread, GetThreadTimes},
    };
    let mut times = [FILETIME::default(); 4];
    let [create, exit, kernel, user] = &mut times;
    // SAFETY: the pseudo-handle is for this thread and each FILETIME is distinct.
    if unsafe { GetThreadTimes(GetCurrentThread(), create, exit, kernel, user) } == 0 {
        return None;
    }
    let ticks = |t: &FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    Some((ticks(kernel) + ticks(user)) / 10)
}

pub fn span(phase: &'static str) -> Span {
    let trace = current();
    trace.log(phase, "begin", None, None);
    Span {
        trace,
        phase,
        start: trace.enabled().then(Instant::now),
        cpu: if trace.enabled() {
            thread_cpu_us().map(|cpu| (std::thread::current().id(), cpu))
        } else {
            None
        },
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        // A queue span crosses threads and has no single-thread CPU time.
        let cpu = self.cpu.and_then(|(thread, start)| {
            if thread != std::thread::current().id() {
                return None;
            }
            thread_cpu_us()?.checked_sub(start)
        });
        self.trace.log(self.phase, "end", self.start, cpu);
    }
}

pub fn timed<T>(phase: &'static str, work: impl FnOnce() -> T) -> T {
    let _span = span(phase);
    work()
}
