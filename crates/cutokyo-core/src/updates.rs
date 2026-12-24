//! Asks GitHub for the latest release, once, when the person asks.
//!
//! The request names no person, device or installed version; the comparison happens here.
//! Nothing is downloaded or installed.

use std::{cmp::Ordering, fmt, time::Duration};

use reqwest::{StatusCode, header};
use semver::Version;
use serde::Deserialize;

/// GitHub leaves drafts and pre-releases out of this answer.
const LATEST_RELEASE: &str = "https://api.github.com/repos/lucasbabur/cutokyo/releases/latest";
/// Where a person reads about the latest release and downloads it.
pub(crate) const RELEASE_PAGE: &str = "https://github.com/lucasbabur/cutokyo/releases/latest";
/// Longest wait for the whole answer.
const TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// Largest answer read; release notes are a few kilobytes.
const MAX_ANSWER: usize = 1024 * 1024;

/// How the installed version compares with the latest release.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateCheck {
    /// The installed version is the latest release.
    Current,
    /// This newer version was released.
    Available(String),
    /// The installed version is newer than this latest release.
    Ahead(String),
}

/// Why the latest release is unknown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateCheckError {
    /// GitHub did not answer.
    Unreachable,
    /// GitHub refuses more requests from this network for now.
    RateLimited,
    /// The answer did not name a release version.
    Unreadable,
}

impl fmt::Display for UpdateCheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unreachable => "GitHub did not answer. Check your connection and try again.",
            Self::RateLimited => "GitHub is limiting requests from your network. Try again later.",
            Self::Unreadable => "GitHub sent an unexpected answer. Try again later.",
        })
    }
}

impl std::error::Error for UpdateCheckError {}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

pub(crate) fn check(installed: &str) -> Result<UpdateCheck, UpdateCheckError> {
    check_at(LATEST_RELEASE, installed)
}

fn check_at(address: &str, installed: &str) -> Result<UpdateCheck, UpdateCheckError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| UpdateCheckError::Unreachable)?;
    let tag = runtime.block_on(latest_tag(address));
    // A name lookup that outlives the timeout must not hold the answer back.
    runtime.shutdown_background();
    compare(installed, &tag?)
}

async fn latest_tag(address: &str) -> Result<String, UpdateCheckError> {
    let unreachable = |_: reqwest::Error| UpdateCheckError::Unreachable;
    let mut response = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .map_err(unreachable)?
        .get(address)
        .header(header::ACCEPT, "application/vnd.github+json")
        // GitHub refuses requests without one.
        .header(header::USER_AGENT, "cutokyo")
        .send()
        .await
        .map_err(unreachable)?;
    if is_rate_limited(&response) {
        return Err(UpdateCheckError::RateLimited);
    }
    if response.status() != StatusCode::OK {
        return Err(UpdateCheckError::Unreadable);
    }
    let mut answer = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
        if answer.len() + chunk.len() > MAX_ANSWER {
            return Err(UpdateCheckError::Unreadable);
        }
        answer.extend_from_slice(&chunk);
    }
    serde_json::from_slice::<Release>(&answer)
        .map(|release| release.tag_name)
        .map_err(|_| UpdateCheckError::Unreadable)
}

/// GitHub uses 403 for other refusals too, so that status alone is not a limit.
fn is_rate_limited(response: &reqwest::Response) -> bool {
    let headers = response.headers();
    match response.status() {
        StatusCode::TOO_MANY_REQUESTS => true,
        StatusCode::FORBIDDEN => {
            headers.contains_key(header::RETRY_AFTER)
                || headers
                    .get("x-ratelimit-remaining")
                    .is_some_and(|left| left == "0")
        }
        _ => false,
    }
}

fn compare(installed: &str, tag: &str) -> Result<UpdateCheck, UpdateCheckError> {
    let parse = |text: &str| Version::parse(text).map_err(|_| UpdateCheckError::Unreadable);
    let latest = parse(tag.strip_prefix('v').unwrap_or(tag))?;
    Ok(match latest.cmp_precedence(&parse(installed)?) {
        Ordering::Greater => UpdateCheck::Available(latest.to_string()),
        Ordering::Equal => UpdateCheck::Current,
        Ordering::Less => UpdateCheck::Ahead(latest.to_string()),
    })
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
