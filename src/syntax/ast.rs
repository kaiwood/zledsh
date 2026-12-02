use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Command {
    pub line: usize,
    pub words: Vec<Word>,
    pub background: bool,
    pub job_label: Vec<u8>,
    pub redirects: Vec<Redirect>,
    #[serde(with = "crate::stack")]
    pub compound: Option<Box<Statement>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Redirect {
    File {
        fd: usize,
        target: Word,
        kind: RedirectKind,
    },
    Here {
        fd: usize,
        document: HereDocument,
    },
    HereString {
        fd: usize,
        word: Word,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct HereDocument {
    pub text: Rc<RefCell<String>>,
    pub expand: bool,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) enum RedirectKind {
    Read,
    ReadWrite,
    Write,
    ForceWrite,
    Append,
    DuplicateInput,
    DuplicateOutput,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Word {
    #[serde(with = "crate::stack")]
    pub parts: Vec<WordPart>,
    pub assignment: bool,
    pub bare: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct WordPart {
    pub kind: Part,
    pub quoted: bool,
}

impl Word {
    pub(crate) fn literal(text: String) -> Self {
        let mut word = Self::default();
        word.push(Part::Verbatim(text), true);
        word
    }

    pub(super) fn push(&mut self, kind: Part, quoted: bool) {
        self.parts.push(WordPart { kind, quoted });
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Part {
    Literal(String),
    Verbatim(String),
    DollarQuoted(String),
    Tilde {
        login: String,
        assignment_only: bool,
        followed_by_slash: bool,
    },
    Name,
    UnbracedPid,
    Status,
    LastBackground,
    Positional {
        star: bool,
    },
    Array {
        name: String,
        index: ArrayIndex,
    },
    Substitution {
        source: String,
        file_candidate: bool,
    },
    Arithmetic(Word),
    Substring(Substring),
    Length(String),
    Trim {
        name: String,
        pattern: Word,
        prefix: bool,
        longest: bool,
    },
    Variable {
        name: String,
        default: Option<Word>,
        if_empty: bool,
        operator: ParameterOperator,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum ParameterOperator {
    Default,
    Alternate,
    Assign,
    Error,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Substring {
    pub target: SubstringTarget,
    pub offset: Word,
    pub length: Option<Word>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum SubstringTarget {
    Scalar(String),
    Positional { star: bool },
    Array { name: String, index: ArrayIndex },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum ArrayIndex {
    All { star: bool },
    Number(usize),
    Variable(String),
}

pub(crate) type Script = Vec<Statement>;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct FunctionDefinition {
    #[serde(with = "crate::stack")]
    pub body: Script,
    pub source: Vec<u8>,
    pub trace: Option<bool>,
    pub autoload: bool,
}

pub(crate) fn file_substitution_target(script: &[Statement]) -> Option<(&Word, usize)> {
    let [Statement::Pipeline(stages)] = script else {
        return None;
    };
    let [command] = stages.as_slice() else {
        return None;
    };
    if command.background || command.compound.is_some() || !command.words.is_empty() {
        return None;
    }
    match command.redirects.as_slice() {
        [
            Redirect::File {
                fd: 0,
                target,
                kind: RedirectKind::Read,
            },
        ] => Some((target, command.line)),
        _ => None,
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Statement {
    Located(usize, #[serde(with = "crate::stack")] Box<Statement>),
    Group(#[serde(with = "crate::stack")] Script),
    Arithmetic(Word),
    Conditional(Box<Condition>),
    Redirected {
        #[serde(with = "crate::stack")]
        command: Box<Statement>,
        redirects: Vec<Redirect>,
    },
    Subshell(#[serde(with = "crate::stack")] Script),
    Pipeline(Vec<Command>),
    Array {
        name: String,
        words: Vec<Word>,
        local: bool,
        declaration: bool,
        associative: bool,
    },
    Function {
        name: String,
        definition: FunctionDefinition,
    },
    Negated(#[serde(with = "crate::stack")] Box<Statement>),
    Timed(#[serde(with = "crate::stack")] Box<Statement>),
    Async(#[serde(with = "crate::stack")] Box<Statement>, Vec<u8>),
    AndOr {
        #[serde(with = "crate::stack")]
        first: Box<Statement>,
        #[serde(with = "crate::stack")]
        rest: Vec<(bool, Statement)>,
    },
    For {
        name: String,
        words: Option<Vec<Word>>,
        #[serde(with = "crate::stack")]
        body: Script,
    },
    While {
        until: bool,
        #[serde(with = "crate::stack")]
        condition: Script,
        #[serde(with = "crate::stack")]
        body: Script,
    },
    Case {
        word: Word,
        clauses: Vec<CaseClause>,
    },
    If {
        #[serde(with = "crate::stack")]
        branches: Vec<(Script, Script)>,
        #[serde(with = "crate::stack")]
        otherwise: Script,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Condition {
    Value(Word),
    Unary(String, Word),
    Binary(Word, String, Word),
    Not(#[serde(with = "crate::stack")] Box<Condition>),
    All(#[serde(with = "crate::stack")] Vec<Condition>),
    Any(#[serde(with = "crate::stack")] Vec<Condition>),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CaseClause {
    pub patterns: Vec<Word>,
    #[serde(with = "crate::stack")]
    pub body: Script,
    pub fallthrough: bool,
}
