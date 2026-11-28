// SPDX-License-Identifier: GPL-3.0-or-later
//! Process signals through a pidfd (§3.3, D27): `pidfd_open(pid)`, then
//! `/proc/<pid>/stat` is read again and must show the same start time (and
//! not a zombie) before `pidfd_send_signal`. Once the pidfd is open the pid
//! cannot be reused, so the signal reaches the process that was checked.
//! Kernels without pidfds (`ENOSYS`) fall back to the same check and
//! `kill(2)`, with the known narrow race. Only "no such process", another
//! start time or a zombie mean gone; any other error (EMFILE, ENOMEM, an
//! unreadable stat) means "cannot tell", never an exit.

use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;

use ubikit_core::monitor::procs::parse_pid_stat;
use ubikit_core::procs_kill::Identity;

use super::{Delivery, Sig, Signals};

/// The real `Signals` port; `proc_root` is "/" in the daemon.
pub struct PidfdSignals {
    proc_root: PathBuf,
}

/// What `/proc/<pid>/stat` says about an identity now.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Same,
    /// Exited, reused by another process, or a zombie.
    Gone,
    /// The stat could not be read or parsed for another reason.
    Unknown(String),
}

impl PidfdSignals {
    pub fn new(proc_root: impl Into<PathBuf>) -> Self {
        PidfdSignals {
            proc_root: proc_root.into(),
        }
    }

    fn check(&self, id: Identity) -> Seen {
        let path = self.proc_root.join(format!("proc/{}/stat", id.pid));
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if gone(&e) => return Seen::Gone,
            Err(e) => return Seen::Unknown(e.to_string()),
        };
        match parse_pid_stat(&text) {
            Some(s) if s.start == id.start && s.state != 'Z' => Seen::Same,
            Some(_) => Seen::Gone,
            None => Seen::Unknown(format!("unreadable stat of pid {}", id.pid)),
        }
    }

    /// `check` as `Signals::alive` reports it.
    fn checked(&self, id: Identity) -> Result<bool, String> {
        match self.check(id) {
            Seen::Same => Ok(true),
            Seen::Gone => Ok(false),
            Seen::Unknown(e) => Err(e),
        }
    }
}

/// The process (or its /proc entry) no longer exists.
fn gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH)
}

fn signo(sig: Sig) -> libc::c_int {
    match sig {
        Sig::Term => libc::SIGTERM,
        Sig::Kill => libc::SIGKILL,
    }
}

/// A pid the kernel can take; 0 and negative values would name groups.
fn raw_pid(id: Identity) -> Option<libc::pid_t> {
    libc::pid_t::try_from(id.pid).ok().filter(|p| *p > 0)
}

fn pidfd_open(pid: libc::pid_t) -> io::Result<OwnedFd> {
    // SAFETY: pidfd_open takes a pid and flags and returns a new fd or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the fd was just returned to us and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) })
}

fn pidfd_send_signal(fd: &OwnedFd, sig: libc::c_int) -> io::Result<()> {
    let null = std::ptr::null::<libc::siginfo_t>();
    // SAFETY: a valid pidfd, a signal number, no siginfo, no flags.
    let rc = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), sig, null, 0) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The pidfd is readable (or hung up) once its process exited.
fn exited(fd: &OwnedFd) -> io::Result<bool> {
    let mut p = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd, no wait.
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n > 0 && p.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
        return Err(io::Error::other("the pidfd cannot be polled"));
    }
    Ok(n > 0 && p.revents & (libc::POLLIN | libc::POLLHUP) != 0)
}

fn delivery(e: io::Error) -> Delivery {
    match e.raw_os_error() {
        Some(libc::ESRCH) => Delivery::Gone,
        Some(libc::EPERM) => Delivery::NotOwned,
        _ => Delivery::Failed(e.to_string()),
    }
}

/// `kill(2)` after the check (no pidfd on this kernel).
fn kill_fallback(pid: libc::pid_t, sig: libc::c_int) -> Delivery {
    // SAFETY: kill takes a positive pid (checked) and a signal number.
    if unsafe { libc::kill(pid, sig) } == 0 {
        Delivery::Sent
    } else {
        delivery(io::Error::last_os_error())
    }
}

impl Signals for PidfdSignals {
    fn send(&self, id: Identity, sig: Sig) -> Delivery {
        let Some(pid) = raw_pid(id) else {
            return Delivery::Failed(format!("invalid pid {}", id.pid));
        };
        let fd = match pidfd_open(pid) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {
                return match self.check(id) {
                    Seen::Same => kill_fallback(pid, signo(sig)),
                    Seen::Gone => Delivery::Gone,
                    Seen::Unknown(e) => Delivery::Failed(e),
                };
            }
            Err(e) => return delivery(e),
        };
        // The pid is pinned now: this stat is the process the fd names.
        match self.check(id) {
            Seen::Same => {}
            Seen::Gone => return Delivery::Gone,
            Seen::Unknown(e) => return Delivery::Failed(e),
        }
        match pidfd_send_signal(&fd, signo(sig)) {
            Ok(()) => Delivery::Sent,
            Err(e) => delivery(e),
        }
    }

    fn alive(&self, id: Identity) -> Result<bool, String> {
        let Some(pid) = raw_pid(id) else {
            return Err(format!("invalid pid {}", id.pid));
        };
        match pidfd_open(pid) {
            Ok(fd) => match exited(&fd) {
                Ok(true) => Ok(false),
                Ok(false) => self.checked(id),
                Err(e) => Err(e.to_string()),
            },
            Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => self.checked(id),
            Err(e) if gone(&e) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    //! Every signal here goes to a child this test spawned and still owns
    //! (unreaped, so its pid cannot be reused), and only after the pidfd
    //! confirmed its start time.
    use super::*;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, ExitStatus};
    use std::time::{Duration, Instant};
    use ubikit_core::monitor::procs::parse_pid_stat;

    /// A child of this test; killed and reaped on drop. With `group` it
    /// leads its own process group, so its own children (a shell's `sleep`)
    /// are swept with `killpg` while the leader is still unreaped.
    struct Kid {
        child: Child,
        group: bool,
        reaped: bool,
    }

    impl Kid {
        fn spawn(program: &str, args: &[&str], group: bool) -> Kid {
            let mut cmd = Command::new(program);
            cmd.args(args);
            if group {
                cmd.process_group(0);
            }
            Kid {
                child: cmd.spawn().expect("spawn the test child"),
                group,
                reaped: false,
            }
        }

        fn pid(&self) -> u32 {
            self.child.id()
        }

        fn stat(&self) -> Option<(char, u64)> {
            let text = std::fs::read_to_string(format!("/proc/{}/stat", self.pid())).ok()?;
            parse_pid_stat(&text).map(|s| (s.state, s.start))
        }

        fn id(&self) -> Identity {
            let (_, start) = self.stat().expect("the child's stat");
            Identity {
                pid: self.pid(),
                start,
            }
        }

        fn sweep_group(&self) {
            if self.group && !self.reaped {
                // SAFETY: the group is the unreaped child's own (pgid = its
                // pid), so it holds only this test's processes.
                unsafe { libc::killpg(self.pid() as libc::pid_t, libc::SIGKILL) };
            }
        }

        fn wait(&mut self) -> ExitStatus {
            self.sweep_group();
            let status = self.child.wait().expect("reap the test child");
            self.reaped = true;
            status
        }
    }

    impl Drop for Kid {
        fn drop(&mut self) {
            if !self.reaped {
                self.sweep_group();
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }

    /// Polls `cond` every 10 ms for at most 5 s.
    fn until(what: &str, mut cond: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn signals() -> PidfdSignals {
        PidfdSignals::new("/")
    }

    #[test]
    fn term_reaches_own_child() {
        let mut kid = Kid::spawn("sleep", &["60"], false);
        let id = kid.id();
        assert_eq!(signals().alive(id), Ok(true));
        assert_eq!(signals().send(id, Sig::Term), Delivery::Sent);
        assert_eq!(kid.wait().signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn wrong_start_is_gone_and_sends_nothing() {
        let mut kid = Kid::spawn("sleep", &["60"], false);
        let id = kid.id();
        let other = Identity {
            pid: id.pid,
            start: id.start + 1,
        };
        assert_eq!(signals().alive(other), Ok(false));
        assert_eq!(signals().send(other, Sig::Kill), Delivery::Gone);
        std::thread::sleep(Duration::from_millis(100));
        assert!(kid.child.try_wait().unwrap().is_none(), "the child lives");
        assert_eq!(signals().alive(id), Ok(true));
        kid.child.kill().unwrap();
        assert_eq!(kid.wait().signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn unreadable_stat_is_unknown_and_sends_nothing() {
        // Follow-up EMFILE: a stat that cannot be read for another reason
        // than "no such process" is neither alive nor gone.
        let mut kid = Kid::spawn("sleep", &["60"], false);
        let id = kid.id();
        let root =
            std::env::temp_dir().join(format!("ubk-signals-{}-{}", std::process::id(), id.pid));
        let stat = root.join(format!("proc/{}/stat", id.pid));
        std::fs::create_dir_all(stat.parent().unwrap()).unwrap();
        std::fs::write(&stat, "garbage").unwrap();
        let odd = PidfdSignals::new(&root);
        assert!(odd.alive(id).is_err());
        assert!(matches!(odd.send(id, Sig::Kill), Delivery::Failed(_)));
        std::fs::remove_dir_all(&root).unwrap();
        // No stat at all: the /proc entry is gone.
        assert_eq!(odd.alive(id), Ok(false));
        assert_eq!(odd.send(id, Sig::Kill), Delivery::Gone);
        std::thread::sleep(Duration::from_millis(100));
        assert!(kid.child.try_wait().unwrap().is_none(), "the child lives");
        kid.child.kill().unwrap();
        assert_eq!(kid.wait().signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn exited_child_is_gone() {
        let mut kid = Kid::spawn("sh", &["-c", "exit 0"], false);
        let id = kid.id();
        assert_eq!(kid.wait().code(), Some(0));
        assert_eq!(signals().alive(id), Ok(false));
        assert_eq!(signals().send(id, Sig::Term), Delivery::Gone);
    }

    #[test]
    fn zombie_is_gone_without_a_signal() {
        // Review Focus 1: an exited, unreaped child is not alive and takes
        // no signal.
        let mut kid = Kid::spawn("sh", &["-c", "exit 0"], false);
        let id = kid.id();
        until("the zombie", || kid.stat().is_some_and(|(s, _)| s == 'Z'));
        assert_eq!(signals().alive(id), Ok(false));
        assert_eq!(signals().send(id, Sig::Term), Delivery::Gone);
        assert_eq!(signals().send(id, Sig::Kill), Delivery::Gone);
        let status = kid.wait();
        assert_eq!((status.code(), status.signal()), (Some(0), None));
    }

    #[test]
    fn trap_ignores_term_until_kill() {
        let mut kid = Kid::spawn("sh", &["-c", "trap \"\" TERM; sleep 60"], true);
        let id = kid.id();
        // TERM is ignored once the shell ran `trap` (SigIgn bit 15).
        until("the trap", || {
            std::fs::read_to_string(format!("/proc/{}/status", id.pid))
                .ok()
                .and_then(|t| {
                    let mask = t.lines().find_map(|l| l.strip_prefix("SigIgn:"))?;
                    u64::from_str_radix(mask.trim(), 16).ok()
                })
                .is_some_and(|mask| mask & (1 << (libc::SIGTERM - 1)) != 0)
        });
        assert_eq!(signals().send(id, Sig::Term), Delivery::Sent);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(signals().alive(id), Ok(true), "TERM was ignored");
        assert_eq!(signals().send(id, Sig::Kill), Delivery::Sent);
        until("the kill", || signals().alive(id) == Ok(false));
        assert_eq!(kid.wait().signal(), Some(libc::SIGKILL));
    }
}
