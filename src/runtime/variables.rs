use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::descriptors::Descriptor;
use super::{Invocation, builtin_short_options, quote_scalar, text_operands, valid_name};
use crate::{diagnostics::ParameterMessage, syntax::Word};

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum NumericAttribute {
    Integer,
    Fixed(usize),
    Exponential(usize),
}

impl NumericAttribute {
    fn flag(self) -> String {
        match self {
            Self::Integer => "i".into(),
            Self::Fixed(10) => "F".into(),
            Self::Exponential(10) => "E".into(),
            Self::Fixed(n) => format!("F{n}"),
            Self::Exponential(n) => format!("E{n}"),
        }
    }

    fn format(self, number: crate::arithmetic::Number) -> String {
        match self {
            Self::Integer => number
                .integer()
                .unwrap_or_else(|_| number.float() as i64)
                .to_string(),
            Self::Fixed(precision) => format!("{:.*}", precision, number.float()),
            Self::Exponential(precision) => {
                let text = format!("{:.*e}", precision.saturating_sub(1), number.float());
                if let Some((mantissa, exponent)) = text.split_once('e')
                    && let Ok(exponent) = exponent.parse::<i32>()
                {
                    return format!("{mantissa}e{exponent:+03}");
                }
                text
            }
        }
    }
}

pub(super) struct SavedVariable {
    value: Option<Vec<u8>>,
    numeric: Option<NumericAttribute>,
    array: Option<BTreeMap<usize, String>>,
    exported: bool,
    readonly: bool,
    getopts_offset: Option<usize>,
    unset: bool,
}

impl<'a> Invocation<'a> {
    pub(super) fn set_lineno(&mut self, line: usize) {
        if line != 0 && !self.lineno_disabled {
            self.variables
                .insert("LINENO".into(), line.to_string().into_bytes());
        }
    }

    pub(super) fn restore_variables(&mut self, variables: HashMap<String, SavedVariable>) {
        for (name, saved) in variables {
            if name == "PATH" {
                self.hashed_paths.clear();
            }
            if let Some(offset) = saved.getopts_offset {
                self.getopts_offset = offset;
            }
            if let Some(value) = saved.value {
                self.variables.insert(name.clone(), value);
            } else {
                self.variables.remove(&name);
            }
            if let Some(numeric) = saved.numeric {
                self.numeric_attributes.insert(name.clone(), numeric);
            } else {
                self.numeric_attributes.remove(&name);
            }
            if let Some(array) = saved.array {
                self.arrays.insert(name.clone(), array);
            } else {
                self.arrays.remove(&name);
            }
            if saved.unset {
                self.unset.insert(name.clone());
            } else {
                self.unset.remove(&name);
            }
            if saved.readonly {
                self.readonly.insert(name.clone());
            } else {
                self.readonly.remove(&name);
            }
            if saved.exported {
                self.exported.insert(name);
            } else {
                self.exported.remove(&name);
            }
        }
    }

    pub(super) fn assign_array(
        &mut self,
        name: &str,
        words: &[Word],
        local: bool,
    ) -> Result<u8, String> {
        self.ensure_writable(name)?;
        let mut status = None;
        let values = text_operands(&self.expand_words(words, &mut status)?)?;
        if local {
            self.save_local(name)?;
        }
        self.hide_scalar(name);
        self.numeric_attributes.remove(name);
        self.arrays
            .insert(name.into(), values.into_iter().enumerate().collect());
        Ok(status.unwrap_or(0))
    }

    fn save_local(&mut self, name: &str) -> Result<(), String> {
        let saved = self.save_variable(name);
        let frame = self
            .locals
            .last_mut()
            .ok_or("local: only available in a function")?;
        frame.entry(name.into()).or_insert(saved);
        Ok(())
    }

    pub(super) fn save_variable(&self, name: &str) -> SavedVariable {
        SavedVariable {
            value: self.variables.get(name).cloned(),
            numeric: self.numeric_attributes.get(name).copied(),
            array: self.arrays.get(name).cloned(),
            exported: self.exported.contains(name),
            readonly: self.readonly.contains(name),
            getopts_offset: (name == "OPTIND").then_some(self.getopts_offset),
            unset: self.unset.contains(name),
        }
    }

    pub(super) fn set_locals(&mut self, args: &[String], output: &Descriptor) -> u8 {
        if self.locals.is_empty() {
            self.report(output, "local: only available in a function");
            return 2;
        }
        for arg in args {
            let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
            if !valid_name(name) {
                self.report(output, "local: expected a variable name or assignment");
                return 2;
            }
            if let Err(error) = self.ensure_writable(name) {
                self.report(output, &format!("local: {error}"));
                return 2;
            }
            self.save_local(name).expect("local frame checked above");
            self.arrays.remove(name);
            self.numeric_attributes.remove(name);
            self.assign_value(name, value.into())
                .expect("writable variable checked above");
            self.unset.remove(name);
        }
        0
    }

    pub(super) fn set(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), String> {
        if args.is_empty() {
            let mut variables: BTreeMap<_, _> = std::env::vars_os()
                .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_vec())))
                .filter(|(name, _)| valid_name(name) && !self.unset.contains(name))
                .collect();
            variables.extend(self.variables.clone());
            let mut entries: Vec<_> = variables
                .into_iter()
                .map(|(name, value)| {
                    let key =
                        CString::new(name.as_bytes()).expect("variable names do not contain NUL");
                    (name, value, key)
                })
                .collect();
            self.with_matching_locale(|| {
                entries.sort_unstable_by(|(left, _, lkey), (right, _, rkey)| {
                    crate::locale::Locale::collate(lkey, rkey).then_with(|| left.cmp(right))
                });
            });
            for (name, value, _) in entries {
                let quoted = quote_scalar(&value);
                output
                    .write(&format!("{name}={quoted}\n"))
                    .map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        let mut remaining = args;
        let mut options = self.options;
        while let [flag, rest @ ..] = remaining {
            match flag.to_str() {
                Some("-o" | "+o") if rest.is_empty() => {
                    for (name, active) in options.named() {
                        let line = if flag == "-o" {
                            format!("{name} {}\n", if active { "on" } else { "off" })
                        } else {
                            format!("set {}o {name}\n", if active { '-' } else { '+' })
                        };
                        output.write(&line).map_err(|error| error.to_string())?;
                    }
                    break;
                }
                Some("--") => {
                    self.args = rest.iter().map(|arg| arg.as_bytes().to_vec()).collect();
                    break;
                }
                Some(value) if value.len() > 1 && value.starts_with(['-', '+']) => {
                    let (enabled, short, named) = crate::options::split_group(value);
                    for letter in short.chars() {
                        options.set_short(letter, enabled)?;
                    }
                    remaining = rest;
                    if let Some(name) = named {
                        let name = if name.is_empty() {
                            let (name, tail) = rest
                                .split_first()
                                .ok_or("expected an option name after o")?;
                            remaining = tail;
                            name.to_str().ok_or("expected UTF-8 option name")?
                        } else {
                            name
                        };
                        options.set_named(name, enabled)?;
                    }
                }
                None if flag.as_bytes().len() > 1 && flag.as_bytes().starts_with(b"-") => {
                    return Err("expected UTF-8 option flags".into());
                }
                _ => {
                    self.args = remaining
                        .iter()
                        .map(|arg| arg.as_bytes().to_vec())
                        .collect();
                    break;
                }
            }
        }
        self.options = options;
        Ok(())
    }

    fn list_exports(&self, output: &Descriptor) -> Result<(), String> {
        let mut names: BTreeSet<_> = self.exported.iter().cloned().collect();
        names.extend(
            std::env::vars_os()
                .filter_map(|(name, _)| name.into_string().ok())
                .filter(|name| valid_name(name) && self.inherits_export(name)),
        );
        let mut listing = String::new();
        for name in names {
            listing.push_str("export ");
            listing.push_str(&name);
            if let Some(value) = self.variable_os(&name) {
                listing.push('=');
                listing.push_str(&quote_scalar(value.as_bytes()));
            }
            listing.push('\n');
        }
        output.write(&listing).map_err(|error| error.to_string())
    }

    fn inherits_export(&self, name: &str) -> bool {
        !self.unset.contains(name)
            && (!matches!(name, "OPTIND" | "OPTARG") || self.exported.contains(name))
    }

    pub(super) fn execution_environment(&self) -> (OsString, HashMap<OsString, OsString>) {
        let path = self.command_path();
        let mut env: HashMap<OsString, OsString> = std::env::vars_os()
            .filter(|(name, _)| name.to_str().is_none_or(|name| self.inherits_export(name)))
            .collect();
        for (name, value) in &self.variables {
            if self.exported.contains(name) || env.contains_key(OsStr::new(name)) {
                env.insert(
                    name.into(),
                    OsString::from_vec(self.format_variable(name, value)),
                );
            }
        }
        (path, env)
    }

    pub(super) fn mark_readonly(
        &mut self,
        args: &[OsString],
        output: &Descriptor,
    ) -> Result<(), String> {
        let operands = listing_operands(args)?;
        if operands.is_none() || args.is_empty() {
            let mut names: Vec<_> = self.readonly.iter().collect();
            names.sort_unstable();
            for name in names {
                let binding = match self.variable_os(name) {
                    Some(value) => format!("{name}={}", quote_scalar(value.as_bytes())),
                    None => name.clone(),
                };
                output
                    .write(&format!("readonly {binding}\n"))
                    .map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        for arg in operands.unwrap_or_default() {
            let bytes = arg.as_bytes();
            let boundary = bytes
                .iter()
                .position(|&byte| byte == b'=')
                .unwrap_or(bytes.len());
            let name = std::str::from_utf8(&bytes[..boundary]).unwrap_or_default();
            if !valid_name(name) {
                return Err("expected a variable name or assignment".into());
            }
            if let Some(value) = bytes.get(boundary + 1..) {
                self.assign_bytes(name, value.to_vec())?;
            }
            self.readonly.insert(name.into());
        }
        Ok(())
    }

    pub(super) fn ensure_writable(&self, name: &str) -> Result<(), String> {
        if self.readonly.contains(name) {
            Err(format!(
                "{name}: {}",
                self.parameter_message(ParameterMessage::ReadOnly)
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn assign_value(&mut self, name: &str, value: String) -> Result<(), String> {
        self.assign_bytes(name, value.into_bytes())
    }

    pub(super) fn assign_bytes(&mut self, name: &str, value: Vec<u8>) -> Result<(), String> {
        self.ensure_writable(name)?;
        let value = if let Some(attribute) = self.numeric_attributes.get(name).copied() {
            let value =
                std::str::from_utf8(&value).map_err(|_| "numeric assignment is not text")?;
            let number = if value.trim().is_empty() {
                crate::arithmetic::Number::Integer(0)
            } else {
                self.evaluate_arithmetic_mode(value, true)?
            };
            match attribute {
                NumericAttribute::Integer => attribute.format(number),
                _ => crate::arithmetic::Number::Float(number.float()).to_string(),
            }
            .into_bytes()
        } else {
            value
        };
        self.note_scalar_assignment_or_unset(name);
        self.variables.insert(name.into(), value);
        if self.options.allexport {
            self.exported.insert(name.into());
        }
        Ok(())
    }

    fn unset_variable(&mut self, name: &str) -> Result<(), String> {
        self.ensure_writable(name)?;
        self.note_scalar_assignment_or_unset(name);
        self.arrays.remove(name);
        self.numeric_attributes.remove(name);
        self.hide_scalar(name);
        self.exported.remove(name);
        Ok(())
    }

    // Hide both a shell scalar and any inherited environment value, without
    // touching an array of the same name or its variable attributes.
    pub(super) fn hide_scalar(&mut self, name: &str) {
        self.variables.remove(name);
        self.unset.insert(name.into());
    }

    fn note_scalar_assignment_or_unset(&mut self, name: &str) {
        if name == "LINENO" {
            self.lineno_disabled = true;
        }
        if name == "PATH" {
            self.hashed_paths.clear();
        }
        if name == "OPTIND" {
            self.getopts_offset = 0;
        }
    }

    fn format_variable(&self, name: &str, value: &[u8]) -> Vec<u8> {
        if let Some(attribute @ (NumericAttribute::Fixed(_) | NumericAttribute::Exponential(_))) =
            self.numeric_attributes.get(name)
            && let Some(number) = std::str::from_utf8(value)
                .ok()
                .and_then(|text| text.parse::<f64>().ok())
        {
            return attribute
                .format(crate::arithmetic::Number::Float(number))
                .into_bytes();
        }
        value.to_vec()
    }

    pub(crate) fn variable_os(&self, name: &str) -> Option<OsString> {
        if let Some(value) = self.variables.get(name) {
            return Some(OsString::from_vec(self.format_variable(name, value)));
        }
        self.raw_variable_os(name)
    }

    pub(super) fn raw_variable_os(&self, name: &str) -> Option<OsString> {
        self.variables
            .get(name)
            .cloned()
            .map(OsString::from_vec)
            .or_else(|| {
                if self.unset.contains(name) {
                    None
                } else {
                    std::env::var_os(name)
                }
            })
    }

    pub fn variable(&self, name: &str) -> Option<String> {
        self.variable_os(name)
            .and_then(|value| value.into_string().ok())
    }

    pub(super) fn export_variables(
        &mut self,
        args: &[OsString],
        output: &Descriptor,
    ) -> Result<(), String> {
        let Some(operands) = listing_operands(args)? else {
            return self.list_exports(output);
        };
        for arg in operands {
            let bytes = arg.as_encoded_bytes();
            let boundary = bytes
                .iter()
                .position(|&byte| byte == b'=')
                .unwrap_or(bytes.len());
            let name = std::str::from_utf8(&bytes[..boundary]).unwrap_or_default();
            if !valid_name(name) {
                return Err("expected a variable name or assignment".into());
            }
            if let Some(value) = bytes.get(boundary + 1..) {
                self.assign_bytes(name, value.to_vec())?;
            }
            self.exported.insert(name.to_owned());
        }
        Ok(())
    }

    pub(super) fn unset_variables(&mut self, args: &[String]) -> Result<(), String> {
        let (flags, operands) = builtin_short_options(args, b"fv")?;
        let functions = flags.last() == Some(&b'f');
        for name in operands {
            if functions {
                if !valid_name(name) {
                    return Err("expected a function name".into());
                }
                self.functions.remove(name);
                continue;
            }
            if let Some((array, index)) =
                name.strip_suffix(']').and_then(|name| name.split_once('['))
            {
                if let Ok(index) = index.parse::<usize>() {
                    self.ensure_writable(array)?;
                    if let Some(values) = self.arrays.get_mut(array) {
                        values.remove(&index);
                    }
                    continue;
                }
            }
            if !valid_name(name) {
                return Err("expected a variable name".into());
            }
            self.unset_variable(name)?;
        }
        Ok(())
    }
}

fn listing_operands(args: &[OsString]) -> Result<Option<&[OsString]>, String> {
    let (flags, operands) = builtin_short_options(args, b"p")?;
    if flags.is_empty() {
        Ok(Some(operands))
    } else if operands.is_empty() {
        Ok(None)
    } else {
        Err("-p does not take operands".into())
    }
}

#[derive(Default)]
struct DeclarationOptions {
    global: bool,
    functions: Option<bool>,
    numeric: Option<Option<NumericAttribute>>,
    listing: bool,
    arrays: Option<bool>,
    export: Option<bool>,
    readonly: Option<bool>,
}

impl Invocation<'_> {
    pub(super) fn typeset(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), String> {
        let mut options = DeclarationOptions::default();
        let mut operands = args.iter().peekable();
        while let Some(option) =
            operands.next_if(|arg| matches!(arg.as_bytes(), [b'-' | b'+', ..] if arg.len() > 1))
        {
            if option == "--" {
                break;
            }
            let set = option.as_bytes()[0] == b'-';
            let mut flags = option.as_bytes()[1..].iter();
            while let Some(&flag) = flags.next() {
                match flag {
                    b'g' => options.global = set,
                    b'f' => options.functions = Some(set),
                    b'i' | b'E' | b'F' => {
                        if !set {
                            options.numeric = Some(None);
                            continue;
                        }
                        let tail = flags.as_slice();
                        let count = tail.iter().take_while(|byte| byte.is_ascii_digit()).count();
                        let precision = if count > 0 {
                            for _ in 0..count {
                                flags.next();
                            }
                            Some(&tail[..count])
                        } else {
                            operands
                                .next_if(|arg| {
                                    !arg.is_empty() && arg.as_bytes().iter().all(u8::is_ascii_digit)
                                })
                                .map(|arg| arg.as_bytes())
                        }
                        .map(|digits| std::str::from_utf8(digits).unwrap().parse::<usize>())
                        .transpose()
                        .map_err(|_| "invalid numeric attribute")?
                        .unwrap_or(10);
                        if precision > 1024 || (flag == b'i' && precision != 10) {
                            return Err("unsupported numeric base or precision".into());
                        }
                        options.numeric = Some(Some(match flag {
                            b'i' => NumericAttribute::Integer,
                            b'F' => NumericAttribute::Fixed(precision),
                            _ => NumericAttribute::Exponential(precision),
                        }));
                    }
                    b'p' if set => options.listing = true,
                    b'a' => options.arrays = Some(set),
                    b'x' => options.export = Some(set),
                    b'r' => options.readonly = Some(set),
                    _ => return Err(format!("unsupported option: {}", option.to_string_lossy())),
                }
            }
        }
        if options.arrays == Some(true) && matches!(options.numeric, Some(Some(_))) {
            return Err("cannot declare a numeric array".into());
        }
        if let Some(bodies) = options.functions {
            if options.arrays.is_some()
                || options.export.is_some()
                || options.readonly.is_some()
                || options.global
                || options.numeric.is_some()
            {
                return Err("unsupported function attributes".into());
            }
            let names: Vec<_> = if operands.peek().is_none() {
                let mut names: Vec<_> = self.functions.keys().map(String::as_str).collect();
                names.sort_unstable();
                names
            } else {
                operands
                    .map(|arg| arg.to_str().ok_or("invalid function name"))
                    .collect::<Result<_, _>>()?
            };
            for name in names {
                let function = self
                    .functions
                    .get(name)
                    .ok_or_else(|| format!("{name}: no such function"))?;
                if bodies {
                    output
                        .write(&format!("{name} () "))
                        .and_then(|()| output.write_bytes(&function.source))
                        .map_err(|error| error.to_string())?;
                } else {
                    output.write(name).map_err(|error| error.to_string())?;
                }
                output.write("\n").map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        if operands.peek().is_none() {
            let names: BTreeSet<_> = self
                .variables
                .keys()
                .map(String::as_str)
                .chain(self.arrays.keys().map(String::as_str))
                .chain(self.exported.iter().map(String::as_str))
                .chain(self.readonly.iter().map(String::as_str))
                .collect();
            for name in names {
                if options
                    .arrays
                    .is_none_or(|value| self.arrays.contains_key(name) == value)
                    && options
                        .export
                        .is_none_or(|value| self.exported.contains(name) == value)
                    && options
                        .readonly
                        .is_none_or(|value| self.readonly.contains(name) == value)
                    && options.numeric.is_none_or(|attribute| {
                        self.numeric_attributes.get(name).copied() == attribute
                    })
                {
                    self.write_declaration(name, options.listing, output)?;
                }
            }
            return Ok(());
        }
        for operand in operands {
            let (name, value) = match operand.as_bytes().iter().position(|&b| b == b'=') {
                Some(index) => (
                    &operand.as_bytes()[..index],
                    Some(&operand.as_bytes()[index + 1..]),
                ),
                None => (operand.as_bytes(), None),
            };
            let name = std::str::from_utf8(name)
                .ok()
                .filter(|name| valid_name(name))
                .ok_or("expected a variable name or assignment")?;
            if options.listing {
                self.write_declaration(name, true, output)?;
                continue;
            }
            let local = !options.global
                && options.export != Some(true)
                && self
                    .locals
                    .last()
                    .is_some_and(|frame| !frame.contains_key(name));
            if local {
                self.save_local(name)?;
                self.readonly.remove(name);
                self.unset_variable(name)?;
            }
            if options.readonly == Some(false) && self.readonly.contains(name) {
                return Err(format!("{name}: cannot remove readonly attribute"));
            }
            if let Some(attribute) = options.numeric {
                self.ensure_writable(name)?;
                match attribute {
                    Some(attribute) => {
                        if self.arrays.contains_key(name) {
                            return Err("cannot make an array numeric".into());
                        }
                        let old = self.numeric_attributes.insert(name.into(), attribute);
                        let input = value.map_or_else(
                            || self.raw_variable_os(name).unwrap_or_default().into_vec(),
                            <[u8]>::to_vec,
                        );
                        if let Err(error) = self.assign_bytes(name, input) {
                            if let Some(old) = old {
                                self.numeric_attributes.insert(name.into(), old);
                            } else {
                                self.numeric_attributes.remove(name);
                            }
                            return Err(error);
                        }
                    }
                    None => {
                        self.numeric_attributes.remove(name);
                    }
                }
            }
            if options.arrays == Some(true) {
                if options.export == Some(true) {
                    return Err("cannot export an indexed array".into());
                }
                if value.is_some() {
                    return Err("assign indexed arrays separately: name=(...)".into());
                }
                if !self.arrays.contains_key(name) {
                    self.assign_array(name, &[], false)?;
                }
            } else if let Some(value) = value.filter(|_| !matches!(options.numeric, Some(Some(_))))
            {
                self.ensure_writable(name)?;
                self.arrays.remove(name);
                self.assign_bytes(name, value.to_vec())?;
            } else if self.variable_os(name).is_none() && !self.arrays.contains_key(name) {
                self.assign_bytes(name, Vec::new())?;
            }
            match options.export {
                Some(true) => {
                    self.exported.insert(name.into());
                }
                Some(false) => {
                    self.exported.remove(name);
                }
                None => {}
            }
            if options.readonly == Some(true) {
                self.readonly.insert(name.into());
            }
        }
        Ok(())
    }

    fn write_declaration(
        &self,
        name: &str,
        replay: bool,
        output: &Descriptor,
    ) -> Result<(), String> {
        let mut attributes = String::new();
        let assignment = if let Some(array) = self.arrays.get(name) {
            attributes.push('a');
            let values = array
                .values()
                .map(|value| quote_scalar(value.as_bytes()))
                .collect::<Vec<_>>()
                .join(" ");
            format!("{name}=({values})")
        } else if let Some(value) = if replay {
            self.raw_variable_os(name)
        } else {
            self.variable_os(name)
        } {
            format!("{name}={}", quote_scalar(value.as_bytes()))
        } else if self.readonly.contains(name) || self.exported.contains(name) {
            name.to_owned()
        } else {
            return Err(format!("{name}: no such variable"));
        };
        if self.exported.contains(name) {
            attributes.push('x');
        }
        if self.readonly.contains(name) {
            attributes.push('r');
        }
        if let Some(attribute) = self.numeric_attributes.get(name) {
            attributes.push_str(&attribute.flag());
        }
        let listing = if replay {
            if attributes.starts_with('a') {
                // The simple assignment syntax owns array literals.
                format!("{assignment}\ntypeset -{attributes} {name}\n")
            } else if attributes.is_empty() {
                format!("typeset {assignment}\n")
            } else {
                format!("typeset -{attributes} {assignment}\n")
            }
        } else {
            format!("{assignment}\n")
        };
        output.write(&listing).map_err(|error| error.to_string())
    }
}
