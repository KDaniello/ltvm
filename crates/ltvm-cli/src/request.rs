//! What the arguments ask for.

use std::path::PathBuf;

use ltvm_asm::Version;

const USAGE: &str = "\
usage:
  ltvm show CONTRACT.boc [--types]                   the IR of a contract
  ltvm check MODULE.txt                              what is wrong with a text of IR
  ltvm build MODULE.txt OUT.boc                      a text of IR to bytecode
  ltvm optimize IN.boc OUT.boc [--version NUMBER]    the same contract for less gas";

/// The version of the machine that the network runs.
const NOW: Version = Version(13);

/// One thing to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Show {
        contract: PathBuf,
        kinds: Kinds,
    },
    Check {
        module: PathBuf,
    },
    Build {
        module: PathBuf,
        to: PathBuf,
    },
    Optimize {
        contract: PathBuf,
        to: PathBuf,
        version: Version,
    },
    Help,
}

/// Whether the type of every value is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kinds {
    Told,
    Untold,
}

impl Request {
    /// Gives the reason and the usage if nothing can be made of them.
    pub(crate) fn parse(arguments: &[String]) -> Result<Self, String> {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let request = match words.as_slice() {
            ["show", contract] => Self::Show {
                contract: contract.into(),
                kinds: Kinds::Untold,
            },
            ["show", contract, "--types"] | ["show", "--types", contract] => Self::Show {
                contract: contract.into(),
                kinds: Kinds::Told,
            },
            ["check", module] => Self::Check {
                module: module.into(),
            },
            ["build", module, to] => Self::Build {
                module: module.into(),
                to: to.into(),
            },
            ["optimize", contract, to] => Self::Optimize {
                contract: contract.into(),
                to: to.into(),
                version: NOW,
            },
            ["optimize", contract, to, "--version", number]
            | ["optimize", "--version", number, contract, to] => Self::Optimize {
                contract: contract.into(),
                to: to.into(),
                version: version(number)?,
            },
            ["help" | "--help" | "-h"] => Self::Help,
            [] => return Err(USAGE.to_owned()),
            _ => return Err(format!("`{}` is not understood\n{USAGE}", words.join(" "))),
        };
        Ok(request)
    }
}

pub(crate) fn usage() -> String {
    USAGE.to_owned()
}

fn version(number: &str) -> Result<Version, String> {
    let version = number.parse().map(Version);
    version.map_err(|_| format!("a version is a number up to 255, and `{number}` is not\n{USAGE}"))
}
