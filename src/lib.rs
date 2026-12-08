// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! awk — pattern-action language over records.
//!
//! Supported subset: `pattern { action }` rules, BEGIN/END, regex
//! constants `/re/`, comparison and logical operators, arithmetic,
//! fields `$n`/`$0`/`NF`/`NR`/`FS`/`OFS`/`RS`/`ORS`, `print`,
//! `printf`, `if/else`, `while`, `for`, `next`, assignments, and the
//! common builtins (length, substr, index, split, sub, gsub, sprintf,
//! tolower, toupper, sin, cos, sqrt, exp, log, int, rand, srand).

use std::collections::HashMap;
use std::io;

/// A parsed program: rules of (pattern, action) plus BEGIN/END blocks.
#[derive(Debug)]
pub struct Program {
    pub begin: Vec<Stmt>,
    pub rules: Vec<Rule>,
    pub end: Vec<Stmt>,
}

#[derive(Debug)]
pub struct Rule {
    pub pat: Option<Expr>,
    pub action: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Str(String),
    Regex(String),
    Var(String),
    Field(usize), // $n ; 0 = whole record
    Builtin(String, Vec<Expr>),
    Assign(Box<Expr>, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    PreInc(Box<Expr>),
    PreDec(Box<Expr>),
    PostInc(Box<Expr>),
    PostDec(Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Match,
    NotMatch,
    And,
    Or,
    Cat,
    Comma,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    Pos,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Expr(Expr),
    Print {
        args: Vec<Expr>,
        redirect: Option<String>,
    },
    Printf {
        fmt: Expr,
        args: Vec<Expr>,
        redirect: Option<String>,
    },
    If {
        cond: Expr,
        then: Vec<Stmt>,
        else_: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        post: Option<Box<Stmt>>,
        body: Vec<Stmt>,
    },
    ForIn {
        var: String,
        arr: Expr,
        body: Vec<Stmt>,
    },
    Next,
    NextFile,
    Break,
    Continue,
    Exit(Option<Expr>),
    Delete {
        target: Expr,
        index: Option<Expr>,
    },
    Block(Vec<Stmt>),
}

#[derive(Debug)]
pub enum AwkError {
    Parse(String),
    Runtime(String),
}

impl std::fmt::Display for AwkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AwkError::Parse(m) => write!(f, "parse error: {m}"),
            AwkError::Runtime(m) => write!(f, "runtime error: {m}"),
        }
    }
}
impl std::error::Error for AwkError {}

// ---------------- Lexer ----------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    RegexLit(String),
    Ident(String),
    Field(usize),
    Op(&'static str),
    Newline,
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Question,
    Colon,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            src: s.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn peek2(&self) -> Option<u8> {
        self.src.get(self.pos + 1).copied()
    }
    fn bump(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn skip_ws(&mut self, keep_newline: bool) {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r') => {
                    self.pos += 1;
                }
                Some(b'#') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                Some(b'\\') if self.peek2() == Some(b'\n') => {
                    self.pos += 2;
                }
                Some(b'\n') if keep_newline => break,
                Some(b'\n') => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
    }

    fn lex_string(&mut self) -> Result<String, AwkError> {
        // assumes opening '"' consumed
        let mut out = String::new();
        while let Some(c) = self.bump() {
            match c {
                b'"' => return Ok(out),
                b'\\' => match self.bump() {
                    Some(b'n') => out.push('\n'),
                    Some(b't') => out.push('\t'),
                    Some(b'r') => out.push('\r'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'"') => out.push('"'),
                    Some(b'/') => out.push('/'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other as char);
                    }
                    None => return Err(AwkError::Parse("unterminated string".into())),
                },
                _ => out.push(c as char),
            }
        }
        Err(AwkError::Parse("unterminated string".into()))
    }

    fn lex_regex(&mut self) -> Result<String, AwkError> {
        // assumes '/' consumed; '/' inside [...] or escaped is literal
        let mut out = String::new();
        let mut in_class = false;
        while let Some(c) = self.bump() {
            match c {
                b'\\' => {
                    out.push('\\');
                    if let Some(n) = self.bump() {
                        out.push(n as char);
                    }
                }
                b'[' => {
                    in_class = true;
                    out.push('[');
                }
                b']' => {
                    in_class = false;
                    out.push(']');
                }
                b'/' if !in_class => return Ok(out),
                b'\n' => return Err(AwkError::Parse("newline in regex".into())),
                _ => out.push(c as char),
            }
        }
        Err(AwkError::Parse("unterminated regex".into()))
    }

    fn next(&mut self, prev: Option<&Tok>) -> Result<Option<Tok>, AwkError> {
        self.skip_ws(false);
        // newline as token only when meaningful (handled by parser via ';')
        let c = match self.peek() {
            None => return Ok(None),
            Some(c) => c,
        };
        match c {
            b'\n' => {
                self.pos += 1;
                Ok(Some(Tok::Newline))
            }
            b' ' | b'\t' | b'\r' => unreachable!(),
            b'"' => {
                self.pos += 1;
                Ok(Some(Tok::Str(self.lex_string()?)))
            }
            b'/' => {
                // regex literal only where an expression is expected
                let regex_ctx = matches!(
                    prev,
                    None | Some(Tok::Op(_))
                        | Some(Tok::LParen)
                        | Some(Tok::Comma)
                        | Some(Tok::Question)
                        | Some(Tok::Colon)
                        | Some(Tok::LBrace)
                        | Some(Tok::Newline)
                        | Some(Tok::Semi)
                );
                if regex_ctx {
                    self.pos += 1;
                    Ok(Some(Tok::RegexLit(self.lex_regex()?)))
                } else {
                    self.pos += 1;
                    Ok(Some(Tok::Op("/")))
                }
            }
            b'$' => {
                self.pos += 1;
                let mut n = String::new();
                while let Some(d) = self.peek() {
                    if d.is_ascii_digit() {
                        n.push(d as char);
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if n.is_empty() {
                    Ok(Some(Tok::Op("$")))
                } else {
                    Ok(Some(Tok::Field(n.parse().unwrap_or(0))))
                }
            }
            b'0'..=b'9' | b'.' => {
                let start = self.pos;
                while let Some(d) = self.peek() {
                    if d.is_ascii_digit() || d == b'.' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let s = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("0");
                Ok(Some(Tok::Num(s.parse().unwrap_or(0.0))))
            }
            b'{' => {
                self.pos += 1;
                Ok(Some(Tok::LBrace))
            }
            b'}' => {
                self.pos += 1;
                Ok(Some(Tok::RBrace))
            }
            b'(' => {
                self.pos += 1;
                Ok(Some(Tok::LParen))
            }
            b')' => {
                self.pos += 1;
                Ok(Some(Tok::RParen))
            }
            b'[' => {
                self.pos += 1;
                Ok(Some(Tok::LBracket))
            }
            b']' => {
                self.pos += 1;
                Ok(Some(Tok::RBracket))
            }
            b',' => {
                self.pos += 1;
                Ok(Some(Tok::Comma))
            }
            b';' => {
                self.pos += 1;
                Ok(Some(Tok::Semi))
            }
            b'?' => {
                self.pos += 1;
                Ok(Some(Tok::Question))
            }
            b':' => {
                self.pos += 1;
                Ok(Some(Tok::Colon))
            }
            _ if is_ident_start(c as char) => {
                let start = self.pos;
                while let Some(d) = self.peek() {
                    if is_ident(d as char) {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let s = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
                Ok(Some(Tok::Ident(s.to_string())))
            }
            _ => {
                // multi-char ops
                let three = if self.pos + 2 < self.src.len() {
                    &self.src[self.pos..self.pos + 3]
                } else {
                    &[]
                };
                let two = if self.pos + 1 < self.src.len() {
                    &self.src[self.pos..self.pos + 2]
                } else {
                    &[]
                };
                let ops3: &[&[u8]] = &[
                    b"**=", b"+=", b"-=", b"*=", b"/=", b"%=", b"++", b"--", b"==", b"!=", b"<=",
                    b">=", b"&&", b"||", b"!~", b"~", b"^", b"%", b"+", b"-", b"*", b"<", b">",
                    b"=", b"!", b"|",
                ];
                for op in ops3 {
                    if three == *op || two == *op || (op.len() == 1 && self.peek() == Some(op[0])) {
                        self.pos += op.len();
                        let s = std::str::from_utf8(op).unwrap();
                        let static_op: &'static str = match s {
                            "**=" => "**=",
                            "+=" => "+=",
                            "-=" => "-=",
                            "*=" => "*=",
                            "/=" => "/=",
                            "%=" => "%=",
                            "++" => "++",
                            "--" => "--",
                            "==" => "==",
                            "!=" => "!=",
                            "<=" => "<=",
                            ">=" => ">=",
                            "&&" => "&&",
                            "||" => "||",
                            "!~" => "!~",
                            "~" => "~",
                            "^" => "^",
                            "%" => "%",
                            "+" => "+",
                            "-" => "-",
                            "*" => "*",
                            "<" => "<",
                            ">" => ">",
                            "=" => "=",
                            "!" => "!",
                            "|" => "|",
                            _ => unreachable!(),
                        };
                        return Ok(Some(Tok::Op(static_op)));
                    }
                }
                Err(AwkError::Parse(format!(
                    "unexpected character '{}'",
                    c as char
                )))
            }
        }
    }
}

// ---------------- Parser ----------------

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    fn skip_seps(&mut self) {
        while matches!(self.peek(), Some(Tok::Semi) | Some(Tok::Newline)) {
            self.pos += 1;
        }
    }
    fn expect(&mut self, t: Tok) -> Result<(), AwkError> {
        match self.next() {
            Some(got) if std::mem::discriminant(&got) == std::mem::discriminant(&t) => Ok(()),
            other => Err(AwkError::Parse(format!(
                "expected {:?}, got {:?}",
                t, other
            ))),
        }
    }

    fn parse_program(&mut self) -> Result<Program, AwkError> {
        let mut p = Program {
            begin: vec![],
            rules: vec![],
            end: vec![],
        };
        loop {
            self.skip_seps();
            let Some(t) = self.peek().cloned() else { break };
            match t {
                Tok::Ident(ref id) if id == "BEGIN" => {
                    self.pos += 1;
                    p.begin = self.parse_block()?;
                }
                Tok::Ident(ref id) if id == "END" => {
                    self.pos += 1;
                    p.end = self.parse_block()?;
                }
                _ => {
                    let rule = self.parse_rule()?;
                    p.rules.push(rule);
                }
            }
        }
        Ok(p)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, AwkError> {
        self.expect(Tok::LBrace)?;
        let mut stmts = Vec::new();
        loop {
            self.skip_seps();
            match self.peek() {
                Some(Tok::RBrace) => {
                    self.pos += 1;
                    return Ok(stmts);
                }
                None => return Err(AwkError::Parse("unterminated block".into())),
                _ => stmts.push(self.parse_stmt()?),
            }
        }
    }

    fn parse_rule(&mut self) -> Result<Rule, AwkError> {
        // pattern may be empty (action only), expr, /re/, or range expr,expr
        let pat = match self.peek() {
            Some(Tok::LBrace) => None,
            Some(Tok::Newline) | Some(Tok::Semi) | Some(Tok::RBrace) | None => None,
            _ => {
                let e = self.parse_expr()?;
                // range pattern: expr , expr
                if matches!(self.peek(), Some(Tok::Comma)) {
                    self.pos += 1;
                    let e2 = self.parse_expr()?;
                    Some(Expr::Binary(BinOp::Comma, Box::new(e), Box::new(e2)))
                } else {
                    Some(e)
                }
            }
        };
        let action = match self.peek() {
            Some(Tok::LBrace) => self.parse_block()?,
            _ => vec![Stmt::Print {
                args: vec![],
                redirect: None,
            }],
        };
        Ok(Rule { pat, action })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, AwkError> {
        self.skip_seps();
        let Some(t) = self.peek().cloned() else {
            return Err(AwkError::Parse("unexpected eof".into()));
        };
        match t {
            Tok::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            Tok::Ident(ref id) => match id.as_str() {
                "print" | "printf" => {
                    self.pos += 1;
                    let is_printf = id == "printf";
                    let mut args = Vec::new();
                    let mut redirect = None;
                    if matches!(self.peek(), Some(Tok::LParen)) {
                        self.pos += 1;
                        if !matches!(self.peek(), Some(Tok::RParen)) {
                            loop {
                                args.push(self.parse_expr()?);
                                match self.peek() {
                                    Some(Tok::Comma) => {
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                        }
                        self.expect(Tok::RParen)?;
                    } else {
                        // bare args until newline/;/}
                        while !matches!(
                            self.peek(),
                            Some(Tok::Newline) | Some(Tok::Semi) | Some(Tok::RBrace) | None
                        ) {
                            if matches!(
                                self.peek(),
                                Some(Tok::Op(">")) | Some(Tok::Op(">>")) | Some(Tok::Op("|"))
                            ) {
                                break;
                            }
                            args.push(self.parse_expr()?);
                            if matches!(self.peek(), Some(Tok::Comma)) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    if matches!(
                        self.peek(),
                        Some(Tok::Op(">")) | Some(Tok::Op(">>")) | Some(Tok::Op("|"))
                    ) {
                        let op = match self.next() {
                            Some(Tok::Op(">")) => ">",
                            Some(Tok::Op(">>")) => ">>",
                            _ => "|",
                        };
                        let target = self.parse_expr()?;
                        redirect = Some(match target {
                            Expr::Str(s) => format!("{op}{s}"),
                            other => format!("{op}{}", expr_debug(&other)),
                        });
                    }
                    if is_printf {
                        let fmt = args.first().cloned().unwrap_or(Expr::Str(String::new()));
                        Ok(Stmt::Printf {
                            fmt,
                            args: args[1..].to_vec(),
                            redirect,
                        })
                    } else {
                        Ok(Stmt::Print { args, redirect })
                    }
                }
                "if" => {
                    self.pos += 1;
                    self.expect(Tok::LParen)?;
                    let cond = self.parse_expr()?;
                    self.expect(Tok::RParen)?;
                    let then = if matches!(self.peek(), Some(Tok::LBrace)) {
                        self.parse_block()?
                    } else {
                        vec![self.parse_stmt()?]
                    };
                    self.skip_seps();
                    let else_ = if matches!(self.peek(), Some(Tok::Ident(ref i)) if i == "else") {
                        self.pos += 1;
                        if matches!(self.peek(), Some(Tok::LBrace)) {
                            self.parse_block()?
                        } else {
                            vec![self.parse_stmt()?]
                        }
                    } else {
                        vec![]
                    };
                    Ok(Stmt::If { cond, then, else_ })
                }
                "while" => {
                    self.pos += 1;
                    self.expect(Tok::LParen)?;
                    let cond = self.parse_expr()?;
                    self.expect(Tok::RParen)?;
                    let body = if matches!(self.peek(), Some(Tok::LBrace)) {
                        self.parse_block()?
                    } else {
                        vec![self.parse_stmt()?]
                    };
                    Ok(Stmt::While { cond, body })
                }
                "for" => {
                    self.pos += 1;
                    self.expect(Tok::LParen)?;
                    let save = self.pos;
                    // for (var in arr)
                    if let Some(Tok::Ident(v)) = self.peek().cloned() {
                        self.pos += 1;
                        if matches!(self.peek(), Some(Tok::Ident(ref i)) if i == "in") {
                            self.pos += 1;
                            let arr = self.parse_expr()?;
                            self.expect(Tok::RParen)?;
                            let body = if matches!(self.peek(), Some(Tok::LBrace)) {
                                self.parse_block()?
                            } else {
                                vec![self.parse_stmt()?]
                            };
                            return Ok(Stmt::ForIn { var: v, arr, body });
                        }
                    }
                    // C-style for (init; cond; post)
                    self.pos = save;
                    let init = if matches!(self.peek(), Some(Tok::Semi)) {
                        None
                    } else {
                        Some(Box::new(Stmt::Expr(self.parse_expr_stmt()?)))
                    };
                    self.expect(Tok::Semi)?;
                    let cond = if matches!(self.peek(), Some(Tok::Semi)) {
                        None
                    } else {
                        Some(self.parse_expr()?)
                    };
                    self.expect(Tok::Semi)?;
                    let post = if matches!(self.peek(), Some(Tok::RParen)) {
                        None
                    } else {
                        Some(Box::new(Stmt::Expr(self.parse_expr_stmt()?)))
                    };
                    self.expect(Tok::RParen)?;
                    let body = if matches!(self.peek(), Some(Tok::LBrace)) {
                        self.parse_block()?
                    } else {
                        vec![self.parse_stmt()?]
                    };
                    Ok(Stmt::For {
                        init,
                        cond,
                        post,
                        body,
                    })
                }
                "break" => {
                    self.pos += 1;
                    Ok(Stmt::Break)
                }
                "continue" => {
                    self.pos += 1;
                    Ok(Stmt::Continue)
                }
                "next" => {
                    self.pos += 1;
                    if matches!(self.peek(), Some(Tok::Ident(ref i)) if i == "file") {
                        self.pos += 1;
                        Ok(Stmt::NextFile)
                    } else {
                        Ok(Stmt::Next)
                    }
                }
                "exit" => {
                    self.pos += 1;
                    let e = if matches!(
                        self.peek(),
                        Some(Tok::Newline) | Some(Tok::Semi) | Some(Tok::RBrace) | None
                    ) {
                        None
                    } else {
                        Some(self.parse_expr()?)
                    };
                    Ok(Stmt::Exit(e))
                }
                "delete" => {
                    self.pos += 1;
                    let target = self.parse_expr()?;
                    let index = if matches!(self.peek(), Some(Tok::LBracket)) {
                        self.pos += 1;
                        let e = self.parse_expr()?;
                        self.expect(Tok::RBracket)?;
                        Some(e)
                    } else {
                        None
                    };
                    Ok(Stmt::Delete { target, index })
                }
                "{" => unreachable!(),
                _ => Ok(Stmt::Expr(self.parse_expr_stmt()?)),
            },
            _ => Ok(Stmt::Expr(self.parse_expr_stmt()?)),
        }
    }

    fn parse_expr_stmt(&mut self) -> Result<Expr, AwkError> {
        let e = self.parse_expr()?;
        // assignment / compound assignment
        if let Some(Tok::Op(op)) = self.peek() {
            let bop = match *op {
                "=" => None,
                "+=" => Some(BinOp::Add),
                "-=" => Some(BinOp::Sub),
                "*=" => Some(BinOp::Mul),
                "/=" => Some(BinOp::Div),
                "%=" => Some(BinOp::Mod),
                "^=" => Some(BinOp::Pow),
                _ => None,
            };
            let is_assign = matches!(*op, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=");
            if is_assign {
                self.pos += 1;
                let rhs = self.parse_expr()?;
                let val = match bop {
                    Some(b) => Expr::Binary(b, Box::new(e.clone()), Box::new(rhs)),
                    None => rhs,
                };
                return Ok(Expr::Assign(Box::new(e), Box::new(val)));
            }
        }
        Ok(e)
    }

    // expression precedence climbing
    fn parse_expr(&mut self) -> Result<Expr, AwkError> {
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<Expr, AwkError> {
        let c = self.parse_or()?;
        if matches!(self.peek(), Some(Tok::Question)) {
            self.pos += 1;
            let a = self.parse_expr()?;
            self.expect(Tok::Colon)?;
            let b = self.parse_expr()?;
            return Ok(Expr::Ternary(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn bin_level(
        &mut self,
        ops: &[(&'static str, BinOp)],
        next: fn(&mut Self) -> Result<Expr, AwkError>,
    ) -> Result<Expr, AwkError> {
        let mut lhs = next(self)?;
        while let Some(Tok::Op(op)) = self.peek() {
            let Some((_, bop)) = ops.iter().find(|(o, _)| o == op) else {
                break;
            };
            let bop = *bop;
            self.pos += 1;
            let rhs = next(self)?;
            lhs = Expr::Binary(bop, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_or(&mut self) -> Result<Expr, AwkError> {
        self.bin_level(&[("||", BinOp::Or)], Self::parse_and)
    }
    fn parse_and(&mut self) -> Result<Expr, AwkError> {
        self.bin_level(&[("&&", BinOp::And)], Self::parse_match)
    }
    fn parse_match(&mut self) -> Result<Expr, AwkError> {
        let mut lhs = self.parse_rel()?;
        while let Some(Tok::Op("~")) | Some(Tok::Op("!~")) = self.peek() {
            let neg = matches!(self.peek(), Some(Tok::Op("!~")));
            self.pos += 1;
            let rhs = self.parse_rel()?;
            lhs = Expr::Binary(
                if neg { BinOp::NotMatch } else { BinOp::Match },
                Box::new(lhs),
                Box::new(rhs),
            );
        }
        Ok(lhs)
    }
    fn parse_rel(&mut self) -> Result<Expr, AwkError> {
        let mut lhs = self.parse_add()?;
        loop {
            let bop = match self.peek() {
                Some(Tok::Op("<")) => BinOp::Lt,
                Some(Tok::Op("<=")) => BinOp::Le,
                Some(Tok::Op(">")) => BinOp::Gt,
                Some(Tok::Op(">=")) => BinOp::Ge,
                Some(Tok::Op("==")) => BinOp::Eq,
                Some(Tok::Op("!=")) => BinOp::Ne,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_add()?;
            lhs = Expr::Binary(bop, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_add(&mut self) -> Result<Expr, AwkError> {
        let mut lhs = self.parse_mul()?;
        // string concatenation: adjacency of exprs — detect via next token starting an expr
        loop {
            match self.peek() {
                Some(Tok::Op("+")) | Some(Tok::Op("-")) => {
                    let op = if matches!(self.peek(), Some(Tok::Op("+"))) {
                        BinOp::Add
                    } else {
                        BinOp::Sub
                    };
                    self.pos += 1;
                    let rhs = self.parse_mul()?;
                    lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
                }
                // implicit concatenation
                Some(Tok::Num(_))
                | Some(Tok::Str(_))
                | Some(Tok::RegexLit(_))
                | Some(Tok::Ident(_))
                | Some(Tok::Field(_))
                | Some(Tok::LParen)
                | Some(Tok::Op("!"))
                | Some(Tok::Op("++"))
                | Some(Tok::Op("--")) => {
                    // only concatenate if next token begins an operand AND prev wasn't an operator
                    // heuristic: concatenate when lhs is Str/Regex or rhs starts with Str/Num/Field
                    let rhs = self.parse_mul()?;
                    lhs = Expr::Binary(BinOp::Cat, Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }
    fn parse_mul(&mut self) -> Result<Expr, AwkError> {
        let mut lhs = self.parse_pow()?;
        loop {
            let bop = match self.peek() {
                Some(Tok::Op("*")) => BinOp::Mul,
                Some(Tok::Op("/")) => BinOp::Div,
                Some(Tok::Op("%")) => BinOp::Mod,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_pow()?;
            lhs = Expr::Binary(bop, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_pow(&mut self) -> Result<Expr, AwkError> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(Tok::Op("^"))) {
            self.pos += 1;
            let exp = self.parse_pow()?; // right assoc
            return Ok(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }
    fn parse_unary(&mut self) -> Result<Expr, AwkError> {
        match self.peek() {
            Some(Tok::Op("!")) => {
                self.pos += 1;
                Ok(Expr::Unary(UnOp::Not, Box::new(self.parse_unary()?)))
            }
            Some(Tok::Op("-")) => {
                self.pos += 1;
                Ok(Expr::Unary(UnOp::Neg, Box::new(self.parse_unary()?)))
            }
            Some(Tok::Op("+")) => {
                self.pos += 1;
                Ok(Expr::Unary(UnOp::Pos, Box::new(self.parse_unary()?)))
            }
            Some(Tok::Op("++")) => {
                self.pos += 1;
                Ok(Expr::PreInc(Box::new(self.parse_unary()?)))
            }
            Some(Tok::Op("--")) => {
                self.pos += 1;
                Ok(Expr::PreDec(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_postfix(),
        }
    }
    fn parse_postfix(&mut self) -> Result<Expr, AwkError> {
        let mut e = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Tok::Op("++")) => {
                    self.pos += 1;
                    e = Expr::PostInc(Box::new(e));
                }
                Some(Tok::Op("--")) => {
                    self.pos += 1;
                    e = Expr::PostDec(Box::new(e));
                }
                _ => break,
            }
        }
        Ok(e)
    }
    fn parse_primary(&mut self) -> Result<Expr, AwkError> {
        let Some(t) = self.next() else {
            return Err(AwkError::Parse("unexpected eof in expression".into()));
        };
        match t {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::RegexLit(r) => Ok(Expr::Regex(r)),
            Tok::Field(n) => Ok(Expr::Field(n)),
            Tok::LParen => {
                let e = self.parse_expr()?;
                self.expect(Tok::RParen)?;
                Ok(e)
            }
            Tok::Ident(id) => {
                // builtin call or variable
                if matches!(self.peek(), Some(Tok::LParen)) {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Tok::RParen)) {
                        loop {
                            args.push(self.parse_expr()?);
                            match self.peek() {
                                Some(Tok::Comma) => {
                                    self.pos += 1;
                                }
                                _ => break,
                            }
                        }
                    }
                    self.expect(Tok::RParen)?;
                    Ok(Expr::Builtin(id, args))
                } else {
                    Ok(Expr::Var(id))
                }
            }
            other => Err(AwkError::Parse(format!("unexpected token {:?}", other))),
        }
    }
}

fn expr_debug(e: &Expr) -> String {
    format!("{e:?}")
}

// ---------------- Value & runtime ----------------

#[derive(Debug, Clone)]
pub enum Value {
    Num(f64),
    Str(String),
}

impl Value {
    fn num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(s) => parse_num(s),
        }
    }
    fn string(&self) -> String {
        match self {
            Value::Num(n) => fmt_num(*n),
            Value::Str(s) => s.clone(),
        }
    }
    fn truthy(&self) -> bool {
        match self {
            Value::Num(n) => *n != 0.0,
            Value::Str(s) => parse_num(s) != 0.0 || (!s.is_empty() && s != "0"),
        }
    }
}

fn parse_num(s: &str) -> f64 {
    s.trim().parse().unwrap_or(0.0)
}

fn fmt_num(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub struct Vm<'a> {
    vars: HashMap<String, Value>,
    fields: Vec<String>,
    record: String,
    pub out: String,
    arrs: HashMap<String, HashMap<String, Value>>,
    rng: u64,
    input_lines: &'a mut dyn Iterator<Item = io::Result<String>>,
    exited: bool,
    next_record: bool,
}

impl<'a> Vm<'a> {
    pub fn new(input: &'a mut dyn Iterator<Item = io::Result<String>>) -> Self {
        Self {
            vars: HashMap::new(),
            fields: vec![],
            record: String::new(),
            out: String::new(),
            arrs: HashMap::new(),
            rng: 0x9E3779B97F4A7C15,
            input_lines: input,
            exited: false,
            next_record: false,
        }
    }

    pub fn set_var(&mut self, k: &str, v: Value) {
        self.vars.insert(k.to_string(), v);
    }

    fn get_var(&self, k: &str) -> Value {
        if k == "NF" {
            return Value::Num(self.fields.len() as f64);
        }
        if k == "NR" || k == "FNR" {
            return Value::Num(self.vars.get("NR").map(|v| v.num()).unwrap_or(0.0));
        }
        self.vars.get(k).cloned().unwrap_or(Value::Num(0.0))
    }

    fn split_fields(&mut self) {
        let fs = self
            .vars
            .get("FS")
            .map(|v| v.string())
            .unwrap_or_else(|| " ".into());
        if fs == " " {
            self.fields = self.record.split_whitespace().map(str::to_string).collect();
        } else if fs.is_empty() {
            self.fields = self.record.chars().map(|c| c.to_string()).collect();
        } else {
            // FS as regex
            if let Ok(re) = regex::Regex::new(&fs) {
                self.fields = re.split(&self.record).map(str::to_string).collect();
            } else {
                self.fields = self.record.split(&fs).map(str::to_string).collect();
            }
        }
    }

    fn field(&self, n: usize) -> String {
        if n == 0 {
            return self.record.clone();
        }
        self.fields.get(n - 1).cloned().unwrap_or_default()
    }

    fn set_field(&mut self, n: usize, v: &str) {
        if n == 0 {
            self.record = v.to_string();
            self.split_fields();
            return;
        }
        while self.fields.len() < n {
            self.fields.push(String::new());
        }
        self.fields[n - 1] = v.to_string();
        let ofs = self
            .vars
            .get("OFS")
            .map(|v| v.string())
            .unwrap_or_else(|| " ".into());
        self.record = self.fields.join(&ofs);
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, AwkError> {
        match e {
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Regex(re) => {
                // bare /re/ in boolean context → match against $0
                let r = regex::Regex::new(re)
                    .map_err(|e| AwkError::Runtime(format!("bad regex /{re}/: {e}")))?;
                Ok(Value::Num(if r.is_match(&self.record) { 1.0 } else { 0.0 }))
            }
            Expr::Var(k) => Ok(self.get_var(k)),
            Expr::Field(n) => Ok(Value::Str(self.field(*n))),
            Expr::Assign(l, r) => {
                let rv = self.eval(r)?;
                self.assign(l, rv.clone())?;
                Ok(rv)
            }
            Expr::PreInc(l) => {
                let cur = self.eval(l)?.num();
                let nv = Value::Num(cur + 1.0);
                self.assign(l, nv.clone())?;
                Ok(nv)
            }
            Expr::PreDec(l) => {
                let cur = self.eval(l)?.num();
                let nv = Value::Num(cur - 1.0);
                self.assign(l, nv.clone())?;
                Ok(nv)
            }
            Expr::PostInc(l) => {
                let cur = self.eval(l)?.num();
                self.assign(l, Value::Num(cur + 1.0))?;
                Ok(Value::Num(cur))
            }
            Expr::PostDec(l) => {
                let cur = self.eval(l)?.num();
                self.assign(l, Value::Num(cur - 1.0))?;
                Ok(Value::Num(cur))
            }
            Expr::Unary(op, inner) => {
                let v = self.eval(inner)?;
                Ok(match op {
                    UnOp::Neg => Value::Num(-v.num()),
                    UnOp::Pos => Value::Num(v.num()),
                    UnOp::Not => Value::Num(if v.truthy() { 0.0 } else { 1.0 }),
                })
            }
            Expr::Binary(op, l, r) => self.eval_binary(*op, l, r),
            Expr::Ternary(c, a, b) => {
                if self.eval(c)?.truthy() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Builtin(name, args) => self.call_builtin(name, args),
        }
    }

    fn assign(&mut self, target: &Expr, v: Value) -> Result<(), AwkError> {
        match target {
            Expr::Var(k) => {
                // special vars with side effects
                match k.as_str() {
                    "NR" | "FNR" => {
                        self.vars.insert(k.clone(), v);
                    }
                    "NF" => {
                        let n = v.num() as usize;
                        self.fields.truncate(n);
                        self.vars.insert("NF".into(), Value::Num(n as f64));
                        let ofs = self
                            .vars
                            .get("OFS")
                            .map(|x| x.string())
                            .unwrap_or_else(|| " ".into());
                        self.record = self.fields.join(&ofs);
                    }
                    "FS" | "OFS" | "ORS" | "RS" => {
                        self.vars.insert(k.clone(), v);
                    }
                    "$" => {}
                    _ => {
                        self.vars.insert(k.clone(), v);
                    }
                }
                Ok(())
            }
            Expr::Field(0) => {
                self.set_field(0, &v.string());
                Ok(())
            }
            Expr::Field(n) => {
                self.set_field(*n, &v.string());
                Ok(())
            }
            Expr::Binary(BinOp::Add, l, r) => {
                // arr[idx] = v  (parsed as Binary Cat? we encode arr access differently)
                let _ = (l, r);
                Err(AwkError::Runtime("array assign target unsupported".into()))
            }
            _ => Err(AwkError::Runtime(format!(
                "invalid assignment target {target:?}"
            ))),
        }
    }

    fn eval_binary(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Result<Value, AwkError> {
        match op {
            BinOp::And => {
                if !self.eval(l)?.truthy() {
                    return Ok(Value::Num(0.0));
                }
                return Ok(Value::Num(if self.eval(r)?.truthy() { 1.0 } else { 0.0 }));
            }
            BinOp::Or => {
                if self.eval(l)?.truthy() {
                    return Ok(Value::Num(1.0));
                }
                return Ok(Value::Num(if self.eval(r)?.truthy() { 1.0 } else { 0.0 }));
            }
            BinOp::Cat => {
                let a = self.eval(l)?;
                let b = self.eval(r)?;
                return Ok(Value::Str(format!("{}{}", a.string(), b.string())));
            }
            _ => {}
        }
        let a = self.eval(l)?;
        let b = self.eval(r)?;
        match op {
            BinOp::Add => {
                // numeric if both look numeric, else concat handled earlier
                if matches!(l, Expr::Str(_)) || matches!(r, Expr::Str(_)) {
                    // awk: "a" + 1 is numeric; str vars numeric-add
                }
                Ok(Value::Num(a.num() + b.num()))
            }
            BinOp::Sub => Ok(Value::Num(a.num() - b.num())),
            BinOp::Mul => Ok(Value::Num(a.num() * b.num())),
            BinOp::Div => {
                let d = b.num();
                if d == 0.0 {
                    return Err(AwkError::Runtime("division by zero".into()));
                }
                Ok(Value::Num(a.num() / d))
            }
            BinOp::Mod => Ok(Value::Num(a.num() % b.num())),
            BinOp::Pow => Ok(Value::Num(a.num().powf(b.num()))),
            BinOp::Lt => Ok(Value::Num(if a.num() < b.num() { 1.0 } else { 0.0 })),
            BinOp::Le => Ok(Value::Num(if a.num() <= b.num() { 1.0 } else { 0.0 })),
            BinOp::Gt => Ok(Value::Num(if a.num() > b.num() { 1.0 } else { 0.0 })),
            BinOp::Ge => Ok(Value::Num(if a.num() >= b.num() { 1.0 } else { 0.0 })),
            BinOp::Eq => Ok(Value::Num(if a.num() == b.num() { 1.0 } else { 0.0 })),
            BinOp::Ne => Ok(Value::Num(if a.num() != b.num() { 1.0 } else { 0.0 })),
            BinOp::Match | BinOp::NotMatch => {
                let text = a.string();
                let pat = b.string();
                let is_dyn = matches!(r, Expr::Str(_) | Expr::Var(_));
                let m = if is_dyn {
                    regex::Regex::new(&format!("(?:{pat})"))
                        .map(|re| re.is_match(&text))
                        .unwrap_or(false)
                } else {
                    // b was a regex literal evaluated to 0/1 — need original;
                    // handled below via special case
                    false
                };
                // For regex-literal RHS the parser produced Expr::Regex which
                // evals to match-on-$0 — wrong here. Handle: re-eval as regex.
                let matched = if let Expr::Regex(re) = r {
                    regex::Regex::new(re)
                        .map(|x| x.is_match(&text))
                        .unwrap_or(false)
                } else {
                    m
                };
                Ok(Value::Num(if matched == (op == BinOp::Match) {
                    1.0
                } else {
                    0.0
                }))
            }
            BinOp::Comma | BinOp::And | BinOp::Or | BinOp::Cat => unreachable!(),
        }
    }

    fn call_builtin(&mut self, name: &str, args: &[Expr]) -> Result<Value, AwkError> {
        let mut vals = Vec::new();
        for a in args {
            // regex literal args yield their pattern text, not $0-match bool
            vals.push(match a {
                Expr::Regex(re) => Value::Str(re.clone()),
                _ => self.eval(a)?,
            });
        }
        let s = |i: usize| vals.get(i).map(|v| v.string()).unwrap_or_default();
        let n = |i: usize| vals.get(i).map(|v| v.num()).unwrap_or(0.0);
        match name {
            "length" => {
                if vals.is_empty() {
                    Ok(Value::Num(self.record.chars().count() as f64))
                } else {
                    Ok(Value::Num(s(0).chars().count() as f64))
                }
            }
            "substr" => {
                let str_ = s(0);
                let start = n(1).max(1.0) as usize;
                let len = if vals.len() > 2 {
                    n(2).max(0.0) as usize
                } else {
                    usize::MAX
                };
                let chars: Vec<char> = str_.chars().collect();
                let sub: String = chars.iter().skip(start - 1).take(len).collect();
                Ok(Value::Str(sub))
            }
            "index" => {
                let hay = s(0);
                let needle = s(1);
                Ok(Value::Num(
                    hay.find(&needle).map(|i| i + 1).unwrap_or(0) as f64
                ))
            }
            "split" => {
                let str_ = s(0);
                let sep = s(1);
                let arr_name = match args.get(2) {
                    Some(Expr::Var(v)) => v.clone(),
                    _ => return Err(AwkError::Runtime("split needs array var".into())),
                };
                let parts: Vec<String> = if sep.is_empty() {
                    str_.chars().map(|c| c.to_string()).collect()
                } else if let Ok(re) = regex::Regex::new(&sep) {
                    re.split(&str_).map(str::to_string).collect()
                } else {
                    str_.split(&sep).map(str::to_string).collect()
                };
                let mut map = HashMap::new();
                for (i, p) in parts.iter().enumerate() {
                    map.insert((i + 1).to_string(), Value::Str(p.clone()));
                }
                map.insert("length".into(), Value::Num(parts.len() as f64));
                self.arrs.insert(arr_name, map);
                Ok(Value::Num(parts.len() as f64))
            }
            "sub" | "gsub" => {
                let re_src = s(0);
                let repl = s(1);
                let target_expr = args.get(2);
                let (text, _is_field) = match target_expr {
                    Some(Expr::Field(n)) => (self.field(*n), true),
                    Some(Expr::Var(_)) | None => (self.record.clone(), false),
                    _ => return Err(AwkError::Runtime("sub target must be $n or var".into())),
                };
                let re = regex::Regex::new(&re_src)
                    .map_err(|e| AwkError::Runtime(format!("bad regex {re_src}: {e}")))?;
                let global = name == "gsub";
                let mut count = 0usize;
                let mut result = String::new();
                let mut last = 0usize;
                for m in re.find_iter(&text) {
                    if !global && count > 0 {
                        break;
                    }
                    result.push_str(&text[last..m.start()]);
                    result.push_str(&expand_repl(&repl, m.as_str()));
                    last = m.end();
                    count += 1;
                    if !global {
                        break;
                    }
                }
                result.push_str(&text[last..]);
                if let Some(Expr::Field(n)) = target_expr {
                    self.set_field(*n, &result);
                } else if target_expr.is_none() {
                    self.set_field(0, &result);
                } else if let Some(Expr::Var(v)) = target_expr {
                    self.vars.insert(v.clone(), Value::Str(result));
                }
                Ok(Value::Num(count as f64))
            }
            "sprintf" => Ok(Value::Str(sprintf(&s(0), &vals[1..]))),
            "tolower" => Ok(Value::Str(s(0).to_lowercase())),
            "toupper" => Ok(Value::Str(s(0).to_uppercase())),
            "sin" => Ok(Value::Num(n(0).sin())),
            "cos" => Ok(Value::Num(n(0).cos())),
            "sqrt" => Ok(Value::Num(n(0).sqrt())),
            "exp" => Ok(Value::Num(n(0).exp())),
            "log" => Ok(Value::Num(n(0).ln())),
            "int" => Ok(Value::Num(n(0).trunc())),
            "rand" => {
                // xorshift64*
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                Ok(Value::Num((self.rng >> 11) as f64 / (1u64 << 53) as f64))
            }
            "srand" => {
                self.rng = if vals.is_empty() {
                    0x9E3779B97F4A7C15
                } else {
                    (n(0) as u64) | 1
                };
                Ok(Value::Num(0.0))
            }
            _ => Err(AwkError::Runtime(format!("unknown function {name}"))),
        }
    }

    fn exec_stmts(&mut self, stmts: &[Stmt]) -> Result<Flow, AwkError> {
        for st in stmts {
            match self.exec_stmt(st)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_stmt(&mut self, st: &Stmt) -> Result<Flow, AwkError> {
        match st {
            Stmt::Expr(e) => {
                self.eval(e)?;
                Ok(Flow::Normal)
            }
            Stmt::Print { args, redirect } => {
                let text = if args.is_empty() {
                    self.record.clone()
                } else {
                    let ofs = self
                        .vars
                        .get("OFS")
                        .map(|v| v.string())
                        .unwrap_or_else(|| " ".into());
                    let mut parts = Vec::new();
                    for a in args {
                        parts.push(self.eval(a)?.string());
                    }
                    parts.join(&ofs)
                };
                let ors = self
                    .vars
                    .get("ORS")
                    .map(|v| v.string())
                    .unwrap_or_else(|| "\n".into());
                self.emit(&format!("{text}{ors}"), redirect.as_deref())?;
                Ok(Flow::Normal)
            }
            Stmt::Printf {
                fmt,
                args,
                redirect,
            } => {
                let f = self.eval(fmt)?.string();
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.eval(a)?);
                }
                self.emit(&sprintf(&f, &vals), redirect.as_deref())?;
                Ok(Flow::Normal)
            }
            Stmt::If { cond, then, else_ } => {
                if self.eval(cond)?.truthy() {
                    self.exec_stmts(then)
                } else {
                    self.exec_stmts(else_)
                }
            }
            Stmt::While { cond, body } => {
                while self.eval(cond)?.truthy() {
                    match self.exec_stmts(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::ForIn { var, arr, body } => {
                let key = self.eval(arr)?.string();
                if let Some(map) = self.arrs.get(&key) {
                    let keys: Vec<String> = map.keys().cloned().collect();
                    for k in keys {
                        if k == "length" {
                            continue;
                        }
                        self.vars.insert(var.clone(), Value::Str(k));
                        match self.exec_stmts(body)? {
                            Flow::Normal | Flow::Continue => {}
                            Flow::Break => break,
                            other => return Ok(other),
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::For {
                init,
                cond,
                post,
                body,
            } => {
                if let Some(i) = init {
                    match self.exec_stmt(i)? {
                        Flow::Normal => {}
                        other => return Ok(other),
                    }
                }
                loop {
                    if let Some(c) = cond {
                        if !self.eval(c)?.truthy() {
                            break;
                        }
                    }
                    match self.exec_stmts(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        other => return Ok(other),
                    }
                    if let Some(p) = post {
                        match self.exec_stmt(p)? {
                            Flow::Normal => {}
                            other => return Ok(other),
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Next => Ok(Flow::Next),
            Stmt::NextFile => Ok(Flow::NextFile),
            Stmt::Exit(e) => {
                if let Some(x) = e {
                    let _ = self.eval(x)?;
                }
                self.exited = true;
                Ok(Flow::Exit)
            }
            Stmt::Delete { target, index } => {
                if let Expr::Var(name) = target {
                    if let Some(i) = index {
                        let ik = self.eval(i)?.string();
                        if let Some(m) = self.arrs.get_mut(name) {
                            m.remove(&ik);
                        }
                    } else {
                        self.arrs.remove(name);
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Block(b) => self.exec_stmts(b),
        }
    }

    fn emit(&mut self, text: &str, redirect: Option<&str>) -> Result<(), AwkError> {
        if let Some(r) = redirect {
            let (op, path) = r.split_at(1);
            let path = path.trim_start_matches('>');
            use std::fs::OpenOptions;
            use std::io::Write;
            let mut f = OpenOptions::new()
                .create(true)
                .append(op == ">")
                .write(true)
                .truncate(op == ">" && !r.starts_with(">>"))
                .open(path)
                .map_err(|e| AwkError::Runtime(format!("redirect {path}: {e}")))?;
            // truncate semantics for single > : reopen properly
            if op == ">" && !r.starts_with(">>") {
                f = std::fs::File::create(path)
                    .map_err(|e| AwkError::Runtime(format!("redirect {path}: {e}")))?;
            }
            f.write_all(text.as_bytes())
                .map_err(|e| AwkError::Runtime(format!("write {path}: {e}")))?;
        } else {
            self.out.push_str(text);
        }
        Ok(())
    }

    pub fn run(&mut self, prog: &Program) -> Result<(), AwkError> {
        self.exec_stmts(&prog.begin)?;
        let mut nr = 0u64;
        // range-pattern state
        let mut range_active: Vec<bool> = vec![false; prog.rules.len()];
        while !self.exited {
            let line = match self.input_lines.next() {
                Some(Ok(l)) => l,
                Some(Err(e)) => return Err(AwkError::Runtime(format!("read: {e}"))),
                None => break,
            };
            nr += 1;
            self.vars.insert("NR".into(), Value::Num(nr as f64));
            self.vars.insert("FNR".into(), Value::Num(nr as f64));
            self.record = line;
            self.split_fields();
            self.next_record = false;
            for (ri, rule) in prog.rules.iter().enumerate() {
                if self.exited || self.next_record {
                    break;
                }
                let fire = match &rule.pat {
                    None => true,
                    Some(Expr::Binary(BinOp::Comma, a, b)) => {
                        // range pattern a,b
                        if !range_active[ri] && self.eval(a)?.truthy() {
                            range_active[ri] = true;
                        }
                        if range_active[ri] {
                            if self.eval(b)?.truthy() {
                                range_active[ri] = false;
                            }
                            true
                        } else {
                            false
                        }
                    }
                    Some(p) => self.eval(p)?.truthy(),
                };
                if fire {
                    match self.exec_stmts(&rule.action)? {
                        Flow::Normal => {}
                        Flow::Next => {
                            self.next_record = true;
                            break;
                        }
                        Flow::NextFile => {
                            self.next_record = true;
                            break;
                        }
                        Flow::Exit => break,
                        Flow::Break | Flow::Continue => {
                            return Err(AwkError::Runtime("break/continue outside loop".into()));
                        }
                    }
                }
            }
        }
        match self.exec_stmts(&prog.end)? {
            Flow::Normal | Flow::Break | Flow::Continue => {}
            _ => {}
        }
        Ok(())
    }
}

enum Flow {
    Normal,
    Next,
    NextFile,
    Break,
    Continue,
    Exit,
}

/// Expand `&` and `\1`..`\9` in sub/gsub replacement.
fn expand_repl(repl: &str, matched: &str) -> String {
    // without capture-group access, & = whole match; \& = literal &
    let mut out = String::new();
    let mut chars = repl.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            out.push_str(matched);
        } else if c == '\\' {
            match chars.next() {
                Some('&') => out.push('&'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Minimal printf-style formatter for awk sprintf/printf.
pub fn sprintf(fmt: &str, args: &[Value]) -> String {
    let mut out = String::new();
    let mut ai = 0usize;
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        if chars.peek() == Some(&'%') {
            chars.next();
            out.push('%');
            continue;
        }
        // parse flags/width/precision
        let mut spec = String::from("%");
        while let Some(&p) = chars.peek() {
            if "-+ #0".contains(p) {
                spec.push(p);
                chars.next();
            } else {
                break;
            }
        }
        while let Some(&p) = chars.peek() {
            if p.is_ascii_digit() || p == '.' {
                spec.push(p);
                chars.next();
            } else {
                break;
            }
        }
        let conv = chars.next().unwrap_or('s');
        spec.push(conv);
        let arg = args.get(ai).cloned().unwrap_or(Value::Num(0.0));
        ai += 1;
        match conv {
            'd' | 'i' => {
                let width_prec = spec[1..spec.len() - 1].to_string();
                out.push_str(&format_int(arg.num() as i64, &width_prec));
            }
            'f' | 'F' => {
                let wp = spec[1..spec.len() - 1].to_string();
                let prec = wp
                    .split('.')
                    .nth(1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(6);
                let width = wp
                    .split('.')
                    .next()
                    .and_then(|s| s.trim_start_matches(['-', '+', ' ', '#', '0']).parse().ok())
                    .unwrap_or(0);
                let body = format!("{:.*}", prec, arg.num());
                out.push_str(&pad_num(&body, width, spec.contains('-')));
            }
            'e' | 'E' | 'g' | 'G' => {
                out.push_str(&format!("{}", arg.num()));
            }
            'c' => {
                let n = arg.num() as u32;
                if n == 0 {
                    out.push('\0');
                } else {
                    out.push(char::from_u32(n).unwrap_or('?'));
                }
            }
            's' => {
                let wp = spec[1..spec.len() - 1].to_string();
                let prec = wp.split('.').nth(1).and_then(|s| s.parse().ok());
                let width = wp
                    .split('.')
                    .next()
                    .and_then(|s| s.trim_start_matches(['-', '+', ' ', '#', '0']).parse().ok())
                    .unwrap_or(0);
                let mut body = arg.string();
                if let Some(p) = prec {
                    body = body.chars().take(p).collect();
                }
                if body.len() < width && !spec.contains('-') {
                    out.push_str(&" ".repeat(width - body.len()));
                }
                out.push_str(&body);
                if body.len() < width && spec.contains('-') {
                    out.push_str(&" ".repeat(width - body.len()));
                }
            }
            _ => {
                out.push('%');
                out.push(conv);
            }
        }
    }
    out
}

fn format_int(v: i64, _wp: &str) -> String {
    format!("{v}")
}

fn pad_num(body: &str, width: usize, left: bool) -> String {
    if body.len() >= width {
        return body.to_string();
    }
    let pad = " ".repeat(width - body.len());
    if left {
        format!("{body}{pad}")
    } else {
        format!("{pad}{body}")
    }
}

/// Parse and run an awk program over input lines.
pub fn run_program(src: &str, input: &str) -> Result<String, AwkError> {
    let mut lx = Lexer::new(src);
    let mut toks = Vec::new();
    let mut prev: Option<Tok> = None;
    while let Some(t) = lx.next(prev.as_ref())? {
        prev = Some(t.clone());
        toks.push(t);
    }
    let mut p = Parser { toks, pos: 0 };
    let prog = p.parse_program()?;
    let mut lines = input.lines().map(|l| Ok(l.to_string()));
    let mut vm = Vm::new(&mut lines);
    vm.run(&prog)?;
    Ok(vm.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_fields_aaa() {
        let out = run_program("{ print $2, $1 }", "john 30\nmary 25\n").unwrap();
        assert_eq!(out, "30 john\n25 mary\n");
    }

    #[test]
    fn pattern_match_aaa() {
        let out = run_program("/foo/ { print NR \": \" $0 }", "bar\nfoo x\nbaz\n").unwrap();
        assert_eq!(out, "2: foo x\n");
    }

    #[test]
    fn arithmetic_aaa() {
        let out = run_program("{ s += $1 } END { print s }", "1\n2\n3\n").unwrap();
        assert_eq!(out, "6\n");
    }

    #[test]
    fn begin_end_aaa() {
        let out = run_program(
            "BEGIN { print \"start\" } { print } END { print \"done\" }",
            "x\n",
        )
        .unwrap();
        assert_eq!(out, "start\nx\ndone\n");
    }

    #[test]
    fn regex_var_match_aaa() {
        let out = run_program("$2 ~ /^a/ { print $1 }", "x abc\ny bcd\nz a12\n").unwrap();
        assert_eq!(out, "x\nz\n");
    }

    #[test]
    fn if_while_aaa() {
        let out = run_program(
            "{ if ($1 > 2) print \"big\"; else print \"small\" }",
            "1\n5\n",
        )
        .unwrap();
        assert_eq!(out, "small\nbig\n");
    }

    #[test]
    fn builtins_aaa() {
        let out = run_program("{ print length($0), toupper($1) }", "ab cd\n").unwrap();
        assert_eq!(out, "5 AB\n");
    }

    #[test]
    fn sprintf_aaa() {
        let out = run_program("BEGIN { printf \"%s=%d\\n\", \"x\", 42 }", "").unwrap();
        assert_eq!(out, "x=42\n");
    }

    #[test]
    fn sub_gsub_aaa() {
        let out = run_program("{ gsub(/o/, \"0\"); print }", "foo boo\n").unwrap();
        assert_eq!(out, "f00 b00\n");
    }

    #[test]
    fn fs_split_aaa() {
        let out = run_program("BEGIN { FS=\":\" } { print $2 }", "a:b:c\n").unwrap();
        assert_eq!(out, "b\n");
    }
}
