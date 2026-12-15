// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! sigmaos-awk — AWK pattern-action language.

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use sigmaos_awk::{run_program, AwkError};

const USAGE: &str = "usage: sigmaos-awk [options] 'program' [file...]\n\
         \x20 options:\n\
         \x20  -F SEP    input field separator (default: whitespace)\n\
         \x20  -v K=V    assign variable before BEGIN\n\
         \x20  -f FILE   read program from FILE\n\
         \x20  (no files: read stdin)";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut fs_sep: Option<String> = None;
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut prog_src: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-F" => {
                i += 1;
                fs_sep = args.get(i).cloned();
            }
            "-v" => {
                i += 1;
                if let Some(kv) = args.get(i) {
                    if let Some((k, v)) = kv.split_once('=') {
                        vars.push((k.to_string(), v.to_string()));
                    }
                }
            }
            "-f" => {
                i += 1;
                match args.get(i) {
                    Some(f) => match fs::read_to_string(f) {
                        Ok(s) => prog_src = Some(s),
                        Err(e) => {
                            eprintln!("sigmaos-awk: {f}: {e}");
                            return ExitCode::FAILURE;
                        }
                    },
                    None => usage(),
                }
            }
            "-h" | "--help" => help(),
            a if a.starts_with("-F") && a.len() > 2 => fs_sep = Some(a[2..].to_string()),
            a if prog_src.is_none() && !a.starts_with('-') => prog_src = Some(a.to_string()),
            a if !a.starts_with('-') => files.push(a.to_string()),
            _ => usage(),
        }
        i += 1;
    }
    let Some(mut src) = prog_src else { usage() };
    // inject -F and -v assignments into BEGIN
    let mut prelude = String::new();
    if let Some(f) = fs_sep {
        prelude.push_str(&format!(
            "BEGIN {{ FS = \"{}\"; }}\n",
            f.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    for (k, v) in vars {
        prelude.push_str(&format!(
            "BEGIN {{ {k} = \"{}\"; }}\n",
            v.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    src = format!("{prelude}{src}");

    // gather input
    let mut input = String::new();
    if files.is_empty() {
        if io::stdin().read_to_string(&mut input).is_err() {
            return ExitCode::FAILURE;
        }
    } else {
        for f in &files {
            match fs::read_to_string(f) {
                Ok(s) => {
                    input.push_str(&s);
                    if !s.ends_with('\n') {
                        input.push('\n');
                    }
                }
                Err(e) => {
                    eprintln!("sigmaos-awk: {f}: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    match run_program(&src, &input) {
        Ok(out) => {
            let stdout = io::stdout();
            let mut w = io::BufWriter::new(stdout.lock());
            let _ = w.write_all(out.as_bytes());
            let _ = w.flush();
            ExitCode::SUCCESS
        }
        Err(AwkError::Parse(m)) => {
            eprintln!("sigmaos-awk: {m}");
            ExitCode::FAILURE
        }
        Err(AwkError::Runtime(m)) => {
            eprintln!("sigmaos-awk: {m}");
            ExitCode::FAILURE
        }
    }
}
