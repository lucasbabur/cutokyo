//! Live MCP check: connects to configured servers once, when the person asks.
//!
//! It starts the same command or opens the same URL the agent would, lists the tools and
//! disconnects. Details name a cause and never repeat a value, header or server message.
//! Agents keep their own OAuth logins; those are not read, so a server that asks for one
//! is reported as wanting a login, not as broken.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use reqwest::header::{HeaderName, HeaderValue};
use rmcp::{
    ServiceExt,
    service::ClientInitializeError,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::{StreamableHttpClientTransportConfig, StreamableHttpError},
    },
};
use serde::Serialize;

use super::{
    Entry, InventoryResult, InventoryRoots, LiveInventoryItem, discover_entries,
    mcp_convert::{Connection, connection},
    snapshot, source_value,
};

/// Longest wait for one server; a first `npx` run downloads its package.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Servers checked at once.
const PARALLEL: usize = 8;

/// Which servers to check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum McpCheckTarget {
    /// Every enabled server in the person's own configuration. Servers a project
    /// defines are left out, because they run commands that came with a repository.
    User,
    /// One server by inventory ID, wherever it is defined.
    Item(String),
}

/// Whether a server answered.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpStatus {
    /// It connected and listed its tools.
    Up,
    /// It answered, but wants a login or rejects the configured credential.
    LoginRequired,
    /// It did not connect.
    Down,
    /// Cutokyo cannot reach it the way the agent does.
    Unknown,
}

/// Result of checking one server.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCheck {
    /// Inventory ID of the installation.
    pub item_id: String,
    /// Server name.
    pub name: String,
    /// Agents that use this installation.
    pub harnesses: Vec<cutokyo_domain::Harness>,
    /// Outcome.
    pub status: McpStatus,
    /// Cause when it is not up; never a credential, header or server message.
    pub detail: Option<String>,
    /// Tools it listed, when up.
    pub tools: Option<usize>,
}

#[derive(Clone)]
struct Outcome {
    status: McpStatus,
    detail: Option<String>,
    tools: Option<usize>,
}

impl Outcome {
    fn new(status: McpStatus, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: Some(detail.into()),
            tools: None,
        }
    }
    fn up(tools: usize) -> Self {
        Self {
            status: McpStatus::Up,
            detail: None,
            tools: Some(tools),
        }
    }
}

/// Connects to the selected servers and waits for every answer.
///
/// # Errors
/// Fails when the configuration cannot be read or the item is not an MCP server.
pub(crate) fn check(
    roots: &InventoryRoots,
    target: &McpCheckTarget,
) -> InventoryResult<Vec<McpCheck>> {
    let servers = discover_entries(roots)?
        .0
        .into_iter()
        .filter(|entry| entry.item.kind == "mcp");
    let selected = match target {
        McpCheckTarget::User => servers
            .filter(|entry| entry.project.is_none() && entry.item.state != "disabled")
            .collect(),
        McpCheckTarget::Item(id) => {
            let found = servers
                .filter(|entry| entry.item.id == *id)
                .collect::<Vec<_>>();
            if found.is_empty() {
                return Err("This MCP server is no longer installed. Refresh the list.".into());
            }
            found
        }
    };
    let runtime = tokio::runtime::Runtime::new().map_err(|_| "The check could not start")?;
    Ok(runtime.block_on(check_all(selected)))
}

/// Checks each distinct connection once; agents that share one share its result.
async fn check_all(entries: Vec<Entry>) -> Vec<McpCheck> {
    let mut connections = Vec::<(Connection, Option<PathBuf>)>::new();
    let mut planned = Vec::<(LiveInventoryItem, Result<usize, String>)>::new();
    for entry in entries {
        let target = snapshot(&entry)
            .and_then(|source| source_value(&entry, &source))
            .and_then(|node| connection(entry.harness, &node, &|name| std::env::var(name).ok()))
            .map(|found| {
                let key = (found, entry.project.clone());
                connections
                    .iter()
                    .position(|known| *known == key)
                    .unwrap_or_else(|| {
                        connections.push(key);
                        connections.len() - 1
                    })
            });
        planned.push((entry.item, target));
    }
    let permits = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
    let tasks = connections
        .into_iter()
        .map(|(target, project)| {
            let permits = Arc::clone(&permits);
            tokio::spawn(async move {
                let _permit = permits.acquire_owned().await;
                tokio::time::timeout(TIMEOUT, connect(target, project))
                    .await
                    .unwrap_or_else(|_| {
                        Outcome::new(
                            McpStatus::Down,
                            format!("No answer in {} seconds", TIMEOUT.as_secs()),
                        )
                    })
            })
        })
        .collect::<Vec<_>>();
    let mut outcomes = Vec::new();
    for task in tasks {
        outcomes.push(
            task.await
                .unwrap_or_else(|_| Outcome::new(McpStatus::Unknown, "The check stopped early")),
        );
    }
    planned
        .into_iter()
        .map(|(item, target)| {
            let outcome = match target {
                Ok(index) => outcomes[index].clone(),
                Err(reason) => Outcome::new(McpStatus::Unknown, reason),
            };
            McpCheck {
                item_id: item.id,
                name: item.name,
                harnesses: item.harnesses,
                status: outcome.status,
                detail: outcome.detail,
                tools: outcome.tools,
            }
        })
        .collect()
}

async fn connect(target: Connection, project: Option<PathBuf>) -> Outcome {
    match target {
        Connection::Command {
            command,
            args,
            env,
            cwd,
        } => {
            let missing = || {
                Outcome::new(
                    McpStatus::Down,
                    format!("Cutokyo cannot find the command {}", base_name(&command)),
                )
            };
            let Some(program) = crate::executables::find_path(Path::new(&command)) else {
                return missing();
            };
            let mut process = tokio::process::Command::new(&program);
            // A desktop launch has a short PATH, and `npx` finds `node` through it.
            let path = std::env::var_os("PATH").unwrap_or_default();
            let folders = program
                .parent()
                .map(Path::to_path_buf)
                .into_iter()
                .chain(std::env::split_paths(&path));
            if let Ok(path) = std::env::join_paths(folders) {
                process.env("PATH", path);
            }
            process.args(args).envs(env).kill_on_drop(true);
            let base = project.unwrap_or_default();
            if cwd.is_some() || !base.as_os_str().is_empty() {
                process.current_dir(base.join(cwd.unwrap_or_default()));
            }
            match TokioChildProcess::builder(process)
                .stderr(Stdio::null())
                .spawn()
            {
                Ok((transport, _)) => handshake(transport).await,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => missing(),
                Err(_) => Outcome::new(
                    McpStatus::Down,
                    format!("{} did not start", base_name(&command)),
                ),
            }
        }
        Connection::Http { url, headers } => match http_transport(url, headers) {
            Ok(transport) => handshake(transport).await,
            Err(reason) => Outcome::new(McpStatus::Unknown, reason),
        },
    }
}

fn base_name(command: &str) -> &str {
    command.rsplit(['/', '\\']).next().unwrap_or(command)
}

fn http_transport(
    url: String,
    headers: Vec<(String, String)>,
) -> Result<StreamableHttpClientTransport<reqwest::Client>, &'static str> {
    let headers = headers
        .into_iter()
        .map(|(name, value)| {
            let mut value = HeaderValue::from_str(&value).ok()?;
            value.set_sensitive(true);
            Some((HeaderName::try_from(name).ok()?, value))
        })
        .collect::<Option<_>>()
        .ok_or("It has a header that is not valid")?;
    // Configured headers may hold credentials, so they never follow to another host.
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        let same_host = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if same_host && attempt.previous().len() < 5 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    let client = reqwest::Client::builder()
        .redirect(redirects)
        .build()
        .map_err(|_| "The connection could not be prepared")?;
    let mut config = StreamableHttpClientTransportConfig::with_uri(url);
    config.custom_headers = headers;
    Ok(StreamableHttpClientTransport::with_client(client, config))
}

async fn handshake<T, E, A>(transport: T) -> Outcome
where
    T: rmcp::transport::IntoTransport<rmcp::RoleClient, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let client = match ().serve(transport).await {
        Ok(client) => client,
        Err(error) => return refusal(&error),
    };
    let tools = client.list_all_tools().await;
    let _closed = client.cancel().await;
    tools.map_or_else(
        |_| Outcome::new(McpStatus::Down, "It connected but did not list its tools"),
        |tools| Outcome::up(tools.len()),
    )
}

/// Names why the first exchange failed.
fn refusal(error: &ClientInitializeError) -> Outcome {
    let down = |detail: &str| Outcome::new(McpStatus::Down, detail);
    let ClientInitializeError::TransportError { error, .. } = error else {
        return down("It closed or broke the first exchange");
    };
    match error
        .error
        .downcast_ref::<StreamableHttpError<reqwest::Error>>()
    {
        Some(StreamableHttpError::AuthRequired(_) | StreamableHttpError::InsufficientScope(_)) => {
            Outcome::new(McpStatus::LoginRequired, "It wants a login")
        }
        Some(StreamableHttpError::UnexpectedServerResponse(text)) => match http_status(text) {
            Some(401 | 403) => Outcome::new(McpStatus::LoginRequired, "It wants a login"),
            Some(status) => down(&format!("It answered HTTP {status}")),
            None => down("Its answer was not MCP"),
        },
        Some(StreamableHttpError::Client(error)) => match error.status() {
            Some(status) if matches!(status.as_u16(), 401 | 403) => {
                Outcome::new(McpStatus::LoginRequired, "It wants a login")
            }
            Some(status) => down(&format!("It answered HTTP {}", status.as_u16())),
            None if error.is_connect() => down("Nothing answers at its address"),
            None => down("The connection broke"),
        },
        Some(_) => down("Its answer was not MCP"),
        None => down("It stopped before it answered"),
    }
}

/// The status in the SDK's `HTTP 404 Not Found: …` text; the rest is never repeated.
fn http_status(text: &str) -> Option<u16> {
    text.strip_prefix("HTTP ")?.get(..3)?.parse().ok()
}

#[cfg(test)]
#[path = "mcp_check_tests.rs"]
mod tests;
