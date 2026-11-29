use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Command {
    pub line: usize,
    pub words: Vec<Word>,
    pub background: bool,
    pub job_label: String,
    pub redirects: Vec<Redirect>,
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
    Status,
    LastBackground,
    Positional {
        star: bool,
    },
    Array {
        name: String,
        index: ArrayIndex,
    },
    Substitution(String),
    Arithmetic(Word),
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
pub(crate) enum ArrayIndex {
    All,
    Number(usize),
    Variable(String),
}

pub(crate) type Script = Vec<Statement>;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Statement {
    Located(usize, Box<Statement>),
    Group(Script),
    Arithmetic(Word),
    Conditional(Box<Condition>),
    Redirected {
        command: Box<Statement>,
        redirects: Vec<Redirect>,
    },
    Subshell(Script),
    Pipeline(Vec<Command>),
    Array {
        name: String,
        words: Vec<Word>,
        local: bool,
    },
    Function {
        name: String,
        body: Script,
    },
    Negated(Box<Statement>),
    Async(Box<Statement>, String),
    AndOr {
        first: Box<Statement>,
        rest: Vec<(bool, Statement)>,
    },
    For {
        name: String,
        words: Option<Vec<Word>>,
        body: Script,
    },
    While {
        until: bool,
        condition: Script,
        body: Script,
    },
    Case {
        word: Word,
        clauses: Vec<CaseClause>,
    },
    If {
        branches: Vec<(Script, Script)>,
        otherwise: Script,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Condition {
    Value(Word),
    Unary(String, Word),
    Binary(Word, String, Word),
    Not(Box<Condition>),
    All(Vec<Condition>),
    Any(Vec<Condition>),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CaseClause {
    pub patterns: Vec<Word>,
    pub body: Script,
    pub fallthrough: bool,
}
