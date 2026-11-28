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
    pub(crate) fn in_locale(self, locale: &str) -> &'static str {
        let language = locale
            .split(['_', '.', '@', '-'])
            .next()
            .unwrap_or_default();
        match (language, self) {
            ("fr", Self::Unset) => "paramètre non défini",
            ("fr", Self::UnsetOrNull) => "paramètre non défini ou vide",
            ("fr", Self::ReadOnly) => "variable en lecture seule",
            ("fr", Self::CannotAssign) => "impossible d’affecter une valeur à ce paramètre",
            (_, Self::Unset) => "parameter is unset",
            (_, Self::UnsetOrNull) => "parameter is unset or null",
            (_, Self::ReadOnly) => "read-only variable",
            (_, Self::CannotAssign) => "cannot assign to this parameter",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Messages {
    french: bool,
}

impl Messages {
    pub(crate) fn new(locale: &str) -> Self {
        Self {
            french: locale.split(['_', '.', '@', '-']).next() == Some("fr"),
        }
    }

    pub(crate) fn startup() -> Self {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|name| !name.is_empty()));
        Self::new(locale.as_deref().unwrap_or("C"))
    }

    pub(crate) fn render(self, detail: &str) -> String {
        if self.french {
            format!("zledsh: erreur : {detail}\n")
        } else {
            format!("zledsh: {detail}\n")
        }
    }

    pub(crate) fn syntax(self, detail: &str) -> std::borrow::Cow<'_, str> {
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

    pub(crate) fn execution(self, name: &str, missing: bool) -> String {
        let message = match (self.french, missing) {
            (true, true) => "commande introuvable",
            (true, false) => "exécution impossible",
            (false, true) => "command not found",
            (false, false) => "cannot execute",
        };
        format!("{name}: {message}")
    }

    pub(crate) fn io(self, error: &std::io::Error) -> String {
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
