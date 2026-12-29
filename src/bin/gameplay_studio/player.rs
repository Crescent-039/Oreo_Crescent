//! One request on stdin. A match emits a startup receipt and then its result.
//! No network listener, project editor, arbitrary executable or test protocol.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(unused_crate_dependencies)]
#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code, unused_imports)]
mod project;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    use anyhow::{Context, ensure};
    use std::io::{Read, Write};
    let result = (|| -> anyhow::Result<serde_json::Value> {
        let mut args = std::env::args_os().skip(1);
        ensure!(
            args.next().as_deref() == Some(std::ffi::OsStr::new("--campaign")),
            "expected --campaign"
        );
        let name = args.next().context("missing campaign name")?;
        ensure!(args.next().is_none(), "unexpected argument");
        let mut input = Vec::new();
        std::io::stdin().take(4097).read_to_end(&mut input)?;
        ensure!(input.len() <= 4096, "player request exceeds limit");
        let exe = std::env::current_exe()?.canonicalize()?;
        project::forge::flow::player::request(
            exe.parent().context("missing installation")?,
            name.to_str().context("invalid campaign name")?,
            &serde_json::from_slice(&input)?,
        )
    })();
    let (code, reply) = match result {
        Ok(value) => (std::process::ExitCode::SUCCESS, value),
        Err(e) => (
            std::process::ExitCode::FAILURE,
            serde_json::json!({"error": format!("{e:#}").chars().take(600).collect::<String>()}),
        ),
    };
    // The match can finish normally after the launcher has been closed.
    let _ = writeln!(std::io::stdout().lock(), "{reply}");
    code
}

#[cfg(target_arch = "wasm32")]
fn main() {}
