//! Acting on processes: signals and priority. Only the user's own processes; no root actions.

use std::io;
use std::os::fd::{FromRawFd as _, OwnedFd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Ask to quit (`SIGTERM`).
    End,
    /// Quit now, no cleanup (`SIGKILL`).
    Kill,
    /// `SIGSTOP`
    Suspend,
    /// `SIGCONT`
    Resume,
}

impl Signal {
    fn number(self) -> i32 {
        match self {
            Signal::End => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
            Signal::Suspend => libc::SIGSTOP,
            Signal::Resume => libc::SIGCONT,
        }
    }
}

/// A handle on one process that stays tied to it: once that process exits, signals sent
/// through the handle fail rather than reach another process given the same PID.
pub struct Handle(OwnedFd);

impl Handle {
    pub fn open(pid: u32) -> io::Result<Self> {
        let pid = libc::pid_t::try_from(pid).map_err(|_| io::ErrorKind::InvalidInput)?;
        // SAFETY: pidfd_open takes a pid and flags and returns a new descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the kernel just gave us this descriptor and nothing else owns it.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd as i32) }))
    }

    pub fn send(&self, signal: Signal) -> io::Result<()> {
        use std::os::fd::AsRawFd as _;
        // SAFETY: a valid pidfd, a signal number, no siginfo, no flags.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                signal.number(),
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// Send `signal` to `pid` now.
pub fn signal(pid: u32, signal: Signal) -> io::Result<()> {
    Handle::open(pid)?.send(signal)
}

/// Set the nice value of every thread in `tids` (Linux keeps one per thread; `renice` changes
/// only the first). Stops at the first failure.
pub fn set_nice(tids: &[u32], nice: i32) -> io::Result<()> {
    for &tid in tids {
        // SAFETY: setpriority takes plain values.
        let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice) };
        if rc != 0 {
            let e = io::Error::last_os_error();
            // A thread that ended since the list was read doesn't matter.
            if e.raw_os_error() == Some(libc::ESRCH) {
                continue;
            }
            return Err(e);
        }
    }
    Ok(())
}

/// What went wrong, in words for the details pane.
pub fn describe(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::ESRCH) => "It has already exited.".to_owned(),
        Some(libc::EPERM) => "Not allowed: it belongs to another user.".to_owned(),
        Some(libc::EACCES) => "Raising priority needs administrator rights.".to_owned(),
        _ => e.to_string(),
    }
}

/// The highest priority (lowest nice value) this user may give a process now at `current`.
/// Without privileges, Linux lets a process go no lower than `RLIMIT_NICE` allows (usually
/// not at all) and never below where it already is, if that is lower.
pub fn nice_floor(current: i32) -> i32 {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return -20;
    }
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `lim` is valid to write to.
    let allowed = if unsafe { libc::getrlimit(libc::RLIMIT_NICE, &mut lim) } == 0 {
        // RLIMIT_NICE n allows nice values down to 20 − n.
        20 - i32::try_from(lim.rlim_cur.min(40)).unwrap_or(0)
    } else {
        20
    };
    allowed.min(current)
}

/// The priorities offered, from highest to lowest.
pub const PRIORITIES: [(&str, i32); 5] = [
    ("Very high", -10),
    ("High", -5),
    ("Normal", 0),
    ("Low", 10),
    ("Very low", 19),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_reach_a_child_and_stop_after_it_exits() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let handle = Handle::open(child.id()).unwrap();
        handle.send(Signal::Suspend).unwrap();
        handle.send(Signal::Resume).unwrap();
        handle.send(Signal::End).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&status),
            Some(libc::SIGTERM)
        );
        // Reaped: the handle refuses rather than signalling whatever has the PID now.
        let e = handle.send(Signal::Kill).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ESRCH));
    }

    #[test]
    fn lowering_priority_works_and_raising_it_may_not() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        // SAFETY: getpriority takes plain values.
        let nice = || unsafe { libc::getpriority(libc::PRIO_PROCESS, pid) };
        // The child starts at our own nice value (19 under `nice -n 19`).
        let lower = (nice() + 1).min(19);
        set_nice(&[pid], lower).unwrap();
        assert_eq!(nice(), lower);
        if let Err(e) = set_nice(&[pid], lower - 5) {
            assert!(describe(&e).contains("administrator"), "{e}");
            // What failed isn't offered.
            assert!(nice_floor(lower) > lower - 5);
        }
        assert!(nice_floor(lower) <= lower);
        let _ = child.kill();
        let _ = child.wait();
    }
}
