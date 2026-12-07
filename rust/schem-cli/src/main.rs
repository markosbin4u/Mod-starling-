//! `schem-cli` — game-independent schematic inspector, material list & converter.
//!
//!   schem-cli report <file> [--json] [--out-json PATH] [--out-md PATH] [--no-fluids] [--no-layers]
//!   schem-cli inspect <file>
//!   schem-cli roundtrip <input> <output.litematic>

#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use schem_core::formats;
use schem_core::report::{self, ReportOptions};

const USAGE: &str = "\
schem-cli — schematic materials & layer reports (Litematica / Sponge / structure NBT / MCEdit)

USAGE:
  schem-cli report <file> [--json] [--out-json PATH] [--out-md PATH] [--no-fluids] [--no-layers] [--pure-inflate]
  schem-cli inspect <file>
  schem-cli roundtrip <input> <output.litematic>

OUTPUT:
  Canonical JSON (`schem.report.v1`) is byte-for-byte identical to `tools/schem.py`.
  `--pure-inflate` forces the dependency-free `schem_core::inflate` backend used in `.smod` builds.";

fn run(args: &[String]) -> Result<String, String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err(USAGE.into());
    };
    match cmd {
        "-h" | "--help" | "help" => Ok(USAGE.to_string()),
        "report" => cmd_report(&args[1..]),
        "inspect" => cmd_inspect(&args[1..]),
        "roundtrip" => cmd_roundtrip(&args[1..]),
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

fn read_input(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn write_output(path: &str, text: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{path}: {e}"))
}

fn cmd_report(args: &[String]) -> Result<String, String> {
    let mut input: Option<&str> = None;
    let mut opts = ReportOptions::default();
    let mut stdout_json = false;
    let mut pure_inflate = false;
    let mut out_json: Option<&str> = None;
    let mut out_md: Option<&str> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => stdout_json = true,
            "--pure-inflate" => pure_inflate = true,
            "--no-fluids" => opts.include_fluids = false,
            "--no-layers" => opts.include_layers = false,
            "--out-json" => {
                i += 1;
                out_json = Some(args.get(i).ok_or("--out-json needs a path")?.as_str());
            }
            "--out-md" => {
                i += 1;
                out_md = Some(args.get(i).ok_or("--out-md needs a path")?.as_str());
            }
            flag if flag.starts_with('-') => return Err(format!("unknown flag {flag}\n\n{USAGE}")),
            path => {
                if input.replace(path).is_some() {
                    return Err("report takes exactly one input file".into());
                }
            }
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("report needs an input file\n\n{USAGE}"))?;
    let bytes = read_input(input)?;
    let (json, mut md) = if pure_inflate {
        report::analyze_bytes_pure(&bytes, opts)?
    } else {
        report::analyze_bytes(&bytes, opts)?
    };
    md = format!("<!-- Source: `{input}` -->\n\n{md}");

    if let Some(path) = out_json {
        write_output(path, &(json.clone() + "\n"))?;
    }
    if let Some(path) = out_md {
        write_output(path, &md)?;
    }
    if stdout_json {
        Ok(json)
    } else {
        Ok(md.trim_end().to_string())
    }
}

fn cmd_inspect(args: &[String]) -> Result<String, String> {
    if args.len() != 1 {
        return Err(format!("inspect takes one file\n\n{USAGE}"));
    }
    let bytes = read_input(&args[0])?;
    let s = formats::summary(&bytes)?;
    Ok(format!(
        "Name:    {}\nAuthor:  {}\nFormat:  {}\nSize:    {} x {} x {}\nBlocks:  {}\nRegions: {}",
        if s.name.is_empty() { "Unnamed" } else { s.name.as_str() },
        if s.author.is_empty() { "—" } else { s.author.as_str() },
        s.format.name(),
        s.size[0],
        s.size[1],
        s.size[2],
        s.blocks,
        s.regions,
    ))
}

fn cmd_roundtrip(args: &[String]) -> Result<String, String> {
    if args.len() != 2 {
        return Err(format!("roundtrip takes <input> <output.litematic>\n\n{USAGE}"));
    }
    let bytes = read_input(&args[0])?;
    let (schematic, format) = formats::load(&bytes)?;
    let out = schematic.to_bytes();
    if let Some(parent) = Path::new(&args[1]).parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(&args[1], &out).map_err(|e| format!("{}: {e}", args[1]))?;
    Ok(format!(
        "wrote {} ({} bytes, from {}, {} non-air blocks)",
        args[1],
        out.len(),
        format.name(),
        schematic.block_count()
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}
