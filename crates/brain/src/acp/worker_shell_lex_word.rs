//! `worker_shell_lex` 的词法单元读取实现：引号、转义、命令替换与关键字判定。

use super::{LexError, Parser, Word};

impl<'a> Parser<'a> {
    pub(super) fn read_word(&mut self) -> Result<Word, LexError> {
        self.skip_hws();
        let mut text = String::new();
        let mut saw_quoted = false;
        let mut saw_unquoted = false;
        let mut substitutions = Vec::new();
        while let Some(b) = self.peek() {
            if matches!(
                b,
                b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>'
            ) {
                break;
            }
            match b {
                b'\'' => {
                    saw_quoted = true;
                    self.pos += 1;
                    let mut closed = false;
                    while let Some(ch) = self.next_char() {
                        if ch == '\'' {
                            closed = true;
                            break;
                        }
                        text.push(ch);
                    }
                    if !closed {
                        return Err(LexError::UnclosedQuote);
                    }
                }
                b'"' => {
                    saw_quoted = true;
                    self.pos += 1;
                    self.read_double_quoted(&mut text, &mut substitutions)?;
                }
                b'$' if self.peek_at(1) == Some(b'\'') => {
                    saw_quoted = true;
                    self.pos += 2;
                    self.read_ansi_c_quoted(&mut text)?;
                }
                b'$' if self.peek_at(1) == Some(b'(') => {
                    saw_unquoted = true;
                    let sub = self.read_dollar_paren()?;
                    text.push_str(&format!("$({sub})"));
                    if !sub.is_empty() {
                        substitutions.push(sub);
                    }
                }
                b'`' => {
                    saw_unquoted = true;
                    let sub = self.read_backtick()?;
                    text.push_str(&format!("`{sub}`"));
                    substitutions.push(sub);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(ch) = self.next_char() else { break };
                    if ch != '\n' {
                        saw_quoted = true;
                        text.push(ch);
                    }
                }
                _ => {
                    saw_unquoted = true;
                    text.push(self.next_char().expect("char exists"));
                }
            }
        }
        Ok(Word {
            text,
            single_quoted: saw_quoted && !saw_unquoted,
            substitutions,
        })
    }

    fn read_ansi_c_quoted(&mut self, text: &mut String) -> Result<(), LexError> {
        while let Some(ch) = self.next_char() {
            if ch == '\'' {
                return Ok(());
            }
            if ch == '\\' {
                let esc = self.next_char().ok_or(LexError::UnclosedQuote)?;
                text.push(match esc {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            } else {
                text.push(ch);
            }
        }
        Err(LexError::UnclosedQuote)
    }

    fn read_double_quoted(
        &mut self,
        text: &mut String,
        substitutions: &mut Vec<String>,
    ) -> Result<(), LexError> {
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(());
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.next_char().ok_or(LexError::UnclosedQuote)?;
                    match esc {
                        '\n' => {}
                        '"' | '\\' | '$' | '`' => text.push(esc),
                        other => {
                            text.push('\\');
                            text.push(other);
                        }
                    }
                }
                b'$' if self.peek_at(1) == Some(b'(') => {
                    let sub = self.read_dollar_paren()?;
                    text.push_str(&format!("$({sub})"));
                    if !sub.is_empty() {
                        substitutions.push(sub);
                    }
                }
                b'`' => {
                    let sub = self.read_backtick()?;
                    text.push_str(&format!("`{sub}`"));
                    substitutions.push(sub);
                }
                _ => text.push(self.next_char().expect("char exists")),
            }
        }
        Err(LexError::UnclosedQuote)
    }

    fn read_dollar_paren(&mut self) -> Result<String, LexError> {
        self.pos += 2;
        let is_arith = self.peek() == Some(b'(');
        let start = self.pos;
        let mut depth = 1usize;
        let mut quote: Option<u8> = None;
        while let Some(b) = self.peek() {
            if let Some(q) = quote {
                self.pos += 1;
                if q == b'"' && b == b'\\' && self.peek().is_some() {
                    self.pos += 1;
                } else if b == q {
                    quote = None;
                }
                continue;
            }
            match b {
                b'\\' if self.peek_at(1).is_some() => self.pos += 2,
                b'\'' | b'"' => {
                    quote = Some(b);
                    self.pos += 1;
                }
                b'(' => {
                    depth += 1;
                    self.pos += 1;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
                        self.pos += 1;
                        return Ok(if is_arith {
                            String::new()
                        } else {
                            inner.to_owned()
                        });
                    }
                    self.pos += 1;
                }
                _ => self.pos += 1,
            }
        }
        Err(LexError::UnclosedSubstitution)
    }

    fn read_backtick(&mut self) -> Result<String, LexError> {
        self.pos += 1;
        let mut out = String::new();
        while let Some(ch) = self.next_char() {
            match ch {
                '`' => return Ok(out),
                '\\' => {
                    let esc = self.next_char().ok_or(LexError::UnclosedSubstitution)?;
                    if !matches!(esc, '\\' | '`' | '$') {
                        out.push('\\');
                    }
                    out.push(esc);
                }
                other => out.push(other),
            }
        }
        Err(LexError::UnclosedSubstitution)
    }
}

pub(super) fn extract_substitutions(text: &str) -> Result<Vec<String>, LexError> {
    let mut parser = Parser::new(text);
    let mut subs = Vec::new();
    while let Some(b) = parser.peek() {
        match b {
            b'\\' if parser.peek_at(1).is_some() => parser.pos += 2,
            b'$' if parser.peek_at(1) == Some(b'(') => {
                let sub = parser.read_dollar_paren()?;
                if !sub.is_empty() {
                    subs.push(sub);
                }
            }
            b'`' => subs.push(parser.read_backtick()?),
            _ => parser.pos += 1,
        }
    }
    Ok(subs)
}

pub(super) fn is_keyword(tok: &str) -> bool {
    matches!(
        tok,
        "if" | "then"
            | "elif"
            | "else"
            | "fi"
            | "for"
            | "while"
            | "until"
            | "do"
            | "done"
            | "case"
            | "esac"
            | "!"
            | "time"
            | "{"
            | "}"
    )
}

pub(super) fn split_assignment(word: &Word) -> Option<(String, Word)> {
    let (name, val) = word.text.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some((
        name.to_owned(),
        Word {
            text: val.to_owned(),
            single_quoted: word.single_quoted,
            substitutions: word.substitutions.clone(),
        },
    ))
}
