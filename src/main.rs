mod continuations;
mod generate;
mod mesh;
#[cfg(target_os = "macos")]
mod panel;
#[cfg(any(target_os = "macos", test))]
mod remote;

use anyhow::Result;
use continuations::Continuations;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

fn main() -> Result<()> {
    let kind = match std::env::args().nth(1).as_deref() {
        Some("--usage") => "usage",
        Some("--list") => "list",
        Some("--stdio") => {
            println!("\nREDRIVE/1");
            return worker();
        }
        Some("--worker") => return worker(),
        #[cfg(target_os = "macos")]
        _ => return panel::run(),
        #[cfg(not(target_os = "macos"))]
        _ => return worker(),
    };
    let request = json!({"type":kind});
    #[cfg(target_os = "macos")]
    let response = remote::Remote::connect()?.request(request)?;
    #[cfg(not(target_os = "macos"))]
    let response = dispatch(request, &mut None)?;
    if let Some(error) = response.get("error").and_then(Value::as_str) {
        anyhow::bail!("{error}");
    }
    println!("{response}");
    Ok(())
}

fn dispatch(mut request: Value, queue: &mut Option<Result<Continuations>>) -> Result<Value> {
    let deepen = match request["type"].as_str() {
        Some("usage") => return Continuations::usage(),
        Some("list" | "send") => return mesh::handle(request),
        Some("deepen") => request["id"].take(),
        Some("refresh") => Value::Null,
        _ => anyhow::bail!("Unknown request type"),
    };
    let mut response = mesh::handle(request)?;
    if let Some(items) = response.get_mut("items").and_then(Value::as_array_mut) {
        let updated = queue
            .get_or_insert_with(Continuations::open)
            .as_mut()
            .is_ok_and(|q| q.update(items, deepen.as_str()).is_ok());
        if !updated {
            for item in items {
                item["state"] = json!("error");
            }
        }
    }
    Ok(response)
}

fn worker() -> Result<()> {
    let mut queue = None;
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let kind = request["type"].clone();
        let response = dispatch(request, &mut queue)
            .unwrap_or_else(|e| json!({"error":format!("{e:#}"),"requestType":kind}));
        writeln!(io::stdout(), "{response}")?;
    }
    Ok(())
}
