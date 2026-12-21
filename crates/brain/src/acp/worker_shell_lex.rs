//! 纯 POSIX/zsh 词法与简单命令切分器，供 ACP MapWorker 区分命令文本、heredoc 与真实路径。

#[path = "worker_shell_lex_word.rs"]
mod word;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Word {
    pub text: String,
    pub single_quoted: bool,
    pub substitutions: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RedirKind {
    Read,
    Write,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Redirection {
    pub kind: RedirKind,
    pub target: Word,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Heredoc {
    pub quoted: bool,
    pub body: String,
    pub substitutions: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct ShellCommand {
    pub env_assignments: Vec<(String, Word)>,
    pub argv: Vec<Word>,
    pub redirects: Vec<Redirection>,
    pub heredocs: Vec<Heredoc>,
    pub piped_from: bool,
    pub for_vars: Vec<String>,
    pub for_items: Vec<Word>,
    pub subshell_enter: usize,
    pub subshell_exit: usize,
}

impl ShellCommand {
    fn has_content(&self) -> bool {
        !self.env_assignments.is_empty()
            || !self.argv.is_empty()
            || !self.redirects.is_empty()
            || !self.heredocs.is_empty()
            || !self.for_items.is_empty()
            || self.subshell_enter > 0
            || self.subshell_exit > 0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum LexError {
    UnclosedQuote,
    UnterminatedHeredoc,
    UnclosedSubstitution,
}

impl LexError {
    pub(super) fn reason(&self) -> &'static str {
        match self {
            Self::UnclosedQuote => "命令包含未闭合的引号",
            Self::UnterminatedHeredoc => "命令包含未闭合的 heredoc",
            Self::UnclosedSubstitution => "命令包含未闭合的命令替换",
        }
    }
}

struct PendingHeredoc {
    delim: String,
    quoted: bool,
    strip_tabs: bool,
    cmd_idx: usize,
}

pub(super) struct Parser<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) pos: usize,
    cmds: Vec<ShellCommand>,
    cur: ShellCommand,
    pending_heredocs: Vec<PendingHeredoc>,
    next_piped: bool,
    pending_subshell_enter: usize,
    in_for_var: bool,
    in_for_expect_in: Option<String>,
    in_for_items: bool,
}

pub(super) fn parse_shell(input: &str) -> Result<Vec<ShellCommand>, LexError> {
    let mut parser = Parser::new(input);
    parser.run()?;
    Ok(parser.cmds)
}

impl<'a> Parser<'a> {
    pub(super) fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            cmds: Vec::new(),
            cur: ShellCommand::default(),
            pending_heredocs: Vec::new(),
            next_piped: false,
            pending_subshell_enter: 0,
            in_for_var: false,
            in_for_expect_in: None,
            in_for_items: false,
        }
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    pub(super) fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    pub(super) fn next_char(&mut self) -> Option<char> {
        let ch = std::str::from_utf8(&self.bytes[self.pos..])
            .ok()?
            .chars()
            .next()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    pub(super) fn skip_hws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
            self.pos += 1;
        }
    }

    fn finish_cmd(&mut self, piped_next: bool) {
        self.in_for_var = false;
        self.in_for_expect_in = None;
        self.in_for_items = false;
        if self.cur.has_content() {
            let mut done = std::mem::take(&mut self.cur);
            done.piped_from = self.next_piped;
            done.subshell_enter += self.pending_subshell_enter;
            self.pending_subshell_enter = 0;
            self.cmds.push(done);
        }
        self.next_piped = piped_next;
    }

    fn run(&mut self) -> Result<(), LexError> {
        while self.pos < self.bytes.len() {
            self.skip_hws();
            let Some(b) = self.peek() else { break };
            match b {
                b'\n' => {
                    self.pos += 1;
                    self.finish_cmd(false);
                    self.consume_heredocs()?;
                }
                b'#' if self.cur.argv.is_empty() || self.is_token_boundary() => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                b';' => {
                    self.pos += 1;
                    self.finish_cmd(false);
                }
                b'&' if self.peek_at(1) == Some(b'&') => {
                    self.pos += 2;
                    self.finish_cmd(false);
                }
                b'&' if self.peek_at(1) == Some(b'>') => {
                    self.pos += if self.peek_at(2) == Some(b'>') { 3 } else { 2 };
                    self.read_redirect(RedirKind::Write)?;
                }
                b'&' => {
                    self.pos += 1;
                    self.finish_cmd(false);
                }
                b'|' if self.peek_at(1) == Some(b'|') => {
                    self.pos += 2;
                    self.finish_cmd(false);
                }
                b'|' if self.peek_at(1) == Some(b'&') => {
                    self.pos += 2;
                    self.finish_cmd(true);
                }
                b'|' => {
                    self.pos += 1;
                    self.finish_cmd(true);
                }
                b'(' => {
                    self.pos += 1;
                    self.finish_cmd(false);
                    self.pending_subshell_enter += 1;
                }
                b')' => {
                    self.pos += 1;
                    self.cur.subshell_exit += 1;
                    self.finish_cmd(false);
                }
                b'<' | b'>' => self.parse_redir_or_heredoc()?,
                _ => {
                    if let Some(kind) = self.consume_fd_redir_prefix() {
                        self.parse_redir_after_op(kind)?;
                    } else {
                        let w = self.read_word()?;
                        self.accept_word(w);
                    }
                }
            }
        }
        self.finish_cmd(false);
        if !self.pending_heredocs.is_empty() {
            return Err(LexError::UnterminatedHeredoc);
        }
        if self.pending_subshell_enter > 0 {
            self.cmds.push(ShellCommand {
                subshell_enter: self.pending_subshell_enter,
                ..ShellCommand::default()
            });
        }
        Ok(())
    }

    fn is_token_boundary(&self) -> bool {
        self.pos == 0
            || matches!(
                self.bytes[self.pos - 1],
                b' ' | b'\t' | b'\n' | b';' | b'&' | b'|'
            )
    }

    fn consume_fd_redir_prefix(&mut self) -> Option<RedirKind> {
        let mut i = self.pos;
        while i < self.bytes.len() && self.bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == self.pos {
            return None;
        }
        match self.bytes.get(i).copied() {
            Some(b'>') => {
                self.pos = i + 1;
                if matches!(self.peek(), Some(b'>' | b'|')) {
                    self.pos += 1;
                }
                Some(RedirKind::Write)
            }
            Some(b'<') if self.bytes.get(i + 1) != Some(&b'<') => {
                self.pos = i + 1;
                if self.peek() == Some(b'>') {
                    self.pos += 1;
                }
                Some(RedirKind::Read)
            }
            _ => None,
        }
    }

    fn parse_redir_or_heredoc(&mut self) -> Result<(), LexError> {
        if self.peek() == Some(b'<') && self.peek_at(1) == Some(b'<') {
            if self.peek_at(2) == Some(b'<') {
                self.pos += 3;
                let w = self.read_word()?;
                for sub in w.substitutions {
                    self.cur.env_assignments.push((
                        "__HERESTRING__".into(),
                        Word {
                            text: String::new(),
                            single_quoted: false,
                            substitutions: vec![sub],
                        },
                    ));
                }
                return Ok(());
            }
            self.pos += 2;
            let strip_tabs = if self.peek() == Some(b'-') {
                self.pos += 1;
                true
            } else {
                false
            };
            let delim_word = self.read_word()?;
            self.pending_heredocs.push(PendingHeredoc {
                quoted: delim_word.single_quoted || delim_word.text.is_empty(),
                delim: delim_word.text,
                strip_tabs,
                cmd_idx: self.cmds.len(),
            });
            return Ok(());
        }
        let kind = if self.peek() == Some(b'<') {
            self.pos += 1;
            if self.peek() == Some(b'>') {
                self.pos += 1;
            }
            RedirKind::Read
        } else {
            self.pos += 1;
            if matches!(self.peek(), Some(b'>' | b'|')) {
                self.pos += 1;
            }
            RedirKind::Write
        };
        self.parse_redir_after_op(kind)
    }

    fn parse_redir_after_op(&mut self, kind: RedirKind) -> Result<(), LexError> {
        if self.peek() == Some(b'&') {
            if matches!(self.peek_at(1), Some(b'0'..=b'9' | b'-')) {
                self.pos += 1;
                let _ = self.read_word()?;
                return Ok(());
            }
            self.pos += 1;
            return self.read_redirect(RedirKind::Write);
        }
        self.read_redirect(kind)
    }

    fn read_redirect(&mut self, kind: RedirKind) -> Result<(), LexError> {
        self.skip_hws();
        let target = self.read_word()?;
        self.cur.redirects.push(Redirection { kind, target });
        Ok(())
    }

    fn consume_heredocs(&mut self) -> Result<(), LexError> {
        let pending = std::mem::take(&mut self.pending_heredocs);
        for spec in pending {
            let mut body = String::new();
            let mut closed = false;
            while self.pos < self.bytes.len() {
                let start = self.pos;
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
                let raw_line = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
                let trimmed = raw_line.trim_end_matches(['\n', '\r']);
                let cmp = if spec.strip_tabs {
                    trimmed.trim_start_matches('\t')
                } else {
                    trimmed
                };
                if cmp == spec.delim {
                    closed = true;
                    break;
                }
                body.push_str(raw_line);
            }
            if !closed {
                return Err(LexError::UnterminatedHeredoc);
            }
            let substitutions = if spec.quoted {
                Vec::new()
            } else {
                word::extract_substitutions(&body)?
            };
            let doc = Heredoc {
                quoted: spec.quoted,
                body,
                substitutions,
            };
            if let Some(cmd) = self.cmds.get_mut(spec.cmd_idx) {
                cmd.heredocs.push(doc);
            } else {
                self.cur.heredocs.push(doc);
            }
        }
        Ok(())
    }

    fn accept_word(&mut self, w: Word) {
        if self.in_for_var {
            self.in_for_var = false;
            self.in_for_expect_in = Some(w.text);
            return;
        }
        if let Some(var) = self.in_for_expect_in.take() {
            self.cur.for_vars.push(var);
            if w.text == "in" {
                self.in_for_items = true;
                return;
            }
        }
        if self.in_for_items {
            self.cur.for_items.push(w);
            return;
        }
        if self.cur.argv.is_empty() {
            if !w.single_quoted && word::is_keyword(&w.text) {
                if w.text == "for" {
                    self.in_for_var = true;
                }
                return;
            }
            if let Some((name, val)) = word::split_assignment(&w) {
                self.cur.env_assignments.push((name, val));
                return;
            }
        }
        self.cur.argv.push(w);
    }
}
