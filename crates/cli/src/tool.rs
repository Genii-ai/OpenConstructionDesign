// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `ddc tool <name> <json> [--project in.ddc] [--out out.ddc]`: one tool of the assistant's
//! catalog (the ones MCP offers) on a project, no window and no model. A read prints its
//! answer; a write is queued and, with `--out`, applied to a copy as one undo step and saved.

use std::ffi::OsString;
use std::path::PathBuf;

use ddc_app::ai::headless::call_tool;
use serde_json::{json, Value};

use crate::{EXIT_FAILED, EXIT_OK, LOG_SCHEMA};

#[derive(Clone, Debug, PartialEq)]
pub struct ToolArgs {
    pub name: String,
    pub args: Value,
    pub project: Option<PathBuf>,
    pub out: Option<PathBuf>,
}

/// `rest` is what follows `tool`; gives the arguments, `--json` and `--quiet`.
pub fn parse(rest: &[OsString]) -> Result<(ToolArgs, bool, bool, bool), String> {
    let (mut json, mut quiet, mut force) = (false, false, false);
    let (mut project, mut out) = (None, None);
    let mut pos: Vec<String> = vec![];
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let a = a.to_string_lossy().into_owned();
        match a.as_str() {
            "--json" => json = true,
            "--quiet" | "-q" => quiet = true,
            "--force" | "--overwrite" => force = true,
            "--project" => {
                project = Some(PathBuf::from(it.next().ok_or("--project needs a file")?))
            }
            "--out" | "-o" => out = Some(PathBuf::from(it.next().ok_or("--out needs a file")?)),
            s if s.starts_with("--") => return Err(format!("tool: unknown option {s}")),
            _ => pos.push(a),
        }
    }
    let name = pos.first().cloned().ok_or("tool: missing the tool name")?;
    if pos.len() > 2 {
        return Err("tool: too many arguments; quote the JSON".into());
    }
    let text = match pos.get(1) {
        None => "{}".to_string(),
        Some(t) => match t.strip_prefix('@') {
            Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
            None => t.clone(),
        },
    };
    let args: Value = serde_json::from_str(&text)
        .map_err(|e| format!("tool: the arguments are not JSON: {e}"))?;
    if !args.is_object() {
        return Err("tool: the arguments must be a JSON object".into());
    }
    if let Some(o) = &out {
        if let Some(p) = &project {
            if crate::export::same_file(o, p) {
                return Err("tool: --out must differ from --project".into());
            }
        }
        crate::export::check_new(o, &[], force)?;
    }
    Ok((
        ToolArgs {
            name,
            args,
            project,
            out,
        },
        json,
        quiet,
        force,
    ))
}

pub fn run(a: &ToolArgs, json_out: bool, _quiet: bool) -> (String, i32) {
    let r = call_tool(a.project.as_deref(), a.out.as_deref(), &a.name, &a.args);
    let code = if r.is_error { EXIT_FAILED } else { EXIT_OK };
    if json_out {
        let result =
            serde_json::from_str::<Value>(&r.text).unwrap_or(Value::String(r.text.clone()));
        let v = json!({
            "schema": LOG_SCHEMA, "command": "tool", "exit": code, "tool": a.name,
            "error": r.is_error, "result": result, "queued": r.items, "saved": r.saved,
            "out": a.out.as_ref().filter(|_| r.saved).map(|o| o.to_string_lossy().into_owned()),
        });
        return (v.to_string(), code);
    }
    let mut s = if r.is_error {
        format!("error: {}\n", r.text)
    } else {
        format!("{}\n", r.text)
    };
    if r.items > 0 && !r.is_error {
        match (&a.out, r.saved) {
            (Some(o), true) => {
                s += &format!("applied {} item(s), saved {}\n", r.items, o.display())
            }
            _ => {
                s += &format!(
                    "queued {} item(s); pass --out <file> to apply and save\n",
                    r.items
                )
            }
        }
    }
    (s, code)
}
