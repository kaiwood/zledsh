/// Split a signed option group into its toggle, short flags, and optional name.
/// An empty name after `o` means the caller must handle the next operand.
pub(crate) fn split_group(flag: &str) -> (bool, &str, Option<&str>) {
    let group = &flag[1..];
    let (short, named) = group
        .split_once('o')
        .map_or((group, None), |(short, named)| (short, Some(named)));
    (flag.starts_with('-'), short, named)
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ShellOptions {
    pub interactive: bool,
    pub monitor: Option<bool>,
    pub notify: bool,
    pub vi: bool,
    pub allexport: bool,
    pub errexit: bool,
    pub pipefail: bool,
    pub noglob: bool,
    pub nolog: bool,
    pub ignoreeof: bool,
    pub noexec: bool,
    pub nounset: bool,
    pub globstar: bool,
    pub hashall: bool,
    pub noclobber: bool,
    pub plainprompt: bool,
    pub promptsubst: bool,
    pub verbose: bool,
    pub xtrace: bool,
}

impl ShellOptions {
    pub fn set_named(&mut self, name: &str, enabled: bool) -> Result<(), String> {
        match name {
            "allexport" => self.allexport = enabled,
            "monitor" => self.monitor = Some(enabled),
            "notify" => self.notify = enabled,
            "vi" => self.vi = enabled,
            "errexit" => self.errexit = enabled,
            "pipefail" => self.pipefail = enabled,
            "globstar" => self.globstar = enabled,
            "hashall" => self.hashall = enabled,
            "ignoreeof" => self.ignoreeof = enabled,
            "noexec" => self.noexec = enabled,
            "nounset" => self.nounset = enabled,
            "noglob" => self.noglob = enabled,
            // Obsolescent UP option: record the setting without changing history.
            "nolog" => self.nolog = enabled,
            "noclobber" => self.noclobber = enabled,
            "xtrace" => self.xtrace = enabled,
            "verbose" => self.verbose = enabled,
            "plainprompt" => self.plainprompt = enabled,
            "promptsubst" => self.promptsubst = enabled,
            _ => return Err(format!("unsupported option: {name}")),
        }
        Ok(())
    }

    pub fn named(self) -> impl Iterator<Item = (&'static str, bool)> {
        [
            ("allexport", self.allexport),
            ("errexit", self.errexit),
            ("globstar", self.globstar),
            ("hashall", self.hashall),
            ("ignoreeof", self.ignoreeof),
            ("monitor", self.monitor.unwrap_or(false)),
            ("notify", self.notify),
            ("noclobber", self.noclobber),
            ("noexec", self.noexec),
            ("noglob", self.noglob),
            ("nolog", self.nolog),
            ("nounset", self.nounset),
            ("pipefail", self.pipefail),
            ("plainprompt", self.plainprompt),
            ("promptsubst", self.promptsubst),
            ("verbose", self.verbose),
            ("vi", self.vi),
            ("xtrace", self.xtrace),
        ]
        .into_iter()
    }

    pub fn set_short(&mut self, letter: char, enabled: bool) -> Result<(), String> {
        match letter {
            'x' => self.xtrace = enabled,
            'm' => self.monitor = Some(enabled),
            'b' => self.notify = enabled,
            'v' => self.verbose = enabled,
            'a' => self.allexport = enabled,
            'e' => self.errexit = enabled,
            'n' => self.noexec = enabled,
            'u' => self.nounset = enabled,
            'f' => self.noglob = enabled,
            'h' => self.hashall = enabled,
            'C' => self.noclobber = enabled,
            _ => {
                return Err(format!(
                    "unsupported option: {}{letter}",
                    if enabled { '-' } else { '+' }
                ));
            }
        }
        Ok(())
    }

    pub fn letters(self) -> String {
        let mut letters = String::new();
        if self.noclobber {
            letters.push('C');
        }
        if self.allexport {
            letters.push('a');
        }
        if self.notify {
            letters.push('b');
        }
        if self.errexit {
            letters.push('e');
        }
        if self.noglob {
            letters.push('f');
        }
        if self.hashall {
            letters.push('h');
        }
        if self.interactive {
            letters.push('i');
        }
        if self.monitor.unwrap_or(false) {
            letters.push('m');
        }
        if self.noexec {
            letters.push('n');
        }
        if self.nounset {
            letters.push('u');
        }
        if self.verbose {
            letters.push('v');
        }
        if self.xtrace {
            letters.push('x');
        }
        letters
    }
}
