use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use super::Invocation;
use super::descriptors::{Descriptor, Descriptors, here_input, open_noclobber};
use crate::syntax::{self, Redirect, RedirectKind};

impl<'a> Invocation<'a> {
    pub(super) fn updated_descriptors(
        &self,
        base: &Descriptors,
        versions: [u64; crate::SHELL_FDS],
    ) -> Descriptors {
        // Keep command-local redirects except where exec has since replaced a descriptor.
        std::array::from_fn(|fd| {
            if self.fd_versions[fd] == versions[fd] {
                base[fd].clone()
            } else {
                self.persistent_fds[fd].clone()
            }
        })
    }

    pub(super) fn commit_exec_redirects(
        &mut self,
        redirects: &[Redirect],
        descriptors: &Descriptors,
    ) {
        for redirect in redirects {
            let fd = match redirect {
                Redirect::File { fd, .. }
                | Redirect::Here { fd, .. }
                | Redirect::HereString { fd, .. } => *fd,
            };
            self.fd_versions[fd] += 1;
            self.persistent_fds[fd] = descriptors[fd].clone();
        }
    }

    pub(super) fn redirect(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        let previous = self
            .expansion_fds
            .replace((descriptors.clone(), self.fd_versions));
        let result = self.apply_redirects(redirects, descriptors, status);
        self.expansion_fds = previous;
        result
    }

    fn apply_redirects(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        for redirect in redirects {
            self.expansion_fds = Some((descriptors.clone(), self.fd_versions));
            let (fd, target, kind) = match redirect {
                Redirect::File { fd, target, kind } => (*fd, target, *kind),
                Redirect::Here { fd, document } => {
                    if self.agent_command() {
                        return Err("here-documents must be submitted by the user".into());
                    }
                    let text = document.text.borrow();
                    let expanded;
                    let text = if document.expand {
                        expanded = self
                            .expand_bytes(
                                &syntax::here_word(
                                    &text,
                                    self.source_encoding.clone(),
                                    self.character_locale().as_ref(),
                                )?,
                                status,
                            )?
                            .join(&b' ');
                        expanded.as_slice()
                    } else {
                        expanded = self.source_encoding.decode(&text).into_owned();
                        expanded.as_slice()
                    };
                    descriptors[*fd] = here_input(text, false)?;
                    continue;
                }
                Redirect::HereString { fd, word } => {
                    if self.agent_command() {
                        return Err("here-strings must be submitted by the user".into());
                    }
                    let text = self.expand_bytes(word, status)?.join(&b' ');
                    descriptors[*fd] = here_input(&text, true)?;
                    continue;
                }
            };
            if self.agent_command()
                && (!matches!(fd, 1 | 2)
                    || matches!(
                        kind,
                        RedirectKind::Read | RedirectKind::ReadWrite | RedirectKind::DuplicateInput
                    ))
            {
                return Err(
                    "this file descriptor redirection must be submitted by the user".into(),
                );
            }
            let targets = self.expand_bytes(target, status)?;
            let [target] = targets.as_slice() else {
                return Err("ambiguous redirection".into());
            };
            let target = OsStr::from_bytes(target);
            let label = target.to_string_lossy();
            descriptors[fd] = match kind {
                RedirectKind::DuplicateInput | RedirectKind::DuplicateOutput => {
                    if self.agent_command() && !matches!(target.as_bytes(), b"1" | b"2") {
                        return Err(
                            "this file descriptor redirection must be submitted by the user".into(),
                        );
                    }
                    if target == "-" {
                        Descriptor::Closed
                    } else {
                        let from = target
                            .to_str()
                            .and_then(syntax::descriptor_number)
                            .ok_or_else(|| {
                                format!("{label}: expected descriptor 0 through 9 or -")
                            })?;
                        let source = &descriptors[from];
                        if !source.is_open() {
                            return Err(format!("{from}: bad file descriptor"));
                        }
                        source.clone()
                    }
                }
                _ => {
                    let file = match kind {
                        RedirectKind::Read => File::open(target),
                        RedirectKind::ReadWrite => OpenOptions::new()
                            .read(true)
                            .write(true)
                            .create(true)
                            .truncate(false)
                            .open(target),
                        RedirectKind::Append => {
                            OpenOptions::new().append(true).create(true).open(target)
                        }
                        RedirectKind::Write if self.options.noclobber => open_noclobber(target),
                        _ => File::create(target),
                    }
                    .map_err(|error| format!("{label}: {}", self.messages().io(&error)))?;
                    Descriptor::File(Rc::new(file))
                }
            };
        }
        Ok(())
    }
}
