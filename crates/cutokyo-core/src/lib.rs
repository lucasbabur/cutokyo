//! Cutokyo application core.
//!
//! Sibling modules do not wire each other. [`app`] is the only composition
//! boundary; concrete I/O remains behind domain ports.

pub mod adapters;
pub mod analysis;
pub mod app;
pub mod bundle;
pub mod config;
pub mod crash;
pub mod executables;
pub mod ingest;
pub mod inventory_management;
pub mod mcp;
pub mod mcp_config;
mod native_copy;
pub mod plugin;
pub mod proxy;
pub mod redaction;
mod session_markdown;
pub mod store;
mod updates;
pub mod vault;

#[cfg(test)]
mod analysis_tests;
#[cfg(test)]
mod encryption_tests;
#[cfg(test)]
mod mcp_tests;
#[cfg(test)]
mod plugin_protocol_tests;
#[cfg(test)]
mod proxy_tests;
#[cfg(test)]
mod redaction_tests;
#[cfg(test)]
mod session_markdown_tests;
