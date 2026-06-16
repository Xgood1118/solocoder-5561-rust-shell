use crate::shell::ShellState;
use globwalk::GlobWalkerBuilder;
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;

pub struct Expander<'a> {
    shell: &'a mut ShellState,
}

impl<'a> Expander<'a> {
    pub fn new(shell: &'a mut ShellState) -> Self {
        Expander { shell }
    }

    pub fn expand(&mut self, input: &str) -> Result<Vec<String>, String> {
        let expanded = self.expand_string(input)?;
        self.glob_expand(&expanded)
    }

    pub fn expand_string(&mut self, input: &str) -> Result<String, String> {
        let mut result = String::new();
        let mut chars = input.chars().peekable();
        let mut in_single_quote = false;
        let mut in_double_quote = false;

        while let Some(c) = chars.next() {
            match c {
                '\'' if !in_double_quote => {
                    in_single_quote = !in_single_quote;
                }
                '"' if !in_single_quote => {
                    in_double_quote = !in_double_quote;
                }
                '$' if !in_single_quote => {
                    if let Some(&next) = chars.peek() {
                        match next {
                            '(' => {
                                chars.next();
                                if let Some(&next2) = chars.peek() {
                                    if next2 == '(' {
                                        chars.next();
                                        let expr = self.read_until(&mut chars, "))");
                                        let val = self.evaluate_arithmetic(&expr)?;
                                        result.push_str(&val);
                                    } else {
                                        let cmd = self.read_until(&mut chars, ")");
                                        let output = self.shell.execute_subshell(&cmd)?;
                                        let trimmed = output.trim_end_matches('\n').to_string();
                                        result.push_str(&trimmed);
                                    }
                                }
                            }
                            '{' => {
                                chars.next();
                                let var_expr = self.read_until(&mut chars, "}");
                                let val = self.expand_variable_expression(&var_expr)?;
                                result.push_str(&val);
                            }
                            _ if next.is_alphanumeric() || next == '_' => {
                                let mut var_name = String::new();
                                while let Some(&ch) = chars.peek() {
                                    if ch.is_alphanumeric() || ch == '_' {
                                        var_name.push(ch);
                                        chars.next();
                                    } else {
                                        break;
                                    }
                                }
                                let val = self.get_variable(&var_name)?;
                                result.push_str(&val);
                            }
                            _ => {
                                result.push(c);
                            }
                        }
                    } else {
                        result.push(c);
                    }
                }
                '\\' if !in_single_quote => {
                    if let Some(&next) = chars.peek() {
                        match next {
                            'n' => {
                                result.push('\n');
                                chars.next();
                            }
                            't' => {
                                result.push('\t');
                                chars.next();
                            }
                            'r' => {
                                result.push('\r');
                                chars.next();
                            }
                            '\\' => {
                                result.push('\\');
                                chars.next();
                            }
                            '"' => {
                                result.push('"');
                                chars.next();
                            }
                            '\'' => {
                                result.push('\'');
                                chars.next();
                            }
                            '$' => {
                                result.push('$');
                                chars.next();
                            }
                            _ => {
                                result.push('\\');
                            }
                        }
                    } else {
                        result.push('\\');
                    }
                }
                _ => {
                    result.push(c);
                }
            }
        }

        Ok(result)
    }

    fn read_until<I>(&self, chars: &mut std::iter::Peekable<I>, end: &str) -> String
    where
        I: Iterator<Item = char>,
    {
        let mut result = String::new();
        let end_chars: Vec<char> = end.chars().collect();
        let mut match_idx = 0;

        while let Some(&c) = chars.peek() {
            if c == end_chars[match_idx] {
                match_idx += 1;
                chars.next();
                if match_idx == end_chars.len() {
                    break;
                }
            } else {
                if match_idx > 0 {
                    for i in 0..match_idx {
                        result.push(end_chars[i]);
                    }
                    match_idx = 0;
                }
                result.push(c);
                chars.next();
            }
        }

        result
    }

    fn expand_variable_expression(&mut self, expr: &str) -> Result<String, String> {
        if let Some(pos) = expr.find(":-") {
            let var_name = &expr[..pos];
            let default = &expr[pos + 2..];
            if let Some(val) = self.shell.variables.get(var_name) {
                if !val.is_empty() {
                    return Ok(val.clone());
                }
            }
            Ok(default.to_string())
        } else if let Some(pos) = expr.find(":=") {
            let var_name = &expr[..pos];
            let default = &expr[pos + 2..];
            if let Some(val) = self.shell.variables.get(var_name) {
                if !val.is_empty() {
                    return Ok(val.clone());
                }
            }
            self.shell
                .variables
                .insert(var_name.to_string(), default.to_string());
            Ok(default.to_string())
        } else if let Some(pos) = expr.find('/') {
            let var_name = &expr[..pos];
            let rest = &expr[pos + 1..];
            if let Some(replace_pos) = rest.find('/') {
                let old = &rest[..replace_pos];
                let new = &rest[replace_pos + 1..];
                let val = self.get_variable(var_name)?;
                Ok(val.replacen(old, new, 1))
            } else {
                Err(format!("Invalid variable expression: ${}", expr))
            }
        } else {
            self.get_variable(expr)
        }
    }

    fn get_variable(&self, name: &str) -> Result<String, String> {
        if let Some(val) = self.shell.variables.get(name) {
            Ok(val.clone())
        } else if let Some(val) = std::env::var(name).ok() {
            Ok(val)
        } else {
            Err(format!("Undefined variable: {}", name))
        }
    }

    fn evaluate_arithmetic(&self, expr: &str) -> Result<String, String> {
        let re = Regex::new(r"\$([a-zA-Z_][a-zA-Z0-9_]*)").unwrap();
        let mut expr = expr.to_string();
        
        for cap in re.captures_iter(&expr.clone()) {
            let var_name = &cap[1];
            let val = self
                .shell
                .variables
                .get(var_name)
                .cloned()
                .or_else(|| std::env::var(var_name).ok())
                .unwrap_or_else(|| "0".to_string());
            expr = expr.replace(&cap[0], &val);
        }

        let tokens: Vec<&str> = expr.split_whitespace().collect();
        if tokens.is_empty() {
            return Ok("0".to_string());
        }

        let mut result: i64 = tokens[0].parse().map_err(|e| format!("Invalid number: {}", e))?;
        let mut i = 1;

        while i < tokens.len() {
            let op = tokens[i];
            let rhs: i64 = tokens[i + 1]
                .parse()
                .map_err(|e| format!("Invalid number: {}", e))?;

            match op {
                "+" => result += rhs,
                "-" => result -= rhs,
                "*" => result *= rhs,
                "/" => {
                    if rhs == 0 {
                        return Err("Division by zero".to_string());
                    }
                    result /= rhs
                }
                "%" => result %= rhs,
                _ => return Err(format!("Unknown operator: {}", op)),
            }
            i += 2;
        }

        Ok(result.to_string())
    }

    fn glob_expand(&self, input: &str) -> Result<Vec<String>, String> {
        if !input.contains(|c| c == '*' || c == '?' || c == '[') {
            return Ok(vec![input.to_string()]);
        }

        let (dir, pattern) = if let Some(pos) = input.rfind('/') {
            let dir = &input[..=pos];
            let pattern = &input[pos + 1..];
            (dir.to_string(), pattern.to_string())
        } else {
            ("./".to_string(), input.to_string())
        };

        let walker = GlobWalkerBuilder::new(&dir, &pattern)
            .case_insensitive(false)
            .build()
            .map_err(|e| format!("Glob error: {}", e))?;

        let mut results = Vec::new();
        for entry in walker {
            match entry {
                Ok(entry) => {
                    let path = entry.path();
                    let path_str = path.to_string_lossy().to_string();
                    if path_str.starts_with("./") {
                        results.push(path_str[2..].to_string());
                    } else {
                        results.push(path_str);
                    }
                }
                Err(e) => eprintln!("Glob warning: {}", e),
            }
        }

        if results.is_empty() {
            Ok(vec![input.to_string()])
        } else {
            results.sort();
            Ok(results)
        }
    }
}
