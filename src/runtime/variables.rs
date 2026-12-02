use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::Rc;

use super::descriptors::Descriptor;
use super::{Invocation, builtin_short_options, quote_scalar, text_operands, valid_name};
use crate::{diagnostics::ParameterMessage, syntax::Word};

// A slice can outlive an assignment made by its own offset or length expression.
// Share immutable values so taking that snapshot does not copy the whole string.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(super) struct Scalar {
    pub(super) bytes: Vec<u8>,
    #[serde(skip)]
    ascii: OnceCell<bool>,
}

impl Scalar {
    pub(super) fn shared(bytes: Vec<u8>) -> Rc<Self> {
        Rc::new(Self {
            bytes,
            ascii: OnceCell::new(),
        })
    }

    pub(super) fn is_ascii(&self) -> bool {
        *self.ascii.get_or_init(|| self.bytes.is_ascii())
    }
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum NumericAttribute {
    Integer(u32),
    Fixed(usize),
    Exponential(usize),
}

impl NumericAttribute {
    fn flag(self) -> String {
        match self {
            Self::Integer(10) => "i".into(),
            Self::Integer(base) => format!("i{base}"),
            Self::Fixed(10) => "F".into(),
            Self::Exponential(10) => "E".into(),
            Self::Fixed(n) => format!("F{n}"),
            Self::Exponential(n) => format!("E{n}"),
        }
    }

    fn format(self, number: crate::arithmetic::Number) -> String {
        match self {
            Self::Integer(base) => {
                let integer = number.integer().unwrap_or_else(|_| number.float() as i64);
                if base == 10 {
                    return integer.to_string();
                }
                let (mut value, mut digits) = (integer.unsigned_abs(), Vec::new());
                loop {
                    digits.push(
                        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(value % u64::from(base)) as usize],
                    );
                    value /= u64::from(base);
                    if value == 0 {
                        break;
                    }
                }
                let sign = if integer < 0 { "-" } else { "" };
                format!(
                    "{sign}{base}#{}",
                    digits.into_iter().rev().map(char::from).collect::<String>()
                )
            }
            Self::Fixed(precision) => format!("{:.*}", precision, number.float()),
            Self::Exponential(precision) => {
                let text = format!("{:.*e}", precision.saturating_sub(1), number.float());
                if let Some((mantissa, exponent)) = text.split_once('e') {
                    if let Ok(exponent) = exponent.parse::<i32>() {
                        return format!("{mantissa}e{exponent:+03}");
                    }
                }
                text
            }
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct TiedParameter {
    array: String,
    separator: char,
}

pub(super) struct SavedVariable {
    value: Option<Rc<Scalar>>,
    numeric: Option<NumericAttribute>,
    tie: Option<TiedParameter>,
    array: Option<BTreeMap<usize, String>>,
    associative: Option<BTreeMap<String, String>>,
    exported: bool,
    readonly: bool,
    getopts_offset: Option<usize>,
    unset: bool,
}

impl<'a> Invocation<'a> {
    pub(super) fn set_lineno(&mut self, line: usize) {
        if line != 0 && !self.lineno_disabled {
            self.variables.insert(
                "LINENO".into(),
                Scalar::shared(line.to_string().into_bytes()),
            );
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
            if let Some(tie) = saved.tie {
                self.tied_parameters.insert(name.clone(), tie);
            } else {
                self.tied_parameters.remove(&name);
            }
            if let Some(array) = saved.array {
                self.arrays.insert(name.clone(), array);
            } else {
                self.arrays.remove(&name);
            }
            if let Some(array) = saved.associative {
                self.associative_arrays.insert(name.clone(), array);
            } else {
                self.associative_arrays.remove(&name);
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
        self.assign_indexed_values(name, values.into_iter().enumerate().collect())?;
        Ok(status.unwrap_or(0))
    }

    pub(super) fn tied_names(&self, name: &str) -> Option<(&str, &TiedParameter)> {
        self.tied_parameters
            .get_key_value(name)
            .or_else(|| {
                self.tied_parameters
                    .iter()
                    .find(|(_, tie)| tie.array == name)
            })
            .map(|(name, tie)| (name.as_str(), tie))
    }

    pub(super) fn tied_partner(&self, name: &str) -> Option<&str> {
        self.tied_names(name).map(|(scalar, tie)| {
            if scalar == name {
                tie.array.as_str()
            } else {
                scalar
            }
        })
    }

    pub(super) fn assign_indexed_values(
        &mut self,
        name: &str,
        values: BTreeMap<usize, String>,
    ) -> Result<(), String> {
        self.ensure_writable(name)?;
        if let Some((scalar, tie)) = self.tied_names(name) {
            if scalar == name {
                return Err("a tied scalar cannot become an array".into());
            }
            let scalar = scalar.to_owned();
            self.ensure_writable(&scalar)?;
            let value = values
                .values()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(&tie.separator.to_string());
            self.store_scalar(&scalar, value.into_bytes());
        }
        self.hide_scalar(name);
        self.associative_arrays.remove(name);
        self.numeric_attributes.remove(name);
        self.arrays.insert(name.into(), values);
        Ok(())
    }

    pub(super) fn assign_associative_array(
        &mut self,
        name: &str,
        words: &[Word],
        local: bool,
    ) -> Result<u8, String> {
        if self.tied_names(name).is_some() {
            return Err("a tied parameter cannot become associative".into());
        }
        self.ensure_writable(name)?;
        let mut status = None;
        let values = text_operands(&self.expand_words(words, &mut status)?)?;
        if values.len() % 2 != 0 {
            return Err("associative arrays need alternating keys and values".into());
        }
        if values.iter().step_by(2).any(String::is_empty) {
            return Err("empty associative key".into());
        }
        if local {
            self.save_local(name)?;
        }
        self.hide_scalar(name);
        self.arrays.remove(name);
        self.numeric_attributes.remove(name);
        self.associative_arrays.insert(name.into(), {
            let mut values = values.into_iter();
            std::iter::from_fn(|| Some((values.next()?, values.next()?))).collect()
        });
        Ok(status.unwrap_or(0))
    }

    fn save_local(&mut self, name: &str) -> Result<(), String> {
        if self.tied_names(name).is_some() {
            return Err("cannot localize a tied parameter".into());
        }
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
            tie: self.tied_parameters.get(name).cloned(),
            array: self.arrays.get(name).cloned(),
            associative: self.associative_arrays.get(name).cloned(),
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
            if let Err(error) = self.save_local(name) {
                self.report(output, &format!("local: {error}"));
                return 2;
            }
            self.arrays.remove(name);
            self.associative_arrays.remove(name);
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
            variables.extend(
                self.variables
                    .iter()
                    .map(|(name, value)| (name.clone(), value.bytes.clone())),
            );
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
                    OsString::from_vec(self.format_variable(name, &value.bytes)),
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

    pub(super) fn assign_printf_count(&mut self, name: &str, count: usize) -> Result<(), String> {
        self.ensure_writable(name)?;
        if self.tied_names(name).is_some() {
            return Err("cannot make a tied parameter numeric".into());
        }
        self.arrays.remove(name);
        self.associative_arrays.remove(name);
        self.numeric_attributes
            .insert(name.into(), NumericAttribute::Integer(10));
        self.note_scalar_assignment_or_unset(name);
        self.variables
            .insert(name.into(), Scalar::shared(count.to_string().into_bytes()));
        if self.options.allexport {
            self.exported.insert(name.into());
        }
        Ok(())
    }

    pub(super) fn assign_value(&mut self, name: &str, value: String) -> Result<(), String> {
        self.assign_bytes(name, value.into_bytes())
    }

    pub(super) fn assign_bytes(&mut self, name: &str, value: Vec<u8>) -> Result<(), String> {
        self.ensure_writable(name)?;
        if let Some((scalar, tie)) = self.tied_names(name) {
            let text = std::str::from_utf8(&value).map_err(|_| "tied parameters require text")?;
            if scalar != name {
                return self.assign_indexed_values(name, [(0, text.to_owned())].into());
            }
            let array = tie.array.clone();
            self.ensure_writable(&array)?;
            let values = text
                .split(tie.separator)
                .map(str::to_owned)
                .enumerate()
                .collect();
            self.arrays.insert(array, values);
            self.store_scalar(name, value);
            return Ok(());
        }
        let value = if let Some(attribute) = self.numeric_attributes.get(name).copied() {
            let value =
                std::str::from_utf8(&value).map_err(|_| "numeric assignment is not text")?;
            let number = if value.trim().is_empty() {
                crate::arithmetic::Number::Integer(0)
            } else {
                self.evaluate_arithmetic_mode(value, true)?
            };
            match attribute {
                NumericAttribute::Integer(_) => NumericAttribute::Integer(10).format(number),
                _ => crate::arithmetic::Number::Float(number.float()).to_string(),
            }
            .into_bytes()
        } else {
            value
        };
        self.store_scalar(name, value);
        Ok(())
    }

    fn store_scalar(&mut self, name: &str, value: Vec<u8>) {
        self.note_scalar_assignment_or_unset(name);
        self.variables.insert(name.into(), Scalar::shared(value));
        if self.options.allexport {
            self.exported.insert(name.into());
        }
    }

    fn unset_variable(&mut self, name: &str) -> Result<(), String> {
        self.ensure_writable(name)?;
        if let Some((scalar, tie)) = self.tied_names(name) {
            let (scalar, array) = (scalar.to_owned(), tie.array.clone());
            self.ensure_writable(&scalar)?;
            self.ensure_writable(&array)?;
            self.tied_parameters.remove(&scalar);
            self.unset_variable(&scalar)?;
            return self.unset_variable(&array);
        }
        self.note_scalar_assignment_or_unset(name);
        self.arrays.remove(name);
        self.associative_arrays.remove(name);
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
        if let Some(attribute @ NumericAttribute::Integer(base)) = self.numeric_attributes.get(name)
        {
            if *base != 10 {
                if let Some(number) = std::str::from_utf8(value)
                    .ok()
                    .and_then(|text| text.parse::<i64>().ok())
                {
                    return attribute
                        .format(crate::arithmetic::Number::Integer(number))
                        .into_bytes();
                }
            }
        }
        if let Some(attribute @ (NumericAttribute::Fixed(_) | NumericAttribute::Exponential(_))) =
            self.numeric_attributes.get(name)
        {
            if let Some(number) = std::str::from_utf8(value)
                .ok()
                .and_then(|text| text.parse::<f64>().ok())
            {
                return attribute
                    .format(crate::arithmetic::Number::Float(number))
                    .into_bytes();
            }
        }
        value.to_vec()
    }

    pub(crate) fn variable_os(&self, name: &str) -> Option<OsString> {
        if let Some(value) = self.variables.get(name) {
            return Some(OsString::from_vec(self.format_variable(name, &value.bytes)));
        }
        self.raw_variable_os(name)
    }

    pub(super) fn raw_variable_os(&self, name: &str) -> Option<OsString> {
        self.variables
            .get(name)
            .map(|value| OsString::from_vec(value.bytes.clone()))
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
                if self.associative_arrays.contains_key(array) {
                    self.ensure_writable(array)?;
                    self.associative_arrays
                        .get_mut(array)
                        .unwrap()
                        .remove(index);
                    continue;
                }
                if let Ok(index) = index.parse::<usize>() {
                    self.ensure_writable(array)?;
                    if let Some(mut values) = self.arrays.get(array).cloned() {
                        values.remove(&index);
                        self.assign_indexed_values(array, values)?;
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
    function_trace: Option<Option<bool>>,
    autoload: bool,
    numeric: Option<Option<NumericAttribute>>,
    listing: bool,
    arrays: Option<bool>,
    associative: bool,
    tied: Option<bool>,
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
                    b't' => options.function_trace = Some(set.then_some(true)),
                    b'T' => options.tied = Some(set),
                    b'u' if set => options.autoload = true,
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
                        if precision > 1024 || (flag == b'i' && !(2..=36).contains(&precision)) {
                            return Err("unsupported numeric base or precision".into());
                        }
                        options.numeric = Some(Some(match flag {
                            b'i' => NumericAttribute::Integer(precision as u32),
                            b'F' => NumericAttribute::Fixed(precision),
                            _ => NumericAttribute::Exponential(precision),
                        }));
                    }
                    b'p' if set => options.listing = true,
                    b'a' => options.arrays = Some(set),
                    b'A' if set => options.associative = true,
                    b'x' => options.export = Some(set),
                    b'r' => options.readonly = Some(set),
                    _ => return Err(format!("unsupported option: {}", option.to_string_lossy())),
                }
            }
        }
        if (options.arrays == Some(true) || options.associative)
            && matches!(options.numeric, Some(Some(_)))
        {
            return Err("cannot declare a numeric array".into());
        }
        if options.functions.is_some() {
            if let Some(set) = options.tied.take() {
                options.function_trace = Some(set.then_some(false));
            }
        }
        if options.tied == Some(false) {
            return Err("unset either tied parameter to remove the tie".into());
        }
        if options.tied == Some(true) {
            if options.functions.is_some()
                || options.arrays.is_some()
                || options.associative
                || options.readonly.is_some()
                || options.numeric.is_some()
                || options.function_trace.is_some()
                || options.autoload
            {
                return Err("incompatible tied parameter attributes".into());
            }
            let names: Vec<_> = operands.collect();
            if names.is_empty() {
                let mut names: Vec<_> = self.tied_parameters.keys().collect();
                names.sort_unstable();
                for name in names {
                    self.write_tie(name, output)?;
                }
                return Ok(());
            }
            if options.listing {
                for name in names {
                    let (scalar, _) = name
                        .to_str()
                        .and_then(|name| self.tied_names(name))
                        .ok_or("not a tied parameter")?;
                    self.write_tie(scalar, output)?;
                }
                return Ok(());
            }
            if !self.locals.is_empty() && !options.global {
                return Err("local ties are not supported; use -gT".into());
            }
            return self.declare_tie(&names, options.export == Some(true));
        }
        let function_attributes = options.function_trace.is_some() || options.autoload;
        if function_attributes && options.functions.is_none() {
            return Err("function attributes require -f".into());
        }
        if let Some(bodies) = options.functions {
            if options.arrays.is_some()
                || options.associative
                || options.export.is_some()
                || options.readonly.is_some()
                || options.global
                || options.numeric.is_some()
            {
                return Err("unsupported function attributes".into());
            }
            if function_attributes && !options.listing {
                if operands.peek().is_none() {
                    return Err("expected a function name".into());
                }
                for name in operands {
                    let name = name
                        .to_str()
                        .filter(|name| valid_name(name))
                        .ok_or("invalid function name")?;
                    if options.autoload {
                        self.functions.entry(name.into()).or_insert_with(|| {
                            crate::syntax::FunctionDefinition {
                                body: Vec::new(),
                                source: format!("{{ typeset -fu {name}; }}").into_bytes(),
                                trace: None,
                                autoload: true,
                            }
                        });
                    }
                    let function = self
                        .functions
                        .get_mut(name)
                        .ok_or_else(|| format!("{name}: no such function"))?;
                    if let Some(trace) = options.function_trace {
                        function.trace = trace;
                    }
                }
                return Ok(());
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
                if bodies && function.autoload {
                    output
                        .write(&format!("typeset -fu {name}"))
                        .map_err(|error| error.to_string())?;
                } else if bodies {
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
                .chain(self.associative_arrays.keys().map(String::as_str))
                .chain(self.exported.iter().map(String::as_str))
                .chain(self.readonly.iter().map(String::as_str))
                .collect();
            for name in names {
                if options.listing
                    && self
                        .tied_names(name)
                        .is_some_and(|(scalar, _)| scalar != name)
                {
                    continue;
                }
                if (!options.associative || self.associative_arrays.contains_key(name))
                    && options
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
                if self.tied_names(name).is_some() {
                    return Err("cannot make a tied parameter numeric".into());
                }
                match attribute {
                    Some(attribute) => {
                        if self.arrays.contains_key(name)
                            || self.associative_arrays.contains_key(name)
                        {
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
            if options.associative {
                if options.export == Some(true) || options.arrays == Some(true) || value.is_some() {
                    return Err(
                        "use typeset -A name=(key value ...) to initialize an associative array"
                            .into(),
                    );
                }
                if !self.associative_arrays.contains_key(name) {
                    self.assign_associative_array(name, &[], false)?;
                }
            } else if options.arrays == Some(true) {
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
                self.associative_arrays.remove(name);
                self.assign_bytes(name, value.to_vec())?;
            } else if self.variable_os(name).is_none()
                && !self.arrays.contains_key(name)
                && !self.associative_arrays.contains_key(name)
            {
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

    fn declare_tie(&mut self, args: &[&OsString], exported: bool) -> Result<(), String> {
        let [scalar, array, extra @ ..] = args else {
            return Err("-T requires a scalar and an array name".into());
        };
        if extra.len() > 1 {
            return Err("too many -T operands".into());
        }
        let scalar = scalar.to_str().ok_or("invalid tied scalar")?;
        let (scalar, value) = scalar
            .split_once('=')
            .map_or((scalar, None), |(name, value)| (name, Some(value)));
        let array = array
            .to_str()
            .filter(|name| valid_name(name))
            .ok_or("invalid tied array")?;
        if !valid_name(scalar)
            || scalar == array
            || self.arrays.contains_key(scalar)
            || self.associative_arrays.contains_key(scalar)
            || self.associative_arrays.contains_key(array)
            || self.numeric_attributes.contains_key(scalar)
            || self.numeric_attributes.contains_key(array)
        {
            return Err("invalid tied parameters".into());
        }
        self.ensure_writable(scalar)?;
        self.ensure_writable(array)?;
        if self.tied_names(scalar).is_some() || self.tied_names(array).is_some() {
            return Err("parameter is already tied".into());
        }
        let separator = if let Some(arg) = extra.first() {
            let mut chars = arg.to_str().ok_or("invalid separator")?.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => ch,
                _ => return Err("separator must be one character".into()),
            }
        } else {
            ':'
        };
        let existing = if value.is_none() {
            self.raw_variable_os(scalar)
        } else {
            None
        };
        if existing
            .as_ref()
            .is_some_and(|value| value.to_str().is_none())
        {
            return Err("tied parameters require text".into());
        }
        let previous_array = self.arrays.get(array).cloned().unwrap_or_default();
        self.tied_parameters.insert(
            scalar.into(),
            TiedParameter {
                array: array.into(),
                separator,
            },
        );
        if let Some(value) = value
            .map(str::as_bytes)
            .or_else(|| existing.as_ref().map(|value| value.as_bytes()))
        {
            self.assign_bytes(scalar, value.to_vec())?;
            self.hide_scalar(array);
        } else {
            self.assign_indexed_values(array, previous_array)?;
        }
        self.exported.remove(array);
        if exported {
            self.exported.insert(scalar.into());
        }
        Ok(())
    }

    fn write_tie(&self, scalar: &str, output: &Descriptor) -> Result<(), String> {
        let tie = &self.tied_parameters[scalar];
        let value = self.raw_variable_os(scalar).unwrap_or_default();
        let flag = if self.exported.contains(scalar) {
            "xT"
        } else {
            "T"
        };
        output
            .write(&format!(
                "typeset -{flag} {scalar}={} {} {}\n",
                quote_scalar(value.as_bytes()),
                tie.array,
                quote_scalar(tie.separator.to_string().as_bytes())
            ))
            .map_err(|error| error.to_string())
    }

    fn write_declaration(
        &self,
        name: &str,
        replay: bool,
        output: &Descriptor,
    ) -> Result<(), String> {
        if replay {
            if let Some((scalar, _)) = self.tied_names(name) {
                return self.write_tie(scalar, output);
            }
        }
        let mut attributes = String::new();
        let assignment = if let Some(array) = self.associative_arrays.get(name) {
            attributes.push('A');
            let values = array
                .iter()
                .flat_map(|(key, value)| {
                    [quote_scalar(key.as_bytes()), quote_scalar(value.as_bytes())]
                })
                .collect::<Vec<_>>()
                .join(" ");
            format!("{name}=({values})")
        } else if let Some(array) = self.arrays.get(name) {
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
            if attributes.starts_with('A') && attributes.len() > 1 {
                format!("typeset -A {assignment}\ntypeset -{attributes} {name}\n")
            } else if attributes.starts_with('a') {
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
