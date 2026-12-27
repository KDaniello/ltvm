//! Which crate may use which. All of them live without foreign code, and those that
//! others build on without `std` too.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Result, command};

const CRATES: &[Crate] = &[
    Crate {
        name: "ltvm-cell",
        uses: &[],
        has_std: false,
    },
    Crate {
        name: "ltvm-asm",
        uses: &["ltvm-cell"],
        has_std: false,
    },
    Crate {
        name: "ltvm",
        uses: &["ltvm-cell", "ltvm-asm"],
        has_std: false,
    },
    Crate {
        name: "ltvm-lift",
        uses: &["ltvm", "ltvm-cell", "ltvm-asm"],
        has_std: false,
    },
    Crate {
        name: "ltvm-emit",
        uses: &["ltvm", "ltvm-cell", "ltvm-asm"],
        has_std: false,
    },
    Crate {
        name: "ltvm-opt",
        uses: &["ltvm", "ltvm-asm"],
        has_std: false,
    },
    // What a person starts.
    Crate {
        name: "ltvm-cli",
        uses: &[
            "ltvm",
            "ltvm-asm",
            "ltvm-cell",
            "ltvm-emit",
            "ltvm-lift",
            "ltvm-opt",
        ],
        has_std: true,
    },
    // Only tests may use it, and it reads files.
    Crate {
        name: "ltvm-fixtures",
        uses: &["ltvm", "ltvm-cell", "ltvm-asm", "ltvm-lift"],
        has_std: true,
    },
];

struct Crate {
    name: &'static str,
    uses: &'static [&'static str],
    /// Whether it may ask the system for anything.
    has_std: bool,
}

pub(crate) fn check(root: &Path) -> Result {
    let mut problems = Vec::new();
    for name in crates(root)? {
        let Some(row) = find_row(&name) else {
            problems.push(format!("{name}: is not in the table"));
            continue;
        };
        for dependency in dependencies(&name)? {
            if let Some(reason) = violation(row, &dependency) {
                problems.push(format!("{name} -> {dependency}: {reason}"));
            }
        }
        if !row.has_std {
            problems.extend(std_leaks(&root.join("crates").join(&name).join("src"))?);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn crates(root: &Path) -> Result<Vec<String>> {
    let mut names: Vec<String> = entries(&root.join("crates"))?
        .iter()
        .filter(|path| path.join("Cargo.toml").is_file())
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

fn dependencies(name: &str) -> Result<Vec<String>> {
    let output = command(&[
        "tree",
        "--package",
        name,
        "--edges",
        "normal,build",
        "--depth",
        "1",
        "--prefix",
        "none",
        "--format",
        "{p}",
        "--target",
        "all",
        "--all-features",
    ])
    .output()
    .map_err(|error| format!("cannot run cargo tree: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect())
}

fn violation(row: &Crate, dependency: &str) -> Option<&'static str> {
    if find_row(dependency).is_some() {
        (!row.uses.contains(&dependency)).then_some("the table has no such edge")
    } else {
        Some("foreign code is not allowed")
    }
}

fn find_row(name: &str) -> Option<&'static Crate> {
    CRATES.iter().find(|row| row.name == name)
}

/// The compiler holds `#![no_std]`; this holds the attribute itself.
fn std_leaks(source: &Path) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let door = source.join("lib.rs");
    if !read(&door)?.lines().any(|line| line == "#![no_std]") {
        problems.push(format!("{}: has no #![no_std]", door.display()));
    }
    let mut pending = vec![source.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(entries(&path)?);
        } else if path.extension().is_some_and(|kind| kind == "rs")
            && read(&path)?.contains("extern crate std")
        {
            problems.push(format!("{}: takes std back", path.display()));
        }
    }
    Ok(problems)
}

fn entries(directory: &Path) -> Result<Vec<PathBuf>> {
    fs::read_dir(directory)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect()
        })
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{find_row, violation};

    fn reason(name: &str, dependency: &str) -> Option<&'static str> {
        violation(find_row(name).expect("the table names it"), dependency)
    }

    #[test]
    fn an_edge_outside_the_table_is_refused() {
        assert!(reason("ltvm-lift", "ltvm-cell").is_none());
        assert!(reason("ltvm-asm", "ltvm-cell").is_none());
        assert!(reason("ltvm-cell", "ltvm-asm").is_some());
        assert!(reason("ltvm-asm", "ltvm").is_some());
        assert!(reason("ltvm-opt", "ltvm").is_none());
        assert!(reason("ltvm-opt", "ltvm-lift").is_some());
        assert!(reason("ltvm", "ltvm-opt").is_some());
        assert!(reason("ltvm-lift", "ltvm-fixtures").is_some());
    }

    #[test]
    fn foreign_code_is_refused() {
        assert!(reason("ltvm-cell", "sha2").is_some());
        assert!(reason("ltvm-opt", "serde").is_some());
    }
}
