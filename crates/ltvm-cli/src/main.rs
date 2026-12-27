//! LTVM at the command line.
//!
//! What it has to tell goes to the standard output, and why it could not do
//! something to the error output. It ends with 0, with 1 if the work failed, and
//! with 2 if it was not told what to do.

#![forbid(unsafe_code)]

mod request;
mod work;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

use request::Request;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let request = match Request::parse(&arguments) {
        Ok(request) => request,
        Err(message) => return tell(&mut io::stderr(), &message, 2),
    };
    match work::run(&request) {
        Ok(text) => tell(&mut io::stdout(), &text, 0),
        Err(message) => tell(&mut io::stderr(), &message, 1),
    }
}

/// Whoever reads the output may be gone already, as `head` is after a few lines. That
/// is no failure of the work.
fn tell(out: &mut impl Write, text: &str, code: u8) -> ExitCode {
    match writeln!(out, "{}", text.trim_end()) {
        Ok(()) => ExitCode::from(code),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}
