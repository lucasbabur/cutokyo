//! Real connections to local servers: shell scripts over stdio, sockets over HTTP.
use std::{
    fs,
    io::{Read, Write},
    net::{Shutdown, TcpListener},
    path::Path,
};

use serde_json::{Value, json};

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn roots(home: &Path) -> InventoryRoots {
    InventoryRoots {
        claude: home.join(".claude"),
        codex: home.join(".codex"),
        opencode: home.join(".config/opencode"),
        antigravity: home.join(".gemini/config"),
        opencode_config: None,
        opencode_global: None,
        projects: Vec::new(),
        claude_mcp_config: None,
        home: home.to_owned(),
    }
}

fn home() -> Result<(tempfile::TempDir, std::path::PathBuf), std::io::Error> {
    let directory = tempfile::tempdir()?;
    let home = directory.path().to_owned();
    Ok((directory, home))
}

fn servers(path: &Path, servers: &Value) -> TestResult {
    fs::write(path, json!({ "mcpServers": servers }).to_string())?;
    Ok(())
}

/// Answers every request with `response` and returns the server's URL.
fn http_server(response: &'static str) -> Result<String, std::io::Error> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/mcp", listener.local_addr()?);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = [0_u8; 8192];
            let _read = stream.read(&mut request);
            let _written = stream.write_all(response.as_bytes());
            // Closing with unread input resets the connection and can lose the answer.
            let _shut = stream.shutdown(Shutdown::Write);
            let _limited = stream.set_read_timeout(Some(Duration::from_secs(1)));
            while matches!(stream.read(&mut request), Ok(1..)) {}
        }
    });
    Ok(url)
}

fn by_name<'a>(checks: &'a [McpCheck], name: &str) -> Result<&'a McpCheck, String> {
    checks
        .iter()
        .find(|check| check.name == name)
        .ok_or_else(|| format!("{name} was not checked"))
}

#[test]
fn remote_servers_are_told_apart_without_repeating_what_they_said() -> TestResult {
    let (_directory, home) = home()?;
    let challenge = http_server(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )?;
    let refused = http_server(
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 11\r\nConnection: close\r\n\r\nleaky token",
    )?;
    let missing = http_server(
        "HTTP/1.1 404 Not Found\r\nContent-Length: 11\r\nConnection: close\r\n\r\nleaky token",
    )?;
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        format!("http://{}/mcp", listener.local_addr()?)
    };
    servers(
        &home.join(".claude.json"),
        &json!({
            "challenge": {"type": "http", "url": challenge},
            "refused": {"type": "http", "url": refused, "headers": {"Authorization": "Bearer secret"}},
            "missing": {"type": "http", "url": missing},
            "closed": {"type": "http", "url": closed},
            "unset": {"type": "http", "url": "https://example.invalid/${CUTOKYO_TEST_UNSET_VARIABLE}"},
            "old": {"type": "sse", "url": "https://example.invalid"},
        }),
    )?;
    let checks = check(&roots(&home), &McpCheckTarget::User)?;
    let result = |name: &str| -> Result<(McpStatus, String), String> {
        let check = by_name(&checks, name)?;
        Ok((check.status, check.detail.clone().unwrap_or_default()))
    };
    let login = (McpStatus::LoginRequired, "It wants a login".to_owned());
    assert_eq!(result("challenge")?, login);
    assert_eq!(result("refused")?, login);
    assert_eq!(
        result("missing")?,
        (McpStatus::Down, "It answered HTTP 404".to_owned())
    );
    assert_eq!(
        result("closed")?,
        (McpStatus::Down, "Nothing answers at its address".to_owned())
    );
    assert_eq!(
        result("unset")?,
        (
            McpStatus::Unknown,
            "CUTOKYO_TEST_UNSET_VARIABLE is not set for Cutokyo".to_owned()
        )
    );
    assert_eq!(result("old")?.0, McpStatus::Unknown);
    let report = serde_json::to_string(&checks)?;
    assert!(!report.contains("secret") && !report.contains("leaky"));
    Ok(())
}

/// A minimal MCP server that also records each start.
#[cfg(unix)]
const SERVER: &str = r#"echo start >> "$STARTS"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"a","inputSchema":{"type":"object"}},{"name":"b","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"no"}}\n' "$id" ;;
  esac
done"#;

#[cfg(unix)]
#[test]
fn a_shared_server_starts_once_and_a_project_one_only_when_named() -> TestResult {
    let (_directory, home) = home()?;
    let starts = |name: &str| home.join(name);
    let server =
        |log: &Path| json!({"command": "sh", "args": ["-c", SERVER], "env": {"STARTS": log}});
    let shared = server(&starts("shared"));
    // The same server in Claude's own file, in its extra file and in Antigravity.
    servers(
        &home.join(".claude.json"),
        &json!({"shared": shared, "gone": {"command": "cutokyo-no-such-command"}, "quits": {"command": "true"}}),
    )?;
    let extra = home.join("extra.json");
    servers(&extra, &json!({"launcher": shared}))?;
    fs::create_dir_all(home.join(".gemini/config"))?;
    servers(
        &home.join(".gemini/config/mcp_config.json"),
        &json!({"shared": shared}),
    )?;
    let project = home.join("project");
    fs::create_dir_all(&project)?;
    servers(
        &project.join(".mcp.json"),
        &json!({"from-repo": server(&starts("project-starts"))}),
    )?;
    let roots = InventoryRoots {
        projects: vec![project],
        ..roots(&home)
    }
    .with_claude_mcp_config(Some("~/extra.json"));

    let checks = check(&roots, &McpCheckTarget::User)?;
    let up = checks
        .iter()
        .filter(|check| check.status == McpStatus::Up && check.tools == Some(2))
        .count();
    assert_eq!(up, 3, "{checks:?}");
    assert_eq!(fs::read_to_string(starts("shared"))?, "start\n");
    assert_eq!(
        by_name(&checks, "gone")?.detail.as_deref(),
        Some("Cutokyo cannot find the command cutokyo-no-such-command")
    );
    assert_eq!(by_name(&checks, "quits")?.status, McpStatus::Down);
    assert!(by_name(&checks, "from-repo").is_err());
    assert!(!starts("project-starts").exists());

    let id = super::super::discover(&roots)?
        .items
        .into_iter()
        .find(|item| item.name == "from-repo")
        .ok_or("project server is not listed")?
        .id;
    let named = check(&roots, &McpCheckTarget::Item(id))?;
    assert_eq!(named[0].status, McpStatus::Up);
    assert!(check(&roots, &McpCheckTarget::Item("inventory:none".to_owned())).is_err());
    Ok(())
}

#[test]
fn a_missing_claude_mcp_file_is_reported() -> TestResult {
    let (_directory, home) = home()?;
    let live = super::super::discover(
        &roots(&home).with_claude_mcp_config(Some(&home.join("none.json").to_string_lossy())),
    )?;
    assert!(
        live.notices
            .iter()
            .any(|notice| notice.contains("the Claude MCP file is missing"))
    );
    Ok(())
}
