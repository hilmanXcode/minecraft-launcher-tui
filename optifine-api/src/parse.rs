//! HTML scraping for the two pages the API touches.
//!
//! The downloads page is generated from a fixed template, so a linear scan over
//! the markup is enough and keeps the crate free of an HTML parser dependency.
//! Every function here is pure so it can be unit tested against fixtures.

use crate::model::{Date, ModLoader, Version};

/// Extract every release row from the `/downloads` page, in page order
/// (newest Minecraft version first).
pub(crate) fn versions(html: &str) -> Vec<Version> {
    let mut out = Vec::new();
    let mut minecraft: Option<String> = None;
    let mut cursor = 0;

    while cursor < html.len() {
        let heading = html[cursor..]
            .find("<h2>Minecraft ")
            .map(|offset| (cursor + offset, true));
        let row = html[cursor..]
            .find("<tr class='downloadLine")
            .map(|offset| (cursor + offset, false));

        let Some((position, is_heading)) = earliest(heading, row) else {
            break;
        };

        if is_heading {
            let start = position + "<h2>Minecraft ".len();
            let end = find_from(html, start, "</h2>");
            minecraft = Some(html[start..end].trim().to_string());
            cursor = end;
        } else {
            let end = find_from(html, position, "</tr>");
            if let Some(version) = row_to_version(&html[position..end], minecraft.as_deref()) {
                out.push(version);
            }
            cursor = end;
        }
    }

    out
}

fn earliest(a: Option<(usize, bool)>, b: Option<(usize, bool)>) -> Option<(usize, bool)> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// Position of `needle` at or after `from`, or end of input.
fn find_from(haystack: &str, from: usize, needle: &str) -> usize {
    haystack[from..]
        .find(needle)
        .map(|offset| from + offset)
        .unwrap_or(haystack.len())
}

/// Turn one `<tr class='downloadLine …'>` block into a [`Version`].
fn row_to_version(block: &str, minecraft: Option<&str>) -> Option<Version> {
    let minecraft = minecraft?.to_string();

    // The "(Mirror)" cell always links to /adloadx?f=<file>, which is the
    // ad-free path we actually follow. Older markup only has the ad wrapper.
    let file = href_in_cell(block, "colMirror")
        .or_else(|| href_in_cell(block, "colDownload"))
        .and_then(|href| query_param(&href, "f"))
        .map(|name| unescape(&name))?;
    if file.is_empty() {
        return None;
    }

    let label = text_in_cell(block, "colFile").unwrap_or_default();
    let edition = label
        .trim()
        .strip_prefix("OptiFine ")
        .unwrap_or(label.trim())
        .to_string();

    let date = text_in_cell(block, "colDate")
        .and_then(|raw| Date::parse_dotted(&raw))
        .unwrap_or(Date {
            year: 0,
            month: 0,
            day: 0,
        });

    let (modloader, modloader_version) = text_in_cell(block, "colForge")
        .map(|raw| parse_modloader(&raw))
        .unwrap_or((None, None));

    Some(Version {
        minecraft,
        edition,
        is_preview: block.contains("downloadLinePreview") || file.starts_with("preview_"),
        modloader,
        modloader_version,
        file,
        date,
    })
}

/// `"Forge 54.0.34"` → `(Some(Forge), Some("54.0.34"))`.
/// `"NeoForge #119"` → `(Some(NeoForge), Some("119"))`.
/// `"Forge N/A"` / empty → `(None, None)`.
fn parse_modloader(raw: &str) -> (Option<ModLoader>, Option<String>) {
    let raw = raw.trim();
    let (family, rest) = if let Some(rest) = raw.strip_prefix("NeoForge") {
        (Some(ModLoader::NeoForge), rest)
    } else if let Some(rest) = raw.strip_prefix("Forge") {
        (Some(ModLoader::Forge), rest)
    } else {
        (None, raw)
    };

    let version = rest.trim().trim_start_matches('#').trim();
    if version.is_empty()
        || version.eq_ignore_ascii_case("n/a")
        || version.eq_ignore_ascii_case("na")
    {
        (None, None)
    } else {
        (family, Some(version.to_string()))
    }
}

/// Raw markup of the cell whose `class` attribute contains `class_name`.
fn cell<'a>(block: &'a str, class_name: &str) -> Option<&'a str> {
    let start = block.find(class_name)?;
    let open_end = find_from(block, start, ">");
    if open_end >= block.len() {
        return None;
    }
    let rest = &block[open_end + 1..];
    let end = rest.find("</td>").unwrap_or(rest.len());
    Some(&rest[..end])
}

/// `href="…"` of the first link inside a cell.
fn href_in_cell(block: &str, class_name: &str) -> Option<String> {
    let raw = cell(block, class_name)?;
    let attr = raw.find("href=")?;
    let rest = &raw[attr + "href=".len()..];
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(unescape(&body[..end]))
}

/// Visible text of a cell, with tags removed.
fn text_in_cell(block: &str, class_name: &str) -> Option<String> {
    let raw = cell(block, class_name)?;
    Some(unescape(&strip_tags(raw)))
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for ch in text.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Value of `name` in a query string, without decoding `%XX` escapes
/// (OptiFine file names are plain ASCII).
fn query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?').map(|(_, q)| q)?;
    let needle = format!("{name}=");
    // For the ad wrapper the inner URL is nested after `url=…adloadx?f=`, so
    // take the last match rather than the first.
    let mut found = None;
    for part in query.split(['&', ';']) {
        if let Some(value) = part.strip_prefix(&needle) {
            found = Some(value.to_string());
        }
    }
    found.or_else(|| {
        let start = query.find(&needle)? + needle.len();
        let rest = &query[start..];
        let end = rest.find(['&', '"', '\'']).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    })
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    text.replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
}

/// Pull the `x=<token>` value out of the `adloadx` page's download link.
pub(crate) fn download_token(html: &str) -> Option<String> {
    let mut cursor = 0;
    while let Some(offset) = html[cursor..].find("downloadx?") {
        let start = cursor + offset;
        let rest = &html[start..];
        let end = rest.find(['\'', '"', '<', ' ']).unwrap_or(rest.len());
        let link = &rest[..end];

        let token = link
            .split("&x=")
            .nth(1)
            .or_else(|| link.split("&amp;x=").nth(1))
            .map(|raw| {
                raw.chars()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect::<String>()
            });

        if let Some(token) = token.filter(|t| t.len() >= 8) {
            return Some(token);
        }
        cursor = start + "downloadx?".len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = r#"<tr class='downloadLine downloadLineMain'>
        <td class='colFile'>OptiFine HD U J3</td>
        <td class='colDownload'><a href="http://adfoc.us/serve/sitelinks/?id=475250&url=http://optifine.net/adloadx?f=OptiFine_1.21.4_HD_U_J3.jar&x=c9ec">Download</a></td>
        <td class='colMirror'><a href="http://optifine.net/adloadx?f=OptiFine_1.21.4_HD_U_J3.jar">(Mirror)</a></td>
        <td class='colChangelog'><a href='changelog?f=OptiFine_1.21.4_HD_U_J3.jar'>Changelog</a></td>
        <td class='colForge'>Forge 54.0.34</td>
        <td class='colDate'>09.02.2025</td>
      </tr>"#;

    #[test]
    fn parses_a_release_row() {
        let version = row_to_version(ROW, Some("1.21.4")).expect("row");
        assert_eq!(version.minecraft, "1.21.4");
        assert_eq!(version.edition, "HD U J3");
        assert_eq!(version.file, "OptiFine_1.21.4_HD_U_J3.jar");
        assert!(!version.is_preview);
        assert_eq!(version.modloader, Some(ModLoader::Forge));
        assert_eq!(version.modloader_version.as_deref(), Some("54.0.34"));
        assert_eq!(
            version.date,
            Date {
                year: 2025,
                month: 2,
                day: 9
            }
        );
        assert_eq!(version.display_name(), "OptiFine HD U J3");
        assert_eq!(version.to_string(), "OptiFine 1.21.4 HD U J3");
    }

    #[test]
    fn detects_previews_and_neo_forge() {
        let row = ROW
            .replace("downloadLineMain", "downloadLinePreview")
            .replace("OptiFine HD U J3", "OptiFine HD U K2 pre5")
            .replace(
                "OptiFine_1.21.4_HD_U_J3.jar",
                "preview_OptiFine_26.2_HD_U_K2_pre5.jar",
            )
            .replace("Forge 54.0.34", "NeoForge #119");
        let version = row_to_version(&row, Some("26.2")).expect("row");
        assert!(version.is_preview);
        assert_eq!(version.modloader, Some(ModLoader::NeoForge));
        assert_eq!(version.modloader_version.as_deref(), Some("119"));
        assert_eq!(version.channel(), "preview");
    }

    #[test]
    fn treats_missing_loader_as_unknown() {
        let row = ROW.replace("Forge 54.0.34", "Forge N/A");
        let version = row_to_version(&row, Some("1.21.4")).expect("row");
        assert_eq!(version.modloader, None);
        assert_eq!(version.modloader_version, None);
    }

    #[test]
    fn finds_the_download_token() {
        let page = r#"<a href='downloadx?f=OptiFine_1.21.4_HD_U_J3.jar&x=c9ec79b2b70173939832ec0d0d190294' onclick='onDownload()'>Download</a>"#;
        assert_eq!(
            download_token(page).as_deref(),
            Some("c9ec79b2b70173939832ec0d0d190294")
        );
        assert_eq!(download_token("<a href='downloads'>no token</a>"), None);
    }

    // Snapshots of the real pages, taken 2026-12-14. They keep the parser
    // honest without a network call in CI.
    const PAGE: &str = include_str!("../tests/fixtures/downloads.html");
    const AD_PAGE: &str = include_str!("../tests/fixtures/adloadx.html");

    #[test]
    fn parses_the_real_downloads_page() {
        let versions = versions(PAGE);
        assert!(versions.len() > 200, "only {} rows", versions.len());
        assert!(versions.iter().all(|v| !v.minecraft.is_empty()));
        assert!(versions.iter().all(|v| v.file.ends_with(".jar")));
        assert!(versions.iter().all(|v| v.date.year > 2000));

        let first = &versions[0];
        assert_eq!(first.minecraft, "26.3");
        assert_eq!(first.edition, "HD U K3");
        assert_eq!(first.file, "OptiFine_26.3_HD_U_K3.jar");
        assert!(!first.is_preview);
        assert_eq!(first.modloader, Some(ModLoader::NeoForge));
        assert_eq!(first.modloader_version.as_deref(), Some("119"));
        assert_eq!(
            first.date,
            Date {
                year: 2026,
                month: 12,
                day: 10
            }
        );

        // A preview row that only exists inside a collapsed spoiler block.
        let preview = versions
            .iter()
            .find(|v| v.file == "preview_OptiFine_26.2_HD_U_K2_pre5.jar")
            .expect("preview row");
        assert_eq!(preview.minecraft, "26.2");
        assert!(preview.is_preview);
        assert_eq!(preview.channel(), "preview");

        // The oldest row still on the page.
        let old = versions
            .iter()
            .find(|v| v.file == "OptiFine_1.7.2_HD_U_E7.jar")
            .expect("legacy row");
        assert_eq!(old.minecraft, "1.7.2");
        assert_eq!(old.edition, "HD U E7");
        assert_eq!(old.modloader, Some(ModLoader::Forge));
        assert_eq!(old.modloader_version.as_deref(), Some("1161"));
        assert_eq!(
            old.date,
            Date {
                year: 2017,
                month: 3,
                day: 16
            }
        );
    }

    #[test]
    fn parses_the_token_from_the_real_ad_page() {
        assert_eq!(
            download_token(AD_PAGE).as_deref(),
            Some("c9ec79b2b70173939832ec0d0d190294")
        );
    }

    #[test]
    fn reads_the_nested_file_name_from_the_ad_wrapper() {
        let href = "http://adfoc.us/serve/sitelinks/?id=475250&url=http://optifine.net/adloadx?f=OptiFine_1.20.1_HD_U_I6.jar&x=c9ec";
        assert_eq!(
            query_param(href, "f").as_deref(),
            Some("OptiFine_1.20.1_HD_U_I6.jar")
        );
    }
}
