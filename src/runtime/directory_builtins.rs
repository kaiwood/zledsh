use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::Invocation;
use super::descriptors::{Descriptor, write_path};

pub(super) struct CdError {
    pub(super) status: u8,
    pub(super) message: String,
}

impl<'a> Invocation<'a> {
    pub(super) fn print_directory(
        &self,
        args: &[String],
        output: &Descriptor,
    ) -> Result<(), String> {
        let (physical, _, operands) = directory_options(args, false)?;
        if !operands.is_empty() {
            return Err("expected pwd [-L|-P]".into());
        }
        self.working_directory(physical)
            .and_then(|path| write_path(output, &path))
            .map_err(|error| error.to_string())
    }

    fn working_directory(&self, physical: bool) -> io::Result<std::path::PathBuf> {
        if physical {
            std::env::current_dir()
        } else {
            crate::directory::logical(self.variable_os("PWD").as_deref().map(std::path::Path::new))
        }
    }

    pub(super) fn change_directory(
        &mut self,
        args: &[OsString],
        output: Option<&Descriptor>,
    ) -> Result<(), CdError> {
        use std::path::{Path, PathBuf};

        let (physical, require_pwd, operands) =
            directory_options(args, true).map_err(|message| CdError { status: 1, message })?;
        let strict = physical && require_pwd;
        let failed = |message| CdError {
            status: if strict { 2 } else { 1 },
            message,
        };
        let print_previous = operands == ["-"];
        let destination = match operands {
            [] => self
                .variable_os("HOME")
                .ok_or_else(|| failed("HOME is not set".into()))?,
            [_] if print_previous => self
                .variable_os("OLDPWD")
                .ok_or_else(|| failed("OLDPWD is not set".into()))?,
            [path] => path.into(),
            _ => return Err(failed("expected at most one directory".into())),
        };
        if destination.is_empty() {
            return Err(failed("empty directory name".into()));
        }
        self.ensure_writable("PWD").map_err(failed)?;
        self.ensure_writable("OLDPWD").map_err(failed)?;
        let previous = self
            .working_directory(false)
            .map_err(|error| failed(error.to_string()))?;
        let operand = Path::new(&destination);
        let mut path = PathBuf::from(operand);
        let mut print = print_previous;
        if !operand.is_absolute() && !operand.starts_with(".") && !operand.starts_with("..") {
            if let Some(cdpath) = self.variable_os("CDPATH") {
                for entry in cdpath.as_bytes().split(|&byte| byte == b':') {
                    let candidate = Path::new(OsStr::from_bytes(entry)).join(operand);
                    if candidate.is_dir() {
                        path = candidate;
                        print |= !entry.is_empty();
                        break;
                    }
                }
            }
        }
        let chdir_error = |error| failed(format!("{}: {error}", path.display()));
        let logical = if physical {
            None
        } else {
            Some(crate::directory::normalize(&previous.join(&path)).map_err(chdir_error)?)
        };
        let mut chdir_path = logical.as_deref().unwrap_or(&path);
        // POSIX cd step 9: shorten an overlong logical path when PWD is
        // its prefix, without shortening the value assigned to PWD.
        let path_max = libc::PATH_MAX as usize;
        if logical.is_some()
            && chdir_path.as_os_str().as_bytes().len() >= path_max
            && operand.as_os_str().as_bytes().len() < path_max
        {
            if let Ok(relative) = chdir_path.strip_prefix(&previous) {
                chdir_path = if relative.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    relative
                };
            }
        }
        std::env::set_current_dir(chdir_path).map_err(chdir_error)?;
        self.hashed_paths.clear();
        self.assign_bytes("OLDPWD", previous.into_os_string().into_vec())
            .map_err(failed)?;
        self.exported.insert("OLDPWD".into());
        let current = match logical.map_or_else(std::env::current_dir, Ok) {
            Ok(path) => path,
            Err(error) if strict => {
                return Err(CdError {
                    status: 1,
                    message: error.to_string(),
                });
            }
            Err(_) => return Ok(()),
        };
        self.assign_bytes("PWD", current.as_os_str().as_bytes().to_vec())
            .map_err(failed)?;
        self.exported.insert("PWD".into());
        if let Some(output) = output.filter(|_| print) {
            write_path(output, &current).map_err(|error| failed(error.to_string()))?;
        }
        Ok(())
    }

    pub(super) fn directory_stack_command(
        &mut self,
        name: &str,
        args: &[String],
        output: &Descriptor,
    ) -> Result<(), String> {
        let (stay, args) = match args {
            [flag, rest @ ..] if flag == "-n" && name != "dirs" => (true, rest),
            _ => (false, args),
        };
        let quoted_path = args.first().is_some_and(|arg| arg == "--");
        let args = if quoted_path { &args[1..] } else { args };
        let cwd = self
            .working_directory(false)
            .map_err(|error| error.to_string())?
            .into_os_string()
            .into_string()
            .map_err(|_| "directory is not UTF-8")?;
        let mut stack = vec![cwd.clone()];
        stack.extend(self.directory_stack.iter().cloned());
        let index = |arg: &str| -> Result<usize, String> {
            let number = arg
                .get(1..)
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&n| n < stack.len())
                .ok_or("invalid stack index")?;
            Ok(if arg.starts_with('-') {
                stack.len() - number - 1
            } else {
                number
            })
        };
        match (name, args) {
            ("dirs", []) => {}
            ("pushd", []) if stay => {}
            ("pushd", []) if stack.len() > 1 => stack.swap(0, 1),
            ("pushd", [arg]) if !quoted_path && arg.starts_with(['+', '-']) => {
                let index = index(arg)?;
                if !stay {
                    stack.rotate_left(index);
                }
            }
            ("pushd", [path]) if stay => {
                let absolute = std::path::Path::new(&cwd).join(path);
                stack.insert(1, absolute.to_string_lossy().into_owned());
            }
            ("pushd", [path]) => {
                self.change_directory(&["--".into(), path.into()], None)
                    .map_err(|error| error.message)?;
                stack.insert(
                    0,
                    self.working_directory(false)
                        .map_err(|error| error.to_string())?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            ("popd", [] | [_]) if stack.len() > 1 => {
                let index = match args {
                    [arg] if arg.starts_with(['+', '-']) => index(arg)?,
                    [] => 0,
                    _ => return Err("expected a stack index".into()),
                };
                stack.remove(if stay && index == 0 { 1 } else { index });
            }
            ("pushd" | "popd", []) => return Err("directory stack is empty".into()),
            _ => return Err("unexpected directory stack arguments".into()),
        }
        if self
            .working_directory(false)
            .map_err(|error| error.to_string())?
            != std::path::Path::new(&stack[0])
        {
            self.change_directory(&["--".into(), stack[0].as_str().into()], None)
                .map_err(|error| error.message)?;
        }
        self.directory_stack = stack[1..].to_vec();
        output
            .write(&format!("{}\n", stack.join(" ")))
            .map_err(|error| error.to_string())
    }
}

fn directory_options<T: AsRef<OsStr>>(
    mut args: &[T],
    cd: bool,
) -> Result<(bool, bool, &[T]), String> {
    let mut physical = false;
    let mut require_pwd = false;
    while let [first, tail @ ..] = args {
        let first = first.as_ref();
        if first == "--" {
            return Ok((physical, require_pwd, tail));
        }
        if first == "-" || !first.as_bytes().starts_with(b"-") {
            break;
        }
        for flag in first.to_str().ok_or("expected UTF-8 directory options")?[1..].chars() {
            match flag {
                'L' => physical = false,
                'P' => physical = true,
                'e' if cd => require_pwd = true,
                _ => return Err(format!("unsupported option: -{flag}")),
            }
        }
        args = tail;
    }
    Ok((physical, require_pwd, args))
}
