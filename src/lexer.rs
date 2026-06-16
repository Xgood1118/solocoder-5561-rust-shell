use crate::ast::Token;

pub struct Lexer {
    input: Vec<char>,
    pos: usize,
}

impl Lexer {
    pub fn new(input: &str) -> Self {
        Lexer {
            input: input.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.input.get(self.pos).copied()
    }

    fn advance(&mut self) -> Option<char> {
        if self.pos < self.input.len() {
            let c = self.input[self.pos];
            self.pos += 1;
            Some(c)
        } else {
            None
        }
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() && c != '\n' {
                self.advance();
            } else {
                break;
            }
        }
    }

    fn read_word(&mut self) -> String {
        let mut word = String::new();
        let mut in_single_quote = false;
        let mut in_double_quote = false;

        while let Some(c) = self.peek() {
            match c {
                '\'' if !in_double_quote => {
                    in_single_quote = !in_single_quote;
                    self.advance();
                }
                '"' if !in_single_quote => {
                    in_double_quote = !in_double_quote;
                    self.advance();
                }
                '\\' if !in_single_quote => {
                    self.advance();
                    if let Some(escaped) = self.advance() {
                        match escaped {
                            'n' => word.push('\n'),
                            't' => word.push('\t'),
                            'r' => word.push('\r'),
                            '\\' => word.push('\\'),
                            '"' => word.push('"'),
                            '\'' => word.push('\''),
                            '$' => word.push('$'),
                            ' ' => word.push(' '),
                            _ => {
                                word.push('\\');
                                word.push(escaped);
                            }
                        }
                    }
                }
                c if !in_single_quote && !in_double_quote && is_operator_char(c) => {
                    break;
                }
                c if !in_single_quote && !in_double_quote && c.is_whitespace() => {
                    break;
                }
                _ => {
                    word.push(c);
                    self.advance();
                }
            }
        }

        word
    }

    pub fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();

        loop {
            self.skip_whitespace();

            match self.peek() {
                None => {
                    tokens.push(Token::Eof);
                    break;
                }
                Some('\n') | Some(';') => {
                    tokens.push(Token::Semicolon);
                    self.advance();
                }
                Some('|') => {
                    self.advance();
                    if self.peek() == Some('|') {
                        tokens.push(Token::OrOr);
                        self.advance();
                    } else {
                        tokens.push(Token::Pipe);
                    }
                }
                Some('&') => {
                    self.advance();
                    if self.peek() == Some('&') {
                        tokens.push(Token::AndAnd);
                        self.advance();
                    } else if self.peek() == Some('>') {
                        self.advance();
                        tokens.push(Token::AmpersandGreater);
                    } else {
                        tokens.push(Token::Ampersand);
                    }
                }
                Some('>') => {
                    self.advance();
                    if self.peek() == Some('>') {
                        tokens.push(Token::GreaterGreater);
                        self.advance();
                    } else {
                        tokens.push(Token::Greater);
                    }
                }
                Some('<') => {
                    self.advance();
                    if self.peek() == Some('<') {
                        self.advance();
                        if self.peek() == Some('<') {
                            tokens.push(Token::LessLessLess);
                            self.advance();
                        } else {
                            tokens.push(Token::LessLess);
                        }
                    } else {
                        tokens.push(Token::Less);
                    }
                }
                Some('2') => {
                    let save_pos = self.pos;
                    self.advance();
                    if self.peek() == Some('>') {
                        self.advance();
                        if self.peek() == Some('>') {
                            tokens.push(Token::GreaterGreater);
                            self.advance();
                        } else {
                            tokens.push(Token::TwoGreater);
                        }
                    } else {
                        self.pos = save_pos;
                        tokens.push(Token::Word(self.read_word()));
                    }
                }
                Some('(') => {
                    tokens.push(Token::LParen);
                    self.advance();
                }
                Some(')') => {
                    tokens.push(Token::RParen);
                    self.advance();
                }
                Some('$') => {
                    tokens.push(Token::Dollar);
                    self.advance();
                }
                Some('`') => {
                    tokens.push(Token::Backtick);
                    self.advance();
                }
                _ => {
                    tokens.push(Token::Word(self.read_word()));
                }
            }
        }

        tokens
    }
}

fn is_operator_char(c: char) -> bool {
    matches!(c, '|' | '&' | ';' | '>' | '<' | '(' | ')' | '`' | '$')
}
