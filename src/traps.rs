use std::{
    collections::BTreeMap,
    io,
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

// Standard signals on the supported platforms fit in this array. EXIT is
// synthetic and never installed as an OS signal handler.
const LIMIT: usize = 64;
static PENDING: [AtomicBool; LIMIT] = [const { AtomicBool::new(false) }; LIMIT];
static IGNORE_PIPE: AtomicBool = AtomicBool::new(false);

// Shell-only ignores must not leak into an executed command. Explicit
// trap ignores and ignores inherited on entry are a separate matter.
static SHELL_ONLY_IGNORES: AtomicU64 = AtomicU64::new(0);
pub(crate) const INTERACTIVE_IGNORES: [libc::c_int; 5] = [
    libc::SIGQUIT,
    libc::SIGTERM,
    libc::SIGTTIN,
    libc::SIGTTOU,
    libc::SIGTSTP,
];
static EDITING: AtomicBool = AtomicBool::new(false);
static EDITOR_INTERRUPT: AtomicBool = AtomicBool::new(false);

extern "C" fn interactive_interrupt(_: libc::c_int) {
    if EDITING.load(Ordering::Relaxed) {
        EDITOR_INTERRUPT.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct Editing;

impl Editing {
    pub(crate) fn start() -> Self {
        EDITING.store(true, Ordering::Relaxed);
        Self
    }
}

impl Drop for Editing {
    fn drop(&mut self) {
        EDITING.store(false, Ordering::Relaxed);
        EDITOR_INTERRUPT.store(false, Ordering::Relaxed);
    }
}

pub(crate) fn take_editor_interrupt() -> bool {
    EDITOR_INTERRUPT.swap(false, Ordering::Relaxed)
}

pub(crate) fn editor_interrupt_pending() -> bool {
    EDITOR_INTERRUPT.load(Ordering::Relaxed)
}

pub(crate) fn editing() -> bool {
    EDITING.load(Ordering::Relaxed)
}

unsafe extern "C" {
    fn zledsh_pipe_ignored_on_entry() -> libc::c_int;
}

pub(crate) fn restore_entry_pipe() -> io::Result<()> {
    let ignored = unsafe { zledsh_pipe_ignored_on_entry() } != 0;
    inherit_pipe_ignore(ignored);
    set_action(
        libc::SIGPIPE,
        if ignored {
            libc::SIG_IGN
        } else {
            libc::SIG_DFL
        },
    )
}

fn set_action(signal: libc::c_int, handler: usize) -> io::Result<()> {
    let mut next: libc::sigaction = unsafe { std::mem::zeroed() };
    next.sa_flags = libc::SA_RESTART;
    next.sa_sigaction = handler;
    unsafe { libc::sigemptyset(&mut next.sa_mask) };
    if unsafe { libc::sigaction(signal, &next, std::ptr::null_mut()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

extern "C" fn received(signal: libc::c_int) {
    if let Some(pending) = PENDING.get(signal as usize) {
        pending.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn pending() -> Option<libc::c_int> {
    PENDING
        .iter()
        .position(|flag| flag.load(Ordering::Relaxed))
        .map(|signal| signal as libc::c_int)
}

// Leave unvisited flags pending when a trap unwinds the current frame.
pub(crate) fn take_pending() -> impl Iterator<Item = libc::c_int> {
    PENDING.iter().enumerate().filter_map(|(signal, flag)| {
        flag.swap(false, Ordering::Relaxed)
            .then_some(signal as libc::c_int)
    })
}

pub(crate) const SIGNALS: &[(&str, libc::c_int)] = &[
    ("EXIT", 0),
    ("ABRT", libc::SIGABRT),
    ("ALRM", libc::SIGALRM),
    ("BUS", libc::SIGBUS),
    ("CHLD", libc::SIGCHLD),
    ("CONT", libc::SIGCONT),
    ("FPE", libc::SIGFPE),
    ("HUP", libc::SIGHUP),
    ("ILL", libc::SIGILL),
    ("INT", libc::SIGINT),
    ("KILL", libc::SIGKILL),
    ("PIPE", libc::SIGPIPE),
    ("POLL", libc::SIGIO),
    ("PROF", libc::SIGPROF),
    ("QUIT", libc::SIGQUIT),
    ("SEGV", libc::SIGSEGV),
    ("STOP", libc::SIGSTOP),
    ("SYS", libc::SIGSYS),
    ("TERM", libc::SIGTERM),
    ("TRAP", libc::SIGTRAP),
    ("TSTP", libc::SIGTSTP),
    ("TTIN", libc::SIGTTIN),
    ("TTOU", libc::SIGTTOU),
    ("URG", libc::SIGURG),
    ("USR1", libc::SIGUSR1),
    ("USR2", libc::SIGUSR2),
    ("VTALRM", libc::SIGVTALRM),
    ("XCPU", libc::SIGXCPU),
    ("XFSZ", libc::SIGXFSZ),
    ("WINCH", libc::SIGWINCH),
];

pub(crate) fn condition(bytes: &[u8]) -> Result<libc::c_int, String> {
    let value = std::str::from_utf8(bytes).map_err(|_| {
        format!(
            "unknown or unsupported condition: {}",
            String::from_utf8_lossy(bytes)
        )
    })?;
    let number = value.parse().ok();
    let name = value.strip_prefix("SIG").unwrap_or(value);
    SIGNALS
        .iter()
        .find_map(|&(symbol, signal)| (symbol == name || number == Some(signal)).then_some(signal))
        .ok_or_else(|| format!("unknown or unsupported condition: {value}"))
}

fn action(signal: libc::c_int) -> io::Result<libc::sigaction> {
    let mut old = MaybeUninit::uninit();
    if unsafe { libc::sigaction(signal, std::ptr::null(), old.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { old.assume_init() })
}

// Used in the fork child as well: only sigaction and a lock-free atomic load.
pub(crate) fn child_ignores(signal: libc::c_int) -> bool {
    if signal == libc::SIGPIPE {
        // Rust ignores SIGPIPE on startup even when the parent did not.
        return IGNORE_PIPE.load(Ordering::Relaxed);
    }
    SHELL_ONLY_IGNORES.load(Ordering::Relaxed) & (1 << signal) == 0
        && action(signal).is_ok_and(|old| old.sa_sigaction == libc::SIG_IGN)
}

pub(crate) fn inherit_pipe_ignore(ignored: bool) {
    IGNORE_PIPE.store(ignored, Ordering::Relaxed);
}

#[derive(Default)]
pub(crate) struct Traps {
    actions: BTreeMap<libc::c_int, Vec<u8>>,
    original: BTreeMap<libc::c_int, libc::sigaction>,
    interactive_entry: BTreeMap<libc::c_int, libc::sigaction>,
    shell_only: u64,
    pub inherited_pipe_ignore: bool,
    pub inherited: Option<BTreeMap<libc::c_int, Vec<u8>>>,
}

impl Traps {
    pub(crate) fn with_entry_pipe() -> Self {
        let mut traps = Self::default();
        traps.inherited_pipe_ignore = IGNORE_PIPE.load(Ordering::Relaxed);
        traps
    }

    pub(crate) fn start_interactive(&mut self) -> io::Result<()> {
        for signal in INTERACTIVE_IGNORES.into_iter().chain([libc::SIGINT]) {
            let entry = action(signal)?;
            let handler = if signal == libc::SIGINT {
                interactive_interrupt as *const () as usize
            } else {
                libc::SIG_IGN
            };
            set_action(signal, handler)?;
            self.interactive_entry.insert(signal, entry);
            if handler == libc::SIG_IGN && entry.sa_sigaction != libc::SIG_IGN {
                self.shell_only |= 1 << signal;
            }
        }
        SHELL_ONLY_IGNORES.store(self.shell_only, Ordering::Relaxed);
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn has_signal_actions(&self) -> bool {
        self.actions
            .iter()
            .any(|(&signal, action)| signal != 0 && !action.is_empty())
    }

    pub fn get(&self, signal: libc::c_int) -> Option<&[u8]> {
        self.actions
            .get(&signal)
            .map(Vec::as_slice)
            .filter(|value| !value.is_empty())
    }

    pub fn take_exit(&mut self) -> Option<Vec<u8>> {
        self.actions.remove(&0).filter(|value| !value.is_empty())
    }

    pub fn set(&mut self, signal: libc::c_int, value: &[u8], interactive: bool) -> io::Result<()> {
        if matches!(signal, libc::SIGKILL | libc::SIGSTOP) {
            return if value == b"-" {
                Ok(())
            } else {
                let name = if signal == libc::SIGKILL {
                    "KILL"
                } else {
                    "STOP"
                };
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{name} cannot be trapped"),
                ))
            };
        }
        if signal != 0 {
            let original = match self.original.get(&signal) {
                Some(old) => *old,
                None => action(signal)?,
            };
            if !interactive
                && original.sa_sigaction == libc::SIG_IGN
                && (signal != libc::SIGPIPE || self.inherited_pipe_ignore)
            {
                return Ok(());
            }
            let mut next = original;
            // Use the shell's original disposition on reset, including its
            // internal SIGPIPE handling; external programs get their own.
            if value != b"-" {
                next = unsafe { std::mem::zeroed() };
                next.sa_flags = libc::SA_RESTART;
                next.sa_sigaction = if value.is_empty() {
                    libc::SIG_IGN
                } else {
                    received as *const () as usize
                };
                unsafe { libc::sigemptyset(&mut next.sa_mask) };
            }
            if unsafe { libc::sigaction(signal, &next, std::ptr::null_mut()) } < 0 {
                return Err(io::Error::last_os_error());
            }
            self.original.entry(signal).or_insert(original);
            let bit = 1 << signal;
            if self.shell_only & bit != 0 {
                if value == b"-" {
                    SHELL_ONLY_IGNORES.fetch_or(bit, Ordering::Relaxed);
                } else {
                    SHELL_ONLY_IGNORES.fetch_and(!bit, Ordering::Relaxed);
                }
            }
            if signal == libc::SIGPIPE {
                inherit_pipe_ignore(
                    value.is_empty() || value == b"-" && self.inherited_pipe_ignore,
                );
            }
        }
        if value == b"-" {
            self.actions.remove(&signal);
        } else {
            self.actions.insert(signal, value.into());
        }
        Ok(())
    }

    pub fn snapshot(&self) -> BTreeMap<libc::c_int, Vec<u8>> {
        let mut result = self.actions.clone();
        for &(_, signal) in SIGNALS {
            if signal != 0 && child_ignores(signal) {
                result.entry(signal).or_default();
            }
        }
        result
    }

    pub fn listing(
        &self,
        defaults: bool,
        requested: &[libc::c_int],
    ) -> Vec<(&'static str, Vec<u8>)> {
        let snapshot = self.inherited.clone().unwrap_or_else(|| self.snapshot());
        SIGNALS
            .iter()
            .filter_map(|&(name, signal)| {
                if !requested.is_empty() && !requested.contains(&signal) {
                    return None;
                }
                snapshot
                    .get(&signal)
                    .cloned()
                    .or_else(|| defaults.then(|| b"-".to_vec()))
                    .map(|value| (name, value))
            })
            .collect()
    }
}

impl Drop for Traps {
    fn drop(&mut self) {
        for (&signal, original) in &self.original {
            unsafe { libc::sigaction(signal, original, std::ptr::null_mut()) };
            PENDING[signal as usize].store(false, Ordering::Relaxed);
            if signal == libc::SIGPIPE {
                inherit_pipe_ignore(false);
            }
        }
        if !self.interactive_entry.is_empty() {
            for (&signal, entry) in &self.interactive_entry {
                unsafe { libc::sigaction(signal, entry, std::ptr::null_mut()) };
            }
            SHELL_ONLY_IGNORES.fetch_and(!self.shell_only, Ordering::Relaxed);
        }
    }
}
