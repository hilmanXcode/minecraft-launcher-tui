//! Data types returned by the client.

use std::fmt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Mod loader an OptiFine build was compiled against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum ModLoader {
    /// Classic Forge.
    Forge,
    /// NeoForge (used by OptiFine K-series and later).
    NeoForge,
}

impl ModLoader {
    /// Lowercase name, `"forge"` or `"neoforge"`.
    pub fn as_str(self) -> &'static str {
        match self {
            ModLoader::Forge => "forge",
            ModLoader::NeoForge => "neoforge",
        }
    }
}

impl fmt::Display for ModLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Release date, as printed on the downloads page (`DD.MM.YYYY`).
///
/// Ordering is chronological: `2025-02-09 > 2024-12-03`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Date {
    /// Four-digit year, e.g. `2025`.
    pub year: i32,
    /// Month, `1..=12`.
    pub month: u8,
    /// Day of month, `1..=31`.
    pub day: u8,
}

impl Date {
    /// Parse the site's `DD.MM.YYYY` format.
    pub fn parse_dotted(text: &str) -> Option<Self> {
        let mut parts = text.trim().split('.');
        let day = parts.next()?.trim().parse().ok()?;
        let month = parts.next()?.trim().parse().ok()?;
        let year = parts.next()?.trim().parse().ok()?;
        if parts.next().is_some() || !(1..=31).contains(&day) || !(1..=12).contains(&month) {
            return None;
        }
        Some(Date { year, month, day })
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}.{:02}.{:04}", self.day, self.month, self.year)
    }
}

/// One OptiFine build, as offered on <https://optifine.net/downloads>.
///
/// ```text
/// <h2>Minecraft 1.21.4</h2>
///   OptiFine HD U J3 | Download | (Mirror) | Changelog | Forge 54.0.34 | 09.02.2025
///   ^edition          ^file = OptiFine_1.21.4_HD_U_J3.jar
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Version {
    /// Minecraft version the build targets, e.g. `"1.21.4"`.
    pub minecraft: String,
    /// OptiFine edition text without the `OptiFine` prefix, e.g. `"HD U J3"`.
    pub edition: String,
    /// Exact file name, e.g. `"OptiFine_1.21.4_HD_U_J3.jar"`.
    pub file: String,
    /// `true` for `preview_OptiFine_*` builds.
    pub is_preview: bool,
    /// Loader family, when the page names one.
    pub modloader: Option<ModLoader>,
    /// Loader build number, e.g. `Some("54.0.34")` for `Forge 54.0.34`.
    pub modloader_version: Option<String>,
    /// Release date.
    pub date: Date,
}

impl Version {
    /// `"OptiFine HD U J3"`, i.e. the label shown in the site's table.
    pub fn display_name(&self) -> String {
        format!("OptiFine {}", self.edition)
    }

    /// Release channel: `"preview"` or `"stable"`.
    pub fn channel(&self) -> &'static str {
        if self.is_preview {
            "preview"
        } else {
            "stable"
        }
    }

    /// The ad-backed download page for this build (`/adloadx?f=<file>`).
    pub fn download_page_url(&self) -> String {
        format!("{}/adloadx?f={}", crate::BASE_URL, self.file)
    }

    /// Plain-text changelog for this build's Minecraft version.
    pub fn changelog_url(&self) -> String {
        format!("{}/changelog?f={}", crate::BASE_URL, self.file)
    }
}

impl fmt::Display for Version {
    /// `"OptiFine 1.21.4 HD U J3"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OptiFine {} {}", self.minecraft, self.edition)
    }
}
