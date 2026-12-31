use serde_json::Value;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn worker_keeps_serving_after_errors() {
    let home = std::env::temp_dir().join(format!("redrive-worker-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_redrive"));
        cmd.env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        cmd
    };
    #[cfg(not(target_os = "macos"))]
    {
        let list = command().arg("--list").output().unwrap();
        assert!(!list.status.success());
        assert!(!home.join("Library").exists());
        let usage = command().arg("--usage").output().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&usage.stdout).unwrap()["measured_calls"],
            0
        );
    }
    let mut child = command().arg("--worker").spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"type\":\"unknown\"}\n{\"type\":\"list\"}\n{\"type\":\"usage\"}\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    fs::remove_dir_all(home).unwrap();
    assert!(output.status.success());
    let rows: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["requestType"], "unknown");
    assert!(rows[1]["error"].is_string());
    assert_eq!(rows[2]["measured_calls"], 0);
}
