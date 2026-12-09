//! Restricted pipelines for hosts that supply their own command registry and filesystem.
//! All stage names and redirects are checked before the first host callback.
//! Enable the `bash` feature for the separate stateful Brush execution profile.
#[cfg(feature = "bash")]
pub mod brush_compat;
#[cfg(feature = "bash")]
pub mod shell;

use std::{future::Future, io};

/// Resource and identity decisions stay with the host. The engine only moves its
/// buffers between stages. No command has an implicit host-process fallback.
pub trait PipelineHost: Sync {
    type Buffer: Default + Send;
    type Error: From<io::Error> + From<ShellDenied>;

    fn command(
        &self,
        name: &str,
        args: &[String],
        stdin: Self::Buffer,
    ) -> impl Future<Output = Result<Self::Buffer, Self::Error>> + Send;
    fn redirect(
        &self,
        path: &str,
        bytes: Self::Buffer,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

struct Stage {
    name: String,
    args: Vec<String>,
}

/// With an explicit grant list, redirects are denied and every command needs a grant.
/// Without a list, only the host's registered commands and filesystem are reachable.
pub async fn run_pipeline<H: PipelineHost>(
    host: &H,
    command: &str,
    grants: Option<&[String]>,
) -> Result<(H::Buffer, Option<String>), H::Error> {
    let (stages, redirect) = parse(command)?;
    if let Some(allowed) = grants {
        if redirect.is_some() {
            return Err(ShellDenied("output redirection".into()).into());
        }
        for stage in &stages {
            if !allowed.contains(&stage.name) {
                return Err(ShellDenied(stage.name.clone()).into());
            }
        }
    }
    let mut stdout = H::Buffer::default();
    for stage in stages {
        stdout = host.command(&stage.name, &stage.args, stdout).await?;
    }
    if let Some(path) = redirect.as_deref() {
        host.redirect(path, stdout).await?;
        stdout = H::Buffer::default();
    }
    Ok((stdout, redirect))
}

#[derive(Debug)]
pub struct ShellDenied(String);

impl std::fmt::Display for ShellDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "workspace did not grant {}", self.0)
    }
}

impl std::error::Error for ShellDenied {}

#[derive(PartialEq)]
enum Token {
    Word(String),
    Pipe,
    Redirect,
}

fn parse(cmdline: &str) -> io::Result<(Vec<Stage>, Option<String>)> {
    let mut tokens = tokenize(cmdline)?;
    let redirect = match tokens.as_slice() {
        [.., Token::Redirect, Token::Word(p)] if !p.is_empty() => Some(p.clone()),
        _ => None,
    };
    if redirect.is_some() {
        tokens.truncate(tokens.len() - 2);
    }
    let mut stages = Vec::new();
    for piece in tokens.split(|t| *t == Token::Pipe) {
        let (name, args) = piece
            .split_first()
            .ok_or_else(|| syntax_error("agentvfs: empty pipeline stage"))?;
        let word = |t: &Token| match t {
            Token::Word(s) => Ok(s.clone()),
            _ => Err(syntax_error(
                "agentvfs: expected a word; only one trailing redirect is supported",
            )),
        };
        stages.push(Stage {
            name: word(name)?,
            args: args.iter().map(word).collect::<io::Result<_>>()?,
        });
    }
    Ok((stages, redirect))
}

fn tokenize(s: &str) -> io::Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in s.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(ch);
                started = true;
            }
            (None, c) if c.is_whitespace() || c == '|' || c == '>' => {
                if started {
                    tokens.push(Token::Word(std::mem::take(&mut cur)));
                    started = false;
                }
                match c {
                    '|' => tokens.push(Token::Pipe),
                    '>' => tokens.push(Token::Redirect),
                    _ => {}
                }
            }
            (None, c) => {
                cur.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(syntax_error("agentvfs: unterminated quote"));
    }
    if started {
        tokens.push(Token::Word(cur));
    }
    Ok(tokens)
}

fn syntax_error(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests;
