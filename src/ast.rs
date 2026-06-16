#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Word(String),
    Pipe,
    Semicolon,
    AndAnd,
    OrOr,
    Ampersand,
    Greater,
    GreaterGreater,
    Less,
    TwoGreater,
    AmpersandGreater,
    LessLess,
    LessLessLess,
    LParen,
    RParen,
    Dollar,
    Backtick,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Redirection {
    pub fd: i32,
    pub op: RedirectionOp,
    pub filename: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RedirectionOp {
    Output,
    Append,
    Input,
    Stderr,
    All,
    HereString,
    HereDocument,
}

#[derive(Debug, Clone)]
pub struct Command {
    pub args: Vec<String>,
    pub redirections: Vec<Redirection>,
    pub background: bool,
}

#[derive(Debug, Clone)]
pub enum PipelineItem {
    Command(Command),
    Subshell(Box<Expression>),
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    pub items: Vec<PipelineItem>,
    pub background: bool,
}

#[derive(Debug, Clone)]
pub enum Expression {
    Pipeline(Pipeline),
    And(Box<Expression>, Box<Expression>),
    Or(Box<Expression>, Box<Expression>),
    List(Vec<Expression>),
    Assignment(String, String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobStatus {
    Running,
    Stopped,
    Done,
    Killed,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: usize,
    pub pid: i32,
    pub cmd: String,
    pub status: JobStatus,
    pub foreground: bool,
}
