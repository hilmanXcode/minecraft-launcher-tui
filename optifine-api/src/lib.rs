//! # optifine-api
//!
//! A small, blocking Rust client for the [OptiFine](https://optifine.net) download
//! site, meant to be embedded in a Minecraft launcher.
//!
//! OptiFine has no public JSON API. The client therefore speaks the same three
//! HTTP endpoints a browser uses, and parses the HTML itself:
//!
//! | Step | Request | Response |
//! |------|---------|----------|
//! | list versions | `GET /downloads` | HTML table with every release, grouped by Minecraft version |
//! | get download token | `GET /adloadx?f=<file>.jar` | HTML page containing `downloadx?f=<file>&x=<token>` |
//! | download the jar | `GET /downloadx?f=<file>&x=<token>` | the `.jar` bytes (`application/java-archive`) |
//! | changelog | `GET /changelog?f=<file>.jar` | plain-text changelog for that Minecraft version |
//!
//! The `adloadx` step is the site's ad-backed download page; there is no separate
//! ad-free mirror, so a download always goes through it. No JavaScript and no
//! browser is required.
//!
//! ## Quick start
//!
//! ```no_run
//! use optifine_api::OptiFineClient;
//!
//! # fn main() -> Result<(), optifine_api::Error> {
//! let client = OptiFineClient::new()?;
//!
//! // Newest non-preview build for one Minecraft version.
//! let latest = client.latest("1.21.4")?.expect("1.21.4 is supported");
//! println!("{} ({})", latest.file, latest.date);
//!
//! // Download it to disk, streaming and creating parent folders.
//! let path = client.download_file(&latest, "mods")?;
//! println!("saved {}", path.display());
//! # Ok(())
//! # }
//! ```
//!
//! ## Notes for launcher authors
//!
//! * The download token is short-lived and shared between files; it is fetched
//!   again for every [`OptiFineClient::download`] call, never cached.
//! * Preview builds (`is_preview`) are listed too. Use [`OptiFineClient::latest`]
//!   or filter on the flag if you only want stable releases.
//! * A `.jar` is a mod file: drop it into the instance's `mods/` folder together
//!   with a matching Forge/NeoForge install (see [`Version::modloader`]).
//! * Requests are rate-limit friendly: one list request per [`OptiFineClient::versions`]
//!   call, one page + one body per download. Reuse one client, don't loop blindly
//!   over hundreds of downloads.

#![warn(missing_docs)]
#![warn(rust_2018_idioms)]

mod client;
mod error;
mod model;
mod parse;

pub use client::{Builder, OptiFineClient};
pub use error::{Error, Result};
pub use model::{Date, ModLoader, Version};

/// Base URL of the OptiFine site.
pub const BASE_URL: &str = "https://optifine.net";

/// Crate version, reported in the default `User-Agent`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
