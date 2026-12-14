//! The HTTP client.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::CONTENT_TYPE;

use crate::error::{Error, Result};
use crate::model::Version;
use crate::{parse, BASE_URL, VERSION};

/// Blocking OptiFine client. Cheap to clone by reference; reuse one instance.
///
/// ```no_run
/// use optifine_api::OptiFineClient;
///
/// # fn main() -> Result<(), optifine_api::Error> {
/// let client = OptiFineClient::new()?;
/// for version in client.versions_for("1.20.1")? {
///     println!("{} [{}]", version, version.channel());
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct OptiFineClient {
    http: Client,
    base: String,
}

impl OptiFineClient {
    /// Client with default settings: 120 s timeout, crate `User-Agent`,
    /// `https://optifine.net` as the site root.
    pub fn new() -> Result<Self> {
        Builder::default().build()
    }

    /// Start from a customised [`Builder`].
    pub fn builder() -> Builder {
        Builder::default()
    }

    /// Every OptiFine build listed on `/downloads`, in page order (newest
    /// Minecraft version first, newest build first within a version).
    pub fn versions(&self) -> Result<Vec<Version>> {
        let html = self.get_text("/downloads")?;
        let versions = parse::versions(&html);
        if versions.is_empty() {
            return Err(Error::UnexpectedPage {
                what: "the downloads page",
            });
        }
        Ok(versions)
    }

    /// All builds targeting one Minecraft version, previews included.
    pub fn versions_for(&self, minecraft: &str) -> Result<Vec<Version>> {
        let minecraft = minecraft.trim();
        Ok(self
            .versions()?
            .into_iter()
            .filter(|v| v.minecraft == minecraft)
            .collect())
    }

    /// Newest non-preview build for a Minecraft version, if OptiFine has one.
    pub fn latest(&self, minecraft: &str) -> Result<Option<Version>> {
        Ok(self
            .versions_for(minecraft)?
            .into_iter()
            .filter(|v| !v.is_preview)
            .max_by_key(|v| v.date))
    }

    /// Newest non-preview build across all Minecraft versions.
    pub fn latest_release(&self) -> Result<Option<Version>> {
        Ok(self
            .versions()?
            .into_iter()
            .filter(|v| !v.is_preview)
            .max_by_key(|v| v.date))
    }

    /// Look a build up by file name (`"OptiFine_1.21.4_HD_U_J3.jar"`) or by
    /// edition (`"HD U J3"`, `"OptiFine HD U J3"`). Case-insensitive; the
    /// newest match wins.
    pub fn find(&self, query: &str) -> Result<Option<Version>> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return Ok(None);
        }
        Ok(self
            .versions()?
            .into_iter()
            .filter(|v| {
                v.file.to_ascii_lowercase() == needle
                    || v.edition.to_ascii_lowercase() == needle
                    || v.display_name().to_ascii_lowercase() == needle
            })
            .max_by_key(|v| v.date))
    }

    /// Direct URL that serves the `.jar` bytes.
    ///
    /// This resolves the ad page (`/adloadx`) to its `x` token and returns the
    /// `/downloadx` URL. That URL answers with the file itself (no redirect),
    /// so it can be handed to a download manager or a browser.
    pub fn download_url(&self, version: &Version) -> Result<String> {
        let token = self.token_for(&version.file)?;
        Ok(self.downloadx_url(&version.file, &token))
    }

    /// Download a build into memory.
    pub fn download(&self, version: &Version) -> Result<Vec<u8>> {
        let token = self.token_for(&version.file)?;
        let mut response = self
            .http
            .get(self.downloadx_url(&version.file, &token))
            .send()?
            .error_for_status()?;

        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Guard against the site's `Invalid request.` page, which is served
        // with HTTP 200 and `text/html`.
        if !content_type.contains("java-archive")
            && !content_type.contains("application/octet-stream")
            && !content_type.contains("application/zip")
        {
            let mut body = Vec::new();
            response.copy_to(&mut body)?;
            return Err(Error::NotAJar {
                file: version.file.clone(),
                detail: summarize(&body),
            });
        }

        let mut body = Vec::with_capacity(
            response
                .content_length()
                .unwrap_or(0)
                .try_into()
                .unwrap_or(0),
        );
        response.copy_to(&mut body)?;
        check_zip(&version.file, &body)?;
        Ok(body)
    }

    /// Stream a build into any writer. Returns the number of bytes written.
    ///
    /// ```no_run
    /// use optifine_api::OptiFineClient;
    ///
    /// # fn main() -> Result<(), optifine_api::Error> {
    /// let client = OptiFineClient::new()?;
    /// let version = client.find("OptiFine_1.20.1_HD_U_I6.jar")?.unwrap();
    /// let mut file = std::fs::File::create("OptiFine.jar")?;
    /// let written = client.download_to(&version, &mut file)?;
    /// println!("{written} bytes");
    /// # Ok(())
    /// # }
    /// ```
    pub fn download_to<W: Write>(&self, version: &Version, writer: &mut W) -> Result<u64> {
        let token = self.token_for(&version.file)?;
        let mut response = self
            .http
            .get(self.downloadx_url(&version.file, &token))
            .send()?
            .error_for_status()?;

        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if !content_type.contains("java-archive")
            && !content_type.contains("application/octet-stream")
            && !content_type.contains("application/zip")
        {
            let mut body = Vec::new();
            response.copy_to(&mut body)?;
            return Err(Error::NotAJar {
                file: version.file.clone(),
                detail: summarize(&body),
            });
        }

        Ok(response.copy_to(writer)?)
    }

    /// Download a build to `dir/<original file name>`, creating `dir` if needed
    /// and writing atomically through a `.part` file. Returns the written path.
    pub fn download_file(&self, version: &Version, dir: impl AsRef<Path>) -> Result<PathBuf> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let final_path = dir.join(&version.file);
        let part_path = dir.join(format!("{}.part", version.file));

        {
            let mut file = std::fs::File::create(&part_path)?;
            self.download_to(version, &mut file)?;
            file.sync_all()?;
        }
        std::fs::rename(&part_path, &final_path)?;
        Ok(final_path)
    }

    /// Plain-text changelog of the build's Minecraft version (all builds for
    /// that version, newest first).
    pub fn changelog(&self, version: &Version) -> Result<String> {
        self.get_text(&format!("/changelog?f={}", version.file))
    }

    /// `GET` a path relative to the site root and return the body as text.
    fn get_text(&self, path: &str) -> Result<String> {
        let url = format!("{}{}", self.base, path);
        let response = self.http.get(&url).send()?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status {
                url,
                status: status.as_u16(),
            });
        }
        // optifine.net answers with ISO-8859-1; the pages are ASCII, so a
        // lossy UTF-8 read is enough and avoids pulling in an encoding crate.
        let bytes = response.bytes()?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Visit the ad page for `file` and read its one-shot download token.
    fn token_for(&self, file: &str) -> Result<String> {
        let page = self.get_text(&format!("/adloadx?f={file}"))?;
        parse::download_token(&page).ok_or_else(|| Error::TokenMissing {
            file: file.to_string(),
        })
    }

    fn downloadx_url(&self, file: &str, token: &str) -> String {
        format!("{}/downloadx?f={}&x={}", self.base, file, token)
    }
}

/// Configures an [`OptiFineClient`].
#[derive(Debug, Clone)]
pub struct Builder {
    base: String,
    user_agent: String,
    timeout: Duration,
}

impl Default for Builder {
    fn default() -> Self {
        Builder {
            base: BASE_URL.to_string(),
            user_agent: format!("optifine-api/{VERSION} (+https://optifine.net)"),
            timeout: Duration::from_secs(120),
        }
    }
}

impl Builder {
    /// Site root to talk to. Only useful for tests or a proxy; defaults to
    /// `https://optifine.net`.
    pub fn base_url(mut self, base: impl Into<String>) -> Self {
        self.base = base.into().trim_end_matches('/').to_string();
        self
    }

    /// `User-Agent` header sent with every request.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Whole-request timeout (connect + body). Defaults to 120 s.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Build the client.
    pub fn build(self) -> Result<OptiFineClient> {
        let http = Client::builder()
            .user_agent(self.user_agent)
            .timeout(self.timeout)
            .build()?;
        Ok(OptiFineClient {
            http,
            base: self.base,
        })
    }
}

fn summarize(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(&body[..body.len().min(120)]);
    let text = text.trim();
    if text.is_empty() {
        format!("empty body ({} bytes)", body.len())
    } else {
        text.to_string()
    }
}

fn check_zip(file: &str, body: &[u8]) -> Result<()> {
    if body.starts_with(b"PK\x03\x04") {
        Ok(())
    } else {
        Err(Error::NotAJar {
            file: file.to_string(),
            detail: summarize(body),
        })
    }
}
