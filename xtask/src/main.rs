mod rings;

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const USAGE: &str = "usage: cargo xtask <check | fmt | lint | test | rings>";

type Result<T = ()> = std::result::Result<T, String>;

#[expect(clippy::print_stderr, reason = "the message is all this tool says")]
fn main() -> ExitCode {
    let task = env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "check" => check(),
        "fmt" => fmt(),
        "lint" => lint(),
        "test" => test(),
        "rings" => rings::check(&root()),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result {
    fmt()?;
    lint()?;
    test()?;
    rings::check(&root())
}

fn fmt() -> Result {
    cargo(&["fmt", "--all", "--check"])
}

fn lint() -> Result {
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--",
        "-D",
        "warnings",
    ])
}

fn test() -> Result {
    cargo(&[
        "test",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--quiet",
    ])
}

fn cargo(args: &[&str]) -> Result {
    let status = command(args)
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("failed: cargo {}", args.join(" ")))
    }
}

#[expect(clippy::disallowed_methods, reason = "cargo names itself in CARGO")]
fn command(args: &[&str]) -> Command {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(args).current_dir(root());
    command
}

fn root() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.parent().unwrap_or(xtask).to_path_buf()
}
