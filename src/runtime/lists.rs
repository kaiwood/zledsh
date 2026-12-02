use std::ffi::OsString;

use std::io::BufRead;
use std::os::unix::ffi::OsStringExt;

use super::descriptors::Descriptors;
use super::{Invocation, LoopControl};
use crate::syntax::{self, CaseClause, Statement, Word};

impl<'a> Invocation<'a> {
    pub fn run(&mut self, script: &[Statement], input: &mut impl BufRead) {
        self.run_with_descriptors(script, input, &self.descriptors.persistent().clone());
        self.clear_suspension();
    }

    pub(super) fn clear_suspension(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(jobs) = &mut self.foreground {
            jobs.suspended_foreground = false;
        }
    }

    pub(super) fn run_with_descriptors(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        if !crate::stack::available() {
            self.report(&descriptors[2], crate::stack::EXHAUSTED);
            self.status = 2;
            self.exited = true;
            return;
        }
        self.with_expansion_descriptors(descriptors.clone(), |shell| {
            shell.run_list(script, input, descriptors);
        });
    }

    pub(super) fn run_list(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let versions = self.descriptors.versions();
        for statement in script {
            if self.interrupted() {
                break;
            }
            let base = descriptors;
            let current = self.descriptors.resolve(base, versions);
            self.dispatch_traps(input, &current);
            if self.interrupted() {
                break;
            }
            let descriptors = &current;
            let statement = if let Statement::Located(line, inner) = statement {
                self.set_lineno(*line);
                inner.as_ref()
            } else {
                statement
            };
            match statement {
                Statement::Located(..) => unreachable!("command location already unwrapped"),
                Statement::Pipeline(pipeline) => {
                    self.run_pipeline_with_descriptors(pipeline, input, descriptors);
                    self.dispatch_traps(input, &self.descriptors.resolve(base, versions));
                    self.check_errexit();
                }
                Statement::Conditional(condition) => {
                    self.status = match self.evaluate_condition(condition) {
                        Ok(matched) => u8::from(!matched),
                        Err(error) => {
                            self.report(&descriptors[2], &format!("[[: {error}"));
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Arithmetic(expression) => {
                    self.status = match self.evaluate_arithmetic(expression, &mut None) {
                        Ok(value) => u8::from(value == 0),
                        Err(error) => {
                            self.report(&descriptors[2], &format!("arithmetic command: {error}"));
                            if self.exited { 2 } else { 1 }
                        }
                    };
                    self.check_errexit();
                }
                Statement::Group(body) => self.run_with_descriptors(body, input, descriptors),
                Statement::Redirected { command, redirects } => {
                    let mut local = descriptors.clone();
                    if let Err(error) = self.redirect(redirects, &mut local, &mut None) {
                        self.report(&local[2], &error);
                        self.status = if self.exited { 2 } else { 1 };
                        self.check_errexit();
                    } else {
                        self.run_with_descriptors(
                            std::slice::from_ref(command.as_ref()),
                            input,
                            &local,
                        );
                    }
                }
                Statement::Subshell(body) => {
                    self.status = match self
                        .subshell_stage(body, descriptors)
                        .and_then(|stage| self.start_stages(vec![stage], false))
                    {
                        Ok(status) => status,
                        Err(error) => {
                            self.report(&descriptors[2], &format!("subshell: {error}"));
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Negated(inner) => {
                    self.run_tested_list(std::slice::from_ref(inner.as_ref()), input, descriptors);
                    if !self.interrupted() {
                        self.status = u8::from(self.status == 0);
                    }
                }
                Statement::Timed(inner) => self.run_timed(inner, input, descriptors),
                Statement::Async(inner, label) => {
                    self.status = match self.start_async(inner, label, descriptors) {
                        Ok(status) => status,
                        Err(error) => {
                            self.report(&descriptors[2], &format!("background list: {error}"));
                            1
                        }
                    };
                }
                Statement::AndOr { first, rest } => {
                    self.run_tested_list(std::slice::from_ref(first.as_ref()), input, descriptors);
                    for (index, (on_success, statement)) in rest.iter().enumerate() {
                        if self.interrupted() || self.agent_command_cancelled() {
                            break;
                        }
                        if (self.status == 0) == *on_success {
                            let current = self.descriptors.resolve(base, versions);
                            let descriptors = &current;
                            let command = std::slice::from_ref(statement);
                            if index + 1 == rest.len() {
                                self.run_with_descriptors(command, input, descriptors);
                            } else {
                                self.run_tested_list(command, input, descriptors);
                            }
                        }
                    }
                }
                Statement::Array {
                    name,
                    words,
                    local,
                    declaration,
                    associative,
                } => {
                    let local = *local || (*declaration && !self.locals.is_empty());
                    let result = if *associative
                        || (!*declaration && self.associative_arrays.contains_key(name))
                    {
                        self.assign_associative_array(name, words, local)
                    } else {
                        self.assign_array(name, words, local)
                    };
                    self.status = match result {
                        Ok(status) => {
                            if *declaration {
                                0
                            } else {
                                status
                            }
                        }
                        Err(error) => {
                            self.report(&descriptors[2], &error);
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Function { name, definition } => {
                    self.functions.insert(name.clone(), definition.clone());
                    self.status = 0;
                }
                Statement::For { name, words, body } => {
                    let items = match words {
                        Some(words) => match self.expand_words(words, &mut None) {
                            Ok(items) => items.into_iter().map(OsString::into_vec).collect(),
                            Err(error) => {
                                self.report(&descriptors[2], &error);
                                self.status = 2;
                                self.check_errexit();
                                continue;
                            }
                        },
                        None => self.args.clone(),
                    };
                    if items.is_empty() {
                        self.status = 0;
                        continue;
                    }
                    self.loop_depth += 1;
                    for item in items {
                        if let Err(error) = self.assign_bytes(name, item) {
                            let error = self.parameter_error(error);
                            self.report(&descriptors[2], &error);
                            self.status = 2;
                            self.check_errexit();
                            break;
                        }
                        self.run_with_descriptors(
                            body,
                            input,
                            &self.descriptors.resolve(base, versions),
                        );
                        if !self.next_iteration() {
                            break;
                        }
                    }
                    self.loop_depth -= 1;
                }
                Statement::While {
                    until,
                    condition,
                    body,
                } => {
                    let mut last = 0;
                    self.loop_depth += 1;
                    loop {
                        self.run_tested_list(
                            condition,
                            input,
                            &self.descriptors.resolve(base, versions),
                        );
                        if self.interrupted() {
                            last = self.status;
                            if self.next_iteration() {
                                continue;
                            }
                            break;
                        }
                        if (self.status != 0) != *until {
                            break;
                        }
                        self.run_with_descriptors(
                            body,
                            input,
                            &self.descriptors.resolve(base, versions),
                        );
                        last = self.status;
                        if !self.next_iteration() {
                            break;
                        }
                    }
                    self.loop_depth -= 1;
                    self.status = last;
                }
                Statement::Case { word, clauses } => match self.select_case(word, clauses) {
                    Ok(Some(index)) => {
                        let mut ran_body = false;
                        for clause in &clauses[index..] {
                            if !clause.body.is_empty() {
                                self.run_with_descriptors(
                                    &clause.body,
                                    input,
                                    &self.descriptors.resolve(base, versions),
                                );
                                ran_body = true;
                            }
                            if !clause.fallthrough || self.interrupted() {
                                break;
                            }
                        }
                        if !ran_body {
                            self.status = 0;
                        }
                    }
                    Ok(_) => self.status = 0,
                    Err(error) => {
                        self.report(&descriptors[2], &error);
                        self.status = 2;
                        self.check_errexit();
                    }
                },
                Statement::If {
                    branches,
                    otherwise,
                } => {
                    let mut selected = otherwise;
                    for (condition, body) in branches {
                        self.run_tested_list(
                            condition,
                            input,
                            &self.descriptors.resolve(base, versions),
                        );
                        if self.interrupted() {
                            return;
                        }
                        if self.status == 0 {
                            selected = body;
                            break;
                        }
                    }
                    if selected.is_empty() {
                        self.status = 0;
                    } else {
                        self.run_with_descriptors(
                            selected,
                            input,
                            &self.descriptors.resolve(base, versions),
                        );
                    }
                }
            }
            if self.agent_command_cancelled() {
                break;
            }
        }
    }

    fn agent_command_cancelled(&self) -> bool {
        self.agent_command() && self.status == 128 + libc::SIGINT as u8
    }

    fn run_tested_list(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let previous = std::mem::replace(&mut self.ignore_errexit, true);
        self.run_with_descriptors(script, input, descriptors);
        self.ignore_errexit = previous;
    }

    fn check_errexit(&mut self) {
        if self.options.errexit && !self.ignore_errexit && self.status != 0 {
            self.exited = true;
        }
    }

    fn evaluate_condition(&mut self, condition: &syntax::Condition) -> Result<bool, String> {
        use syntax::Condition;
        let value =
            |shell: &mut Self, word| shell.expand(word, &mut None).map(|fields| fields.join(" "));
        match condition {
            Condition::Not(inner) => Ok(!self.evaluate_condition(inner)?),
            Condition::All(terms) => {
                for term in terms {
                    if !self.evaluate_condition(term)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Any(terms) => {
                for term in terms {
                    if self.evaluate_condition(term)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Condition::Value(word) => Ok(!value(self, word)?.is_empty()),
            Condition::Unary(operator, word) => {
                let text = value(self, word)?;
                if operator == "-v" {
                    Ok(self.variable_os(&text).is_some())
                } else {
                    Ok(crate::condition::unary(operator, &text))
                }
            }
            Condition::Binary(left, operator, right) => {
                let left = value(self, left)?;
                match operator.as_str() {
                    "=" | "==" | "!=" => {
                        let pattern = self.expand_pattern(right, &mut None)?;
                        let matched =
                            self.with_matching_locale(|| pattern.matches(left.as_bytes()));
                        Ok(matched != (operator == "!="))
                    }
                    "=~" => {
                        let regex = self.expand_regex(right)?;
                        crate::condition::regex(&left, &regex)
                    }
                    "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge" => {
                        let right = value(self, right)?;
                        let a = self.evaluate_arithmetic_text(&left)?;
                        let b = self.evaluate_arithmetic_text(&right)?;
                        Ok(match operator.as_str() {
                            "-eq" => a == b,
                            "-ne" => a != b,
                            "-lt" => a < b,
                            "-le" => a <= b,
                            "-gt" => a > b,
                            _ => a >= b,
                        })
                    }
                    _ => Ok(crate::condition::binary(
                        operator,
                        &left,
                        &value(self, right)?,
                    )),
                }
            }
        }
    }

    fn select_case(
        &mut self,
        word: &Word,
        clauses: &[CaseClause],
    ) -> Result<Option<usize>, String> {
        let word = self.expand_bytes(word, &mut None)?.join(&b' ');
        for (index, clause) in clauses.iter().enumerate() {
            for pattern in &clause.patterns {
                let pattern = self.expand_pattern(pattern, &mut None)?;
                if self.with_matching_locale(|| pattern.matches(&word)) {
                    return Ok(Some(index));
                }
            }
        }
        Ok(None)
    }

    fn foreground_suspended(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.foreground
                .as_ref()
                .is_some_and(|jobs| jobs.suspended_foreground)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            false
        }
    }

    fn interrupted(&self) -> bool {
        self.parse_only()
            || self.exited
            || self.returned
            || self.loop_control.is_some()
            || self.foreground_suspended()
    }

    fn next_iteration(&mut self) -> bool {
        if self.parse_only() || self.exited || self.returned || self.foreground_suspended() {
            return false;
        }
        match self.loop_control.take() {
            None | Some(LoopControl::Continue(1)) => true,
            Some(LoopControl::Break(1)) => false,
            Some(LoopControl::Break(levels)) => {
                self.loop_control = Some(LoopControl::Break(levels - 1));
                false
            }
            Some(LoopControl::Continue(levels)) => {
                self.loop_control = Some(LoopControl::Continue(levels - 1));
                false
            }
        }
    }
}
