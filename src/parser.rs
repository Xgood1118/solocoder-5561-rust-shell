use crate::ast::{
    Command, Expression, JobStatus, Pipeline, PipelineItem, Redirection, RedirectionOp, Token,
};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Parser { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn advance(&mut self) -> &Token {
        let token = &self.tokens[self.pos];
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        token
    }

    fn expect(&mut self, expected: &Token) -> Result<(), String> {
        let token = self.advance();
        if token == expected {
            Ok(())
        } else {
            Err(format!("Expected {:?}, got {:?}", expected, token))
        }
    }

    pub fn parse(&mut self) -> Result<Expression, String> {
        self.parse_list()
    }

    fn parse_list(&mut self) -> Result<Expression, String> {
        let mut exprs = Vec::new();
        loop {
            if matches!(self.peek(), Token::Eof) {
                break;
            }
            let expr = self.parse_and_or()?;
            exprs.push(expr);
            match self.peek() {
                Token::Semicolon => {
                    self.advance();
                }
                Token::Eof => {
                    break;
                }
                _ => {
                    return Err(format!("Unexpected token: {:?}", self.peek()));
                }
            }
        }
        if exprs.len() == 1 {
            Ok(exprs.into_iter().next().unwrap())
        } else {
            Ok(Expression::List(exprs))
        }
    }

    fn parse_and_or(&mut self) -> Result<Expression, String> {
        let mut left = self.parse_pipeline()?;
        loop {
            match self.peek() {
                Token::AndAnd => {
                    self.advance();
                    let right = self.parse_pipeline()?;
                    left = Expression::And(Box::new(left), Box::new(right));
                }
                Token::OrOr => {
                    self.advance();
                    let right = self.parse_pipeline()?;
                    left = Expression::Or(Box::new(left), Box::new(right));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_pipeline(&mut self) -> Result<Expression, String> {
        let mut items = Vec::new();
        let mut background = false;

        loop {
            if matches!(self.peek(), Token::LParen) {
                self.advance();
                let subshell = self.parse_list()?;
                self.expect(&Token::RParen)?;
                items.push(PipelineItem::Subshell(Box::new(subshell)));
            } else {
                let cmd = self.parse_command()?;
                items.push(PipelineItem::Command(cmd));
            }

            match self.peek() {
                Token::Pipe => {
                    self.advance();
                }
                Token::Ampersand => {
                    background = true;
                    self.advance();
                    break;
                }
                _ => break,
            }
        }

        if items.len() == 1 && !background {
            if let PipelineItem::Command(cmd) = &items[0] {
                if cmd.args.len() == 1 && cmd.args[0].contains('=') {
                    let parts: Vec<&str> = cmd.args[0].splitn(2, '=').collect();
                    return Ok(Expression::Assignment(
                        parts[0].to_string(),
                        parts[1].to_string(),
                    ));
                }
            }
        }

        Ok(Expression::Pipeline(Pipeline { items, background }))
    }

    fn parse_command(&mut self) -> Result<Command, String> {
        let mut args = Vec::new();
        let mut redirections = Vec::new();

        loop {
            match self.peek() {
                Token::Word(word) => {
                    if let Some((fd, op)) = is_redirection_token(self.peek(), self.tokens.get(self.pos + 1))
                    {
                        self.advance();
                        let filename = match self.advance() {
                            Token::Word(w) => w.clone(),
                            t => return Err(format!("Expected filename after redirection, got {:?}", t)),
                        };
                        redirections.push(Redirection { fd, op, filename });
                    } else {
                        args.push(word.clone());
                        self.advance();
                    }
                }
                Token::Greater
                | Token::GreaterGreater
                | Token::Less
                | Token::TwoGreater
                | Token::AmpersandGreater
                | Token::LessLess
                | Token::LessLessLess => {
                    let (fd, op) = is_redirection_token(self.peek(), None).unwrap();
                    self.advance();
                    let filename = match self.advance() {
                        Token::Word(w) => w.clone(),
                        t => return Err(format!("Expected filename after redirection, got {:?}", t)),
                    };
                    redirections.push(Redirection { fd, op, filename });
                }
                _ => break,
            }
        }

        if args.is_empty() && redirections.is_empty() {
            return Err("Empty command".to_string());
        }

        Ok(Command {
            args,
            redirections,
            background: false,
        })
    }
}

fn is_redirection_token(token: &Token, next: Option<&Token>) -> Option<(i32, RedirectionOp)> {
    match token {
        Token::Greater => Some((1, RedirectionOp::Output)),
        Token::GreaterGreater => Some((1, RedirectionOp::Append)),
        Token::Less => Some((0, RedirectionOp::Input)),
        Token::TwoGreater => Some((2, RedirectionOp::Stderr)),
        Token::AmpersandGreater => Some((-1, RedirectionOp::All)),
        Token::LessLess => Some((0, RedirectionOp::HereDocument)),
        Token::LessLessLess => Some((0, RedirectionOp::HereString)),
        Token::Word(w) if w == "2" && next.map(|t| t == &Token::Greater).unwrap_or(false) => {
            Some((2, RedirectionOp::Stderr))
        }
        _ => None,
    }
}
