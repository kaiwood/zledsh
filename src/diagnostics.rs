mod catalog;

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::Path;

// Writers take a shared lock while marking and emitting diagnostics. A
// nonblocking exclusive sample fails closed if any writer is still active,
// including a stopped worker. No diagnostic text is stored here.
pub(crate) fn write(path: Option<&Path>, emit: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let Some(path) = path else {
        return emit();
    };
    let marker = OpenOptions::new().append(true).open(path)?;
    with_lock(&marker, libc::LOCK_SH, || {
        (&marker).write_all(b"+")?;
        emit()
    })
}

pub(crate) fn generation(path: &Path) -> io::Result<u64> {
    let marker = File::open(path)?;
    with_lock(&marker, libc::LOCK_EX | libc::LOCK_NB, || {
        Ok(marker.metadata()?.len())
    })
}

fn with_lock<T>(
    file: &File,
    mode: libc::c_int,
    operation: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    lock(file, mode)?;
    let result = operation();
    // A concurrent fork can keep the open file description alive after close.
    let unlocked = lock(file, libc::LOCK_UN);
    result.and_then(|value| unlocked.map(|()| value))
}

fn lock(file: &File, mode: libc::c_int) -> io::Result<()> {
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), mode) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_in_progress_and_completed_writes_and_keeps_later_captures_eligible() {
        let marker = tempfile::NamedTempFile::new().unwrap();
        let path = marker.path();
        assert_eq!(generation(path).unwrap(), 0);
        write(Some(path), || {
            assert_eq!(
                generation(path).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(generation(path).unwrap(), 1);
        assert_eq!(generation(path).unwrap(), 1);
    }

    #[test]
    fn another_reference_does_not_keep_a_completed_operation_locked() {
        let marker = tempfile::NamedTempFile::new().unwrap();
        let file = File::open(marker.path()).unwrap();
        let inherited = with_lock(&file, libc::LOCK_SH, || file.try_clone()).unwrap();
        drop(file);
        assert_eq!(generation(marker.path()).unwrap(), 0);
        drop(inherited);
    }
}

pub(crate) fn has_utility_catalog(name: &str) -> bool {
    matches!(
        name,
        "alias"
            | "bg"
            | "cd"
            | "command"
            | "fc"
            | "fg"
            | "getopts"
            | "hash"
            | "jobs"
            | "kill"
            | "printf"
            | "pwd"
            | "read"
            | "type"
            | "ulimit"
            | "umask"
            | "unalias"
            | "wait"
    )
}

/// Core parameter diagnostics. User-supplied expansion messages do not go
/// through this catalog.
#[derive(Clone, Copy)]
pub(crate) enum ParameterMessage {
    Unset,
    UnsetOrNull,
    ReadOnly,
    CannotAssign,
}

impl ParameterMessage {
    fn in_locale(self, french: bool) -> &'static str {
        match (french, self) {
            (true, Self::Unset) => "paramètre non défini",
            (true, Self::UnsetOrNull) => "paramètre non défini ou vide",
            (true, Self::ReadOnly) => "variable en lecture seule",
            (true, Self::CannotAssign) => "impossible d’affecter une valeur à ce paramètre",
            (_, Self::Unset) => "parameter is unset",
            (_, Self::UnsetOrNull) => "parameter is unset or null",
            (_, Self::ReadOnly) => "read-only variable",
            (_, Self::CannotAssign) => "cannot assign to this parameter",
        }
    }
}

pub(crate) struct Messages {
    locale: String,
    paths: Option<OsString>,
    shell: Option<catalog::Catalog>,
    french: bool,
}

impl Messages {
    pub(crate) fn new(locale: String, paths: Option<OsString>) -> Self {
        let paths = paths.filter(|_| catalog::permitted());
        let shell = paths
            .as_deref()
            .and_then(|paths| catalog::Catalog::find(paths, "zledsh", &locale));
        Self {
            french: locale.split(['_', '.', '@', '-']).next() == Some("fr"),
            locale,
            paths,
            shell,
        }
    }

    fn translation(&self, id: i32) -> Option<&str> {
        self.shell.as_ref()?.get(id)
    }

    pub(crate) fn parameter(&self, message: ParameterMessage) -> String {
        let id = match message {
            ParameterMessage::Unset => 4,
            ParameterMessage::UnsetOrNull => 5,
            ParameterMessage::ReadOnly => 6,
            ParameterMessage::CannotAssign => 7,
        };
        self.translation(id)
            .unwrap_or_else(|| message.in_locale(self.french))
            .into()
    }

    pub(crate) fn startup() -> Self {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|name| !name.is_empty()));
        Self::new(
            locale.unwrap_or_else(|| "C".into()),
            std::env::var_os("NLSPATH"),
        )
    }

    pub(crate) fn render(&self, detail: &str) -> String {
        if let Some(text) = self
            .translation(1)
            .and_then(|text| interpolate(text, detail))
        {
            format!("{text}\n")
        } else if self.french {
            format!("zledsh: erreur : {detail}\n")
        } else {
            format!("zledsh: {detail}\n")
        }
    }

    pub(crate) fn utility(&self, name: &str, detail: &str, fallback: &str) -> String {
        if let Some(text) = self
            .paths
            .as_deref()
            .and_then(|paths| {
                catalog::Catalog::find(paths, &format!("zledsh-{name}"), &self.locale)
            })
            .and_then(|catalog| catalog.get(1).and_then(|text| interpolate(text, detail)))
        {
            return format!("{text}\n");
        }
        self.render(fallback)
    }

    pub(crate) fn syntax<'a>(&self, detail: &'a str) -> Cow<'a, str> {
        if let Some(text) = self
            .translation(8)
            .and_then(|text| interpolate(text, detail))
        {
            return text.into();
        }
        if !self.french {
            return detail.into();
        }
        match detail {
            "missing pipeline command or unexpected separator" => {
                "commande manquante dans le pipeline ou séparateur inattendu".into()
            }
            "missing pipeline command" => "commande manquante dans le pipeline".into(),
            "expected a command separator" => "séparateur de commandes attendu".into(),
            "expected a word" => "mot attendu".into(),
            "unclosed single quote" => "apostrophe non fermée".into(),
            "unclosed double quote" => "guillemet non fermé".into(),
            "incomplete command at end of input" => "commande incomplète en fin d’entrée".into(),
            "missing redirection target" => "cible de redirection manquante".into(),
            _ => format!("syntaxe du shell : {detail}").into(),
        }
    }

    pub(crate) fn execution(&self, name: &str, missing: bool) -> String {
        let message = match (self.french, missing) {
            (true, true) => "commande introuvable",
            (true, false) => "exécution impossible",
            (false, true) => "command not found",
            (false, false) => "cannot execute",
        };
        let message = self
            .translation(if missing { 2 } else { 3 })
            .unwrap_or(message);
        format!("{name}: {message}")
    }

    pub(crate) fn io(&self, error: &std::io::Error) -> String {
        let id = match error.raw_os_error() {
            Some(libc::ENOENT) => 9,
            Some(libc::EACCES | libc::EPERM) => 10,
            Some(libc::EEXIST) => 11,
            Some(libc::ENOTDIR) => 12,
            Some(libc::EISDIR) => 13,
            Some(libc::EBADF) => 14,
            _ => 0,
        };
        if let Some(text) = (id != 0).then(|| self.translation(id)).flatten() {
            return text.into();
        }
        if self.french {
            let detail = match error.raw_os_error() {
                Some(libc::ENOENT) => "fichier ou répertoire introuvable",
                Some(libc::EACCES | libc::EPERM) => "permission refusée",
                Some(libc::EEXIST) => "le fichier existe déjà",
                Some(libc::ENOTDIR) => "n’est pas un répertoire",
                Some(libc::EISDIR) => "est un répertoire",
                Some(libc::EBADF) => "descripteur de fichier incorrect",
                _ => return error.to_string(),
            };
            return detail.into();
        }
        error.to_string()
    }
}

// Catalog text is data, not a printf format or shell code. Keep the original
// diagnostic detail exactly once, including any script-supplied text.
fn interpolate(template: &str, detail: &str) -> Option<String> {
    let (before, after) = template.split_once("{detail}")?;
    (!after.contains("{detail}")).then(|| format!("{before}{detail}{after}"))
}
