use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use super::Invocation;
use super::descriptors::{Descriptor, Descriptors, here_input, open_noclobber};
use crate::syntax::{self, Redirect, RedirectKind};

type Versions = [u64; crate::SHELL_FDS];
type ExpansionView = (Descriptors, Versions);

pub(super) struct DescriptorState {
    persistent: Descriptors,
    versions: Versions,
    expansion: Option<ExpansionView>,
}

impl DescriptorState {
    pub(super) fn new(persistent: Descriptors) -> Self {
        Self {
            persistent,
            versions: [0; crate::SHELL_FDS],
            expansion: None,
        }
    }

    pub(super) fn persistent(&self) -> &Descriptors {
        &self.persistent
    }

    pub(super) fn versions(&self) -> Versions {
        self.versions
    }

    pub(super) fn resolve(&self, base: &Descriptors, versions: Versions) -> Descriptors {
        // Keep command-local redirects except where exec has since replaced a descriptor.
        std::array::from_fn(|fd| {
            if self.versions[fd] == versions[fd] {
                base[fd].clone()
            } else {
                self.persistent[fd].clone()
            }
        })
    }

    pub(super) fn for_expansion(&self) -> Descriptors {
        self.expansion.as_ref().map_or_else(
            || self.persistent.clone(),
            |(base, versions)| self.resolve(base, *versions),
        )
    }

    fn replace_expansion(&mut self, base: Descriptors) -> Option<ExpansionView> {
        self.expansion.replace((base, self.versions))
    }

    fn commit(&mut self, fd: usize, descriptor: Descriptor) {
        self.versions[fd] += 1;
        self.persistent[fd] = descriptor;
    }
}

impl Invocation<'_> {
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
            self.descriptors.commit(fd, descriptors[fd].clone());
        }
    }

    pub(super) fn with_expansion_descriptors<T>(
        &mut self,
        base: Descriptors,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.descriptors.replace_expansion(base);
        let result = run(self);
        self.descriptors.expansion = previous;
        result
    }

    pub(super) fn redirect(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        self.with_expansion_descriptors(descriptors.clone(), |shell| {
            shell.apply_redirects(redirects, descriptors, status)
        })
    }

    fn apply_redirects(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        for redirect in redirects {
            self.descriptors.replace_expansion(descriptors.clone());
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
