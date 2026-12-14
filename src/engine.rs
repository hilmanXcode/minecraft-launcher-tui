//! Engine launcher Minecraft offline, murni Rust.
//!
//! Semua file diambil dari CDN resmi Mojang dan diverifikasi SHA-1.
//! Tidak ada dependensi Python / launcher pihak ketiga.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RESOURCES_URL: &str = "https://resources.download.minecraft.net";
const USER_AGENT: &str = "minecraft-standalone/1.0";
const LAUNCHER_NAME: &str = "minecraft-standalone";
const LAUNCHER_VERSION: &str = "1.0";

// ---------------------------------------------------------------------------
// Tipe data publik
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub version: String,
    #[serde(default = "default_username")]
    pub username: String,
    #[serde(default = "default_memory")]
    pub memory: u32,
    #[serde(default = "default_java")]
    pub java: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub jvm_args: String,
    /// Loader varian: "" (vanilla), "fabric", "quilt", "forge", "neoforge".
    #[serde(default)]
    pub loader: String,
    /// Versi loader (mis. "0.16.5" untuk Fabric, "47.2.0" untuk Forge).
    #[serde(default)]
    pub loader_version: String,
    /// Nama file OptiFine yang dipasang (mis. "OptiFine_1.20.1_HD_U_I6.jar").
    #[serde(default)]
    pub optifine: String,
}

fn default_username() -> String {
    "Player".to_string()
}

fn default_memory() -> u32 {
    2
}

fn default_java() -> String {
    "auto".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: String::new(),
            username: default_username(),
            memory: default_memory(),
            java: default_java(),
            dir: String::new(),
            jvm_args: String::new(),
            loader: String::new(),
            loader_version: String::new(),
            optifine: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VersionEntry {
    pub id: String,
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct JavaEntry {
    pub path: String,
    pub version: u32,
    /// Nama pendek JDK, mis. "openjdk@27" / "temurin-21.jdk" / "25.0.4-tem".
    pub label: String,
}

/// Satu pilihan pada pemilih varian (Fabric/Quilt/Forge/NeoForge/OptiFine).
#[derive(Clone, Debug)]
pub struct VariantOption {
    /// Nilai yang disimpan (versi loader atau nama file OptiFine).
    pub id: String,
    /// Label tampilan.
    pub label: String,
    /// Keterangan tambahan (stabil/preview, loader yang dibutuhkan).
    pub note: String,
    pub installed: bool,
    /// Untuk OptiFine: loader yang dibutuhkan ("forge"/"neoforge").
    pub loader: String,
    /// Untuk OptiFine: versi loader yang cocok.
    pub loader_version: String,
}

#[derive(Debug)]
pub enum Msg {
    GameLine(String),
    ErrLine(String),
    Log(String, String),
    Progress(usize, usize),
    Status(String),
    Running(bool),
    RequiredJava(Option<u32>),
    ActualJava(u32),
    Versions(Vec<VersionEntry>),
    Javas(Vec<JavaEntry>),
    VersionInfo(Option<u32>),
    Error(String),
    Exited(i32),
    Fatal(String),
    JavaInstalling(u32),
    JavaInstalled {
        path: PathBuf,
        version: u32,
        label: String,
    },
    VariantOptions {
        kind: String,
        items: Vec<VariantOption>,
    },
    VariantError {
        kind: String,
        message: String,
    },
}

#[derive(Clone)]
pub struct LaunchHandle {
    child: Arc<Mutex<Option<Child>>>,
    cancel: Arc<AtomicBool>,
}

impl LaunchHandle {
    fn new() -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.child
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// OS helpers
// ---------------------------------------------------------------------------

fn os_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

fn arch_name() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        "x86" => "x86",
        other => other,
    }
}

fn arch_matches(rule_arch: &str) -> bool {
    match rule_arch {
        "x86" | "i386" | "i686" => arch_name() == "x86",
        "x86_64" | "amd64" => arch_name() == "x86_64",
        "arm64" | "aarch64" => arch_name() == "arm64",
        _ => true,
    }
}

fn features() -> HashMap<&'static str, bool> {
    HashMap::from([
        ("is_demo_user", false),
        ("has_custom_resolution", false),
        ("has_quick_plays_support", false),
        ("is_quick_play_singleplayer", false),
        ("is_quick_play_multiplayer", false),
        ("is_quick_play_realms", false),
    ])
}

fn rule_matches(rule: &Value) -> bool {
    if let Some(os) = rule.get("os") {
        if let Some(name) = os.get("name").and_then(|v| v.as_str()) {
            if name != os_name() {
                return false;
            }
        }
        if let Some(arch) = os.get("arch").and_then(|v| v.as_str()) {
            if !arch_matches(arch) {
                return false;
            }
        }
    }
    if let Some(feats) = rule.get("features").and_then(|v| v.as_object()) {
        let have = features();
        for (key, want) in feats {
            let want = want.as_bool().unwrap_or(false);
            if have.get(key.as_str()).copied().unwrap_or(false) != want {
                return false;
            }
        }
    }
    true
}

fn rule_allows(rules: Option<&Value>) -> bool {
    let Some(arr) = rules.and_then(|v| v.as_array()) else {
        return true;
    };
    let mut result = false;
    for rule in arr {
        if rule_matches(rule) {
            result = rule.get("action").and_then(|v| v.as_str()) == Some("allow");
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Util kecil
// ---------------------------------------------------------------------------

fn s<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(|v| v.as_str())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn sha1_file(path: &Path) -> Option<String> {
    use sha1::{Digest, Sha1};
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = io::Read::read(&mut file, &mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hex(&hasher.finalize()))
}

fn offline_uuid(name: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{name}").as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    hex(&bytes)
}

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{nanos}-{}-{:?}", std::process::id(), SystemTime::now());
    sha1_hex(seed.as_bytes())
}

fn copy_if_needed(src: &Path, dst: &Path) -> Result<(), String> {
    if let (Ok(a), Ok(b)) = (src.metadata(), dst.metadata()) {
        if a.len() == b.len() {
            return Ok(());
        }
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    fs::copy(src, dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn http_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(180))
        .build()
        .expect("gagal membuat HTTP client")
}

fn fetch_bytes(client: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        match client.get(url).send() {
            Ok(resp) => {
                if !resp.status().is_success() {
                    last = format!("HTTP {}", resp.status());
                } else {
                    match resp.bytes() {
                        Ok(bytes) => return Ok(bytes.to_vec()),
                        Err(e) => last = e.to_string(),
                    }
                }
            }
            Err(e) => last = e.to_string(),
        }
        thread::sleep(Duration::from_millis(200 * (attempt + 1) as u64));
    }
    Err(format!("gagal mengunduh {url}: {last}"))
}

fn fetch_json(client: &reqwest::blocking::Client, url: &str) -> Result<Value, String> {
    let bytes = fetch_bytes(client, url)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("json tidak valid dari {url}: {e}"))
}

// ---------------------------------------------------------------------------
// Daftar versi / info versi
// ---------------------------------------------------------------------------

pub fn load_versions(tx: Sender<Msg>) {
    thread::spawn(move || {
        let client = http_client();
        match fetch_json(&client, MANIFEST_URL) {
            Ok(manifest) => {
                let versions = manifest
                    .get("versions")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| {
                                Some(VersionEntry {
                                    id: s(v, "id")?.to_string(),
                                    kind: s(v, "type")?.to_string(),
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let _ = tx.send(Msg::Versions(versions));
            }
            Err(e) => {
                let _ = tx.send(Msg::Fatal(format!("daftar versi gagal dimuat: {e}")));
            }
        }
    });
}

pub fn version_info(id: String, tx: Sender<Msg>) {
    thread::spawn(move || {
        let client = http_client();
        let required = (|| -> Result<Option<u32>, String> {
            let manifest = fetch_json(&client, MANIFEST_URL)?;
            let entry = manifest
                .get("versions")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.iter().find(|v| s(v, "id") == Some(id.as_str())))
                .ok_or_else(|| format!("versi {id} tidak ditemukan"))?;
            let url = s(entry, "url").ok_or("url versi tidak ada")?;
            let version = fetch_json(&client, url)?;
            Ok(version
                .get("javaVersion")
                .and_then(|j| j.get("majorVersion"))
                .and_then(|v| v.as_u64())
                .map(|v| v as u32))
        })();
        let _ = tx.send(Msg::VersionInfo(required.ok().flatten()));
    });
}

// ---------------------------------------------------------------------------
// Java
// ---------------------------------------------------------------------------

fn java_exe() -> &'static str {
    if cfg!(target_os = "windows") {
        "java.exe"
    } else {
        "java"
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .collect::<Vec<PathBuf>>()
        })
        .unwrap_or_default()
}

fn push_java(out: &mut Vec<PathBuf>, path: PathBuf) {
    if path.is_file() {
        out.push(path);
    }
}

fn java_in(home: &Path) -> PathBuf {
    home.join("bin").join(java_exe())
}

fn java_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    if let Ok(home) = std::env::var("JAVA_HOME") {
        push_java(&mut out, java_in(Path::new(&home)));
    }

    let user_home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    let home = PathBuf::from(&user_home);

    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = Command::new("/usr/libexec/java_home").output() {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !path.is_empty() {
                push_java(&mut out, java_in(Path::new(&path)));
            }
        }
        for base in [
            PathBuf::from("/Library/Java/JavaVirtualMachines"),
            home.join("Library/Java/JavaVirtualMachines"),
        ] {
            for vm in subdirs(&base) {
                push_java(&mut out, java_in(&vm.join("Contents/Home")));
            }
        }
        for base in [PathBuf::from("/opt/homebrew/opt"), PathBuf::from("/usr/local/opt")] {
            for pkg in subdirs(&base) {
                let name = pkg
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.starts_with("openjdk") {
                    push_java(&mut out, java_in(&pkg));
                }
            }
        }
        push_java(
            &mut out,
            java_in(Path::new("/Applications/Android Studio.app/Contents/jbr/Contents/Home")),
        );
    }

    #[cfg(target_os = "linux")]
    {
        for vm in subdirs(Path::new("/usr/lib/jvm")) {
            push_java(&mut out, java_in(&vm));
        }
    }

    #[cfg(target_os = "windows")]
    {
        for env in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(env) {
                let base = PathBuf::from(base);
                for vendor in [
                    "Java",
                    "Eclipse Adoptium",
                    "Microsoft",
                    "Amazon Corretto",
                    "Zulu",
                ] {
                    for dir in subdirs(&base.join(vendor)) {
                        push_java(&mut out, java_in(&dir));
                    }
                }
            }
        }
    }

    // SDKMAN
    for dir in subdirs(&home.join(".sdkman/candidates/java")) {
        push_java(&mut out, java_in(&dir));
    }
    push_java(&mut out, java_in(&home.join(".sdkman/candidates/java/current")));

    // JDK IntelliJ / manual
    for dir in subdirs(&home.join(".jdks")) {
        push_java(&mut out, java_in(&dir));
        push_java(&mut out, java_in(&dir.join("Contents/Home")));
    }

    // PATH
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join(java_exe());
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    }

    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

fn parse_java_major(text: &str) -> Option<u32> {
    let idx = text.find("version \"")? + "version \"".len();
    let rest = &text[idx..];
    let end = rest.find('"')?;
    let number = &rest[..end];
    let mut parts = number.split('.');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

fn java_major(path: &Path) -> Option<u32> {
    let output = Command::new(path).arg("-version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let mut text = String::from_utf8_lossy(&output.stderr).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    parse_java_major(&text)
}

/// Skor + nama paling informatif dari komponen path JDK.
/// Skor lebih tinggi = lebih spesifik (mengandung "@" / nama vendor / versi).
fn best_label(path: &Path) -> Option<(u8, String)> {
    const GENERIC: [&str; 14] = [
        "home", "contents", "libexec", "cellar", "java", "jdk", "bin", "usr", "lib",
        "java_virtual_machines", "javavirtualmachines", "opt", "current", "candidates",
    ];
    let mut best: Option<(u8, String)> = None;

    for ancestor in path.ancestors().take(8) {
        let Some(name) = ancestor
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
        else {
            continue;
        };
        let lower = name.to_lowercase();
        let score: u8 = if name.contains('@') {
            6
        } else if [
            "temurin", "zulu", "corretto", "semeru", "liberica", "jbr", "graal",
            "openj9", "adoptium", "microsoft", "amazon",
        ]
        .iter()
        .any(|vendor| lower.contains(vendor))
        {
            5
        } else if name.chars().any(|c| c.is_ascii_digit()) && name.contains('.') {
            4
        } else if name.chars().any(|c| c.is_ascii_digit()) {
            2
        } else if GENERIC.contains(&lower.as_str()) {
            0
        } else {
            1
        };

        if score == 0 {
            continue;
        }
        let candidate = name.strip_suffix(".jdk").unwrap_or(&name).to_string();
        if candidate.is_empty() {
            continue;
        }
        match &best {
            Some((best_score, _)) if *best_score >= score => {}
            _ => best = Some((score, candidate)),
        }
    }

    best
}

/// Label tampilan: pilih yang lebih informatif antara path executable
/// (biasanya memuat symlink seperti `openjdk@27`) dan `java.home`.
fn display_label(exec: &Path, home: &Path) -> String {
    let from_exec = best_label(exec);
    let from_home = best_label(home);
    match (from_exec, from_home) {
        (Some((se, ne)), Some((sh, nh))) => {
            if se >= sh {
                ne
            } else {
                nh
            }
        }
        (Some((_, name)), None) | (None, Some((_, name))) => name,
        (None, None) => "java".to_string(),
    }
}

fn property(text: &str, key: &str) -> Option<String> {
    let needle = format!("{key} = ");
    for line in text.lines() {
        if let Some(value) = line.trim().strip_prefix(&needle) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn version_major(text: &str) -> Option<u32> {
    let mut parts = text.split('.');
    let first: u32 = parts.next()?.trim().parse().ok()?;
    if first == 1 {
        parts.next()?.trim().parse().ok()
    } else {
        Some(first)
    }
}

/// (versi major, java.home) dari satu executable java.
fn java_info(path: &Path) -> Option<(u32, PathBuf)> {
    let output = Command::new(path)
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .ok()?;
    let mut text = String::from_utf8_lossy(&output.stderr).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stdout));

    let version_text = property(&text, "java.version")?;
    let version = version_major(&version_text)?;
    let home = property(&text, "java.home").map(PathBuf::from)?;
    Some((version, home))
}

/// Deteksi semua Java. Dedupe berdasarkan `java.home` asli, jadi symlink
/// seperti `openjdk@27 -> openjdk` atau SDKMAN `current` tidak dobel.
pub fn detect_javas(base: &Path) -> Vec<JavaEntry> {
    let mut entries: Vec<JavaEntry> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for path in java_candidates().into_iter().chain(jdk_candidates(base)) {
        match java_info(&path) {
            Some((version, home)) => {
                let key = fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
                if !seen.insert(key) {
                    continue;
                }
                entries.push(JavaEntry {
                    label: display_label(&path, &home),
                    path: path.display().to_string(),
                    version,
                });
            }
            None => {
                // fallback: minimal bisa baca versi
                if let Some(version) = java_major(&path) {
                    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    if seen.insert(canonical.clone()) {
                        entries.push(JavaEntry {
                            label: display_label(&path, &canonical),
                            path: path.display().to_string(),
                            version,
                        });
                    }
                }
            }
        }
    }

    entries.sort_by(|a, b| b.version.cmp(&a.version).then_with(|| a.label.cmp(&b.label)));

    let mut unique: Vec<JavaEntry> = Vec::new();
    for entry in entries {
        let duplicate = unique
            .iter()
            .any(|other| other.version == entry.version && other.label == entry.label);
        if !duplicate {
            unique.push(entry);
        }
    }
    unique
}

pub fn load_javas(tx: Sender<Msg>, base: PathBuf) {
    thread::spawn(move || {
        let _ = tx.send(Msg::Javas(detect_javas(&base)));
    });
}

/// JDK hasil auto-install di `<base>/jdks/*` (bin/java atau Contents/Home/bin/java).
fn jdk_bins(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |root: &Path| {
        for candidate in [
            root.join("bin").join(java_exe()),
            root.join("Contents/Home/bin").join(java_exe()),
        ] {
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    };
    for child in subdirs(dir) {
        push(&child);
        for grandchild in subdirs(&child) {
            push(&grandchild);
        }
    }
    out
}

fn jdk_candidates(base: &Path) -> Vec<PathBuf> {
    jdk_bins(&base.join("jdks"))
}

fn find_java(
    required: Option<u32>,
    override_path: Option<&Path>,
    extra_base: Option<&Path>,
) -> Result<(PathBuf, u32), String> {
    if let Some(path) = override_path {
        if !path.exists() {
            return Err(format!("java tidak ditemukan di {}", path.display()));
        }
        let version = java_major(path)
            .ok_or_else(|| format!("bukan executable java: {}", path.display()))?;
        return Ok((path.to_path_buf(), version));
    }

    let mut candidates = java_candidates();
    if let Some(base) = extra_base {
        candidates.extend(jdk_candidates(base));
    }

    let mut found: Vec<(u32, PathBuf)> = candidates
        .into_iter()
        .filter_map(|p| java_major(&p).map(|v| (v, p)))
        .collect();

    if found.is_empty() {
        return Err(
            "Java tidak ditemukan. Pasang JDK (brew install openjdk@21 / Temurin) lalu coba lagi."
                .to_string(),
        );
    }
    found.sort_by_key(|(v, _)| *v);

    if let Some(req) = required {
        if let Some((v, p)) = found.iter().find(|(v, _)| *v == req) {
            return Ok((p.clone(), *v));
        }
        if let Some((v, p)) = found.iter().find(|(v, _)| *v > req) {
            return Ok((p.clone(), *v));
        }
    }

    let (v, p) = found.last().cloned().unwrap();
    Ok((p, v))
}

// ---------------------------------------------------------------------------
// Rencana unduhan
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Download {
    url: String,
    path: PathBuf,
    sha1: Option<String>,
    size: Option<u64>,
}

struct Planned {
    downloads: Vec<Download>,
    classpath: Vec<PathBuf>,
    natives: Vec<(PathBuf, Vec<String>)>,
    log_argument: Option<String>,
    assets_index: Option<Value>,
    asset_index_id: String,
    game_assets: Option<PathBuf>,
}

fn download_info(value: &Value) -> Option<Download> {
    let url = s(value, "url")?.to_string();
    let path = s(value, "path")?.to_string();
    Some(Download {
        url,
        path: PathBuf::from(path),
        sha1: s(value, "sha1").map(str::to_string),
        size: value.get("size").and_then(|v| v.as_u64()),
    })
}

fn extract_excludes(lib: &Value) -> Vec<String> {
    lib.get("extract")
        .and_then(|e| e.get("exclude"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}


/// Library format Maven lama (Fabric/Quilt/LiteLoader): field `name` + `url`,
/// tanpa objek `downloads.artifact`.
fn maven_download(lib: &Value) -> Option<Download> {
    let name = s(lib, "name")?;
    let (coords, ext) = match name.split_once('@') {
        Some((coords, ext)) => (coords, ext.to_string()),
        None => (name, "jar".to_string()),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0];
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).copied();

    let file = match classifier {
        Some(classifier) => format!("{artifact}-{version}-{classifier}.{ext}"),
        None => format!("{artifact}-{version}.{ext}"),
    };
    let rel = format!(
        "{}/{artifact}/{version}/{file}",
        group.replace('.', "/")
    );
    let base = s(lib, "url").unwrap_or("https://libraries.minecraft.net/");
    Some(Download {
        url: format!("{}/{}", base.trim_end_matches('/'), rel),
        path: PathBuf::from(rel),
        sha1: s(lib, "sha1").map(str::to_string),
        size: lib.get("size").and_then(|v| v.as_u64()),
    })
}

fn build_plan(
    client: &reqwest::blocking::Client,
    version: &Value,
    _version_id: &str,
    base_id: &str,
    game_dir: &Path,
) -> Result<Planned, String> {
    let libs_dir = game_dir.join("libraries");
    let assets_dir = game_dir.join("assets");
    let mut downloads: Vec<Download> = Vec::new();
    let mut natives: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mut classpath: Vec<PathBuf> = Vec::new();

    if let Some(libs) = version.get("libraries").and_then(|v| v.as_array()) {
        for lib in libs {
            if !rule_allows(lib.get("rules")) {
                continue;
            }
            let downloads_obj = lib.get("downloads");
            let name = s(lib, "name").unwrap_or("");

            // format lama (<= 1.12): natives lewat map klasifier
            if let Some(map) = lib.get("natives").and_then(|v| v.as_object()) {
                if let Some(classifier) = map.get(os_name()).and_then(|v| v.as_str()) {
                    let classifier = classifier.replace(
                        "${arch}",
                        if arch_name() == "x86" { "32" } else { "64" },
                    );
                    if let Some(info) = downloads_obj
                        .and_then(|d| d.get("classifiers"))
                        .and_then(|c| c.get(&classifier))
                    {
                        if let Some(mut dl) = download_info(info) {
                            let jar = libs_dir.join(&dl.path);
                            dl.path = jar.clone();
                            downloads.push(dl);
                            natives.push((jar, extract_excludes(lib)));
                        }
                    }
                }
            }

            let artifact = downloads_obj
                .and_then(|d| d.get("artifact"))
                .and_then(download_info)
                .or_else(|| maven_download(lib));

            if let Some(mut dl) = artifact {
                let jar = libs_dir.join(&dl.path);
                dl.path = jar.clone();
                let file_name = jar
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let is_native = name.contains(":natives-") || file_name.contains("-natives-");
                downloads.push(dl);
                if is_native {
                    natives.push((jar, extract_excludes(lib)));
                } else {
                    classpath.push(jar);
                }
            }
        }
    }

    // client jar paling depan
    let client_jar = game_dir
        .join("versions")
        .join(base_id)
        .join(format!("{base_id}.jar"));
    if let Some(client_dl) = version.get("downloads").and_then(|d| d.get("client")) {
        if let Some(url) = s(client_dl, "url") {
            downloads.push(Download {
                url: url.to_string(),
                path: client_jar.clone(),
                sha1: s(client_dl, "sha1").map(str::to_string),
                size: client_dl.get("size").and_then(|v| v.as_u64()),
            });
        }
    }
    // Forge/NeoForge 1.17+ memakai bootstraplauncher: kode game berasal dari
    // client-*-srg.jar hasil installer, jadi jar vanilla tidak boleh ikut
    // classpath (keduanya mengekspor paket net.minecraft.obfuscate).
    let bootstrap_launcher = s(version, "mainClass")
        .map(|main| main.contains("BootstrapLauncher"))
        .unwrap_or(false);
    if !bootstrap_launcher {
        classpath.insert(0, client_jar);
    }

    // asset index + objects
    let mut assets_index: Option<Value> = None;
    let mut asset_index_id = String::new();
    let mut game_assets: Option<PathBuf> = None;

    if let Some(ai) = version.get("assetIndex") {
        asset_index_id = s(ai, "id").unwrap_or("").to_string();
        let index_path = assets_dir
            .join("indexes")
            .join(format!("{asset_index_id}.json"));

        let mut index_value = if index_path.exists() {
            fs::read(&index_path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        } else {
            None
        };

        if index_value.is_none() {
            if let Some(url) = s(ai, "url") {
                let value = fetch_json(client, url)?;
                if let Some(parent) = index_path.parent() {
                    fs::create_dir_all(parent).ok();
                }
                if let Ok(text) = serde_json::to_vec(&value) {
                    let _ = fs::write(&index_path, text);
                }
                index_value = Some(value);
            }
        }

        if let Some(index) = &index_value {
            if let Some(objects) = index.get("objects").and_then(|o| o.as_object()) {
                for (_name, obj) in objects {
                    let Some(hash) = s(obj, "hash") else { continue };
                    if hash.len() < 2 {
                        continue;
                    }
                    let rel = format!("{}/{}", &hash[..2], hash);
                    downloads.push(Download {
                        url: format!("{RESOURCES_URL}/{rel}"),
                        path: assets_dir.join("objects").join(&hash[..2]).join(hash),
                        sha1: Some(hash.to_string()),
                        size: obj.get("size").and_then(|v| v.as_u64()),
                    });
                }
            }
            if index.get("virtual").and_then(|v| v.as_bool()).unwrap_or(false) {
                game_assets = Some(assets_dir.join("virtual").join(&asset_index_id));
            } else if index
                .get("map_to_resources")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                game_assets = Some(game_dir.join("resources"));
            }
        }
        assets_index = index_value;
    }

    // konfigurasi log4j
    let mut log_argument = None;
    if let Some(logging) = version.get("logging").and_then(|l| l.get("client")) {
        if let Some(file) = logging.get("file") {
            let id = s(file, "id").unwrap_or("");
            let path = assets_dir.join("log_configs").join(id);
            downloads.push(Download {
                url: s(file, "url").unwrap_or("").to_string(),
                path: path.clone(),
                sha1: s(file, "sha1").map(str::to_string),
                size: file.get("size").and_then(|v| v.as_u64()),
            });
            if let Some(argument) = s(logging, "argument") {
                log_argument = Some(argument.replace("${path}", &path.display().to_string()));
            }
        }
    }

    Ok(Planned {
        downloads,
        classpath,
        natives,
        log_argument,
        assets_index,
        asset_index_id,
        game_assets,
    })
}

// ---------------------------------------------------------------------------
// Unduhan paralel
// ---------------------------------------------------------------------------

fn file_ok(dl: &Download) -> bool {
    let Ok(meta) = fs::metadata(&dl.path) else {
        return false;
    };
    if let Some(size) = dl.size {
        if meta.len() != size {
            return false;
        }
    }
    if let Some(expected) = &dl.sha1 {
        return sha1_file(&dl.path).map(|h| &h == expected).unwrap_or(false);
    }
    true
}

fn download_one(client: &reqwest::blocking::Client, dl: &Download) -> Result<(), String> {
    let bytes = fetch_bytes(client, &dl.url)?;
    if let Some(size) = dl.size {
        if bytes.len() as u64 != size {
            return Err(format!("ukuran tidak cocok ({} != {size})", bytes.len()));
        }
    }
    if let Some(expected) = &dl.sha1 {
        if &sha1_hex(&bytes) != expected {
            return Err("sha1 tidak cocok".to_string());
        }
    }
    if let Some(parent) = dl.path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let tmp = dl.path.with_extension("part");
    fs::write(&tmp, &bytes).map_err(|e| format!("tulis {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &dl.path).map_err(|e| format!("rename {}: {e}", dl.path.display()))?;
    Ok(())
}

fn download_all(
    tasks: Vec<Download>,
    workers: usize,
    cancel: Arc<AtomicBool>,
    tx: &Sender<Msg>,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    let mut unique: Vec<Download> = Vec::new();
    for task in tasks {
        if seen.insert(task.path.clone()) {
            unique.push(task);
        }
    }

    let todo: Vec<Download> = unique.into_iter().filter(|d| !file_ok(d)).collect();
    let total = todo.len();
    let _ = tx.send(Msg::Progress(0, total));
    if total == 0 {
        return Ok(());
    }

    let queue = Arc::new(Mutex::new(todo));
    let done = Arc::new(AtomicUsize::new(0));
    let errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();

    for _ in 0..workers.max(1) {
        let queue = queue.clone();
        let done = done.clone();
        let errors = errors.clone();
        let cancel = cancel.clone();
        let tx = tx.clone();

        handles.push(thread::spawn(move || {
            let client = http_client();
            loop {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                let next = queue.lock().ok().and_then(|mut q| q.pop());
                let Some(task) = next else { break };

                let result = download_one(&client, &task);
                if let Err(e) = &result {
                    if let Ok(mut list) = errors.lock() {
                        list.push(format!("{}: {e}", task.url));
                    }
                }
                let count = done.fetch_add(1, Ordering::SeqCst) + 1;
                if count <= 3 || count % 25 == 0 || count == total {
                    let _ = tx.send(Msg::Progress(count, total));
                }
            }
        }));
    }

    for handle in handles {
        let _ = handle.join();
    }

    if let Ok(list) = errors.lock() {
        if !list.is_empty() {
            let mut message = format!("{} file gagal diunduh", list.len());
            for item in list.iter().take(3) {
                message.push_str(&format!("\n  {item}"));
            }
            return Err(message);
        }
    }
    let _ = tx.send(Msg::Progress(total, total));
    Ok(())
}

// ---------------------------------------------------------------------------
// Natives + assets virtual
// ---------------------------------------------------------------------------

fn extract_natives(natives: &[(PathBuf, Vec<String>)], dir: &Path) -> Result<(), String> {
    if dir.exists() {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;

    for (jar, excludes) in natives {
        let file = File::open(jar).map_err(|e| format!("{}: {e}", jar.display()))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("zip {}: {e}", jar.display()))?;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("zip {}: {e}", jar.display()))?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            if name.starts_with("META-INF/") || excludes.iter().any(|p| name.starts_with(p)) {
                continue;
            }
            let dest = dir.join(&name);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).ok();
            }
            let mut out =
                File::create(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            io::copy(&mut entry, &mut out).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
    }
    Ok(())
}

fn materialize_virtual(plan: &Planned, base: &Path, game_dir: &Path) -> Result<(), String> {
    let Some(index) = &plan.assets_index else {
        return Ok(());
    };
    let Some(objects) = index.get("objects").and_then(|o| o.as_object()) else {
        return Ok(());
    };
    let virtual_dir = index.get("virtual").and_then(|v| v.as_bool()).unwrap_or(false);
    let map_resources = index
        .get("map_to_resources")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !virtual_dir && !map_resources {
        return Ok(());
    }

    let objects_dir = base.join("assets").join("objects");
    for (name, obj) in objects {
        let Some(hash) = s(obj, "hash") else { continue };
        if hash.len() < 2 {
            continue;
        }
        let src = objects_dir.join(&hash[..2]).join(hash);
        if !src.exists() {
            continue;
        }
        if virtual_dir {
            let dst = base
                .join("assets")
                .join("virtual")
                .join(&plan.asset_index_id)
                .join(name);
            copy_if_needed(&src, &dst)?;
        }
        if map_resources {
            let dst = game_dir.join("resources").join(name);
            copy_if_needed(&src, &dst)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

fn collect_args(items: Option<&Value>, sub: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut out = Vec::new();
    let Some(arr) = items.and_then(|v| v.as_array()) else {
        return out;
    };
    for item in arr {
        match item {
            Value::String(text) => out.push(sub(text)),
            Value::Object(_) => {
                if !rule_allows(item.get("rules")) {
                    continue;
                }
                match item.get("value") {
                    Some(Value::String(text)) => out.push(sub(text)),
                    Some(Value::Array(list)) => {
                        for v in list {
                            if let Some(text) = v.as_str() {
                                out.push(sub(text));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

fn classpath_string(paths: &[PathBuf]) -> String {
    let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
    paths
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(sep)
}

#[allow(clippy::too_many_arguments)]
fn build_command(
    version: &Value,
    version_id: &str,
    java: &Path,
    plan: &Planned,
    base: &Path,
    game_dir: &Path,
    natives_dir: &Path,
    username: &str,
    memory: u32,
    extra_jvm: &[String],
) -> Vec<String> {
    let token = random_token();
    let mut ctx: HashMap<String, String> = HashMap::new();
    let insert = |map: &mut HashMap<String, String>, key: &str, value: String| {
        map.insert(key.to_string(), value);
    };

    insert(&mut ctx, "natives_directory", natives_dir.display().to_string());
    insert(&mut ctx, "launcher_name", LAUNCHER_NAME.to_string());
    insert(&mut ctx, "launcher_version", LAUNCHER_VERSION.to_string());
    insert(&mut ctx, "classpath", classpath_string(&plan.classpath));
    insert(
        &mut ctx,
        "classpath_separator",
        if cfg!(target_os = "windows") { ";" } else { ":" }.to_string(),
    );
    insert(
        &mut ctx,
        "library_directory",
        base.join("libraries").display().to_string(),
    );
    insert(&mut ctx, "version_name", version_id.to_string());
    insert(&mut ctx, "version_type", "release".to_string());
    insert(&mut ctx, "game_directory", game_dir.display().to_string());
    insert(&mut ctx, "assets_root", base.join("assets").display().to_string());
    insert(
        &mut ctx,
        "assets_index_name",
        if plan.asset_index_id.is_empty() {
            "legacy".to_string()
        } else {
            plan.asset_index_id.clone()
        },
    );
    insert(
        &mut ctx,
        "game_assets",
        plan.game_assets
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    );
    insert(&mut ctx, "auth_player_name", username.to_string());
    insert(&mut ctx, "auth_uuid", offline_uuid(username));
    insert(&mut ctx, "auth_access_token", token.clone());
    insert(&mut ctx, "auth_session", token);
    insert(&mut ctx, "clientid", String::new());
    insert(&mut ctx, "auth_xuid", String::new());
    insert(&mut ctx, "user_type", "legacy".to_string());
    insert(&mut ctx, "user_properties", "{}".to_string());
    insert(&mut ctx, "resolution_width", "854".to_string());
    insert(&mut ctx, "resolution_height", "480".to_string());

    let substitute = |text: &str| -> String {
        let mut out = text.to_string();
        for (key, value) in &ctx {
            out = out.replace(&format!("${{{key}}}"), value);
        }
        out
    };

    let (jvm_args, game_args) = if let Some(arguments) = version.get("arguments") {
        (
            collect_args(arguments.get("jvm"), &substitute),
            collect_args(arguments.get("game"), &substitute),
        )
    } else {
        let mut jvm = vec![
            format!("-Djava.library.path={}", natives_dir.display()),
            "-cp".to_string(),
            classpath_string(&plan.classpath),
        ];
        if os_name() == "osx" {
            jvm.insert(0, "-XstartOnFirstThread".to_string());
        }
        let legacy = s(version, "minecraftArguments").unwrap_or("");
        let game = shlex::split(legacy)
            .unwrap_or_default()
            .iter()
            .map(|part| substitute(part))
            .collect();
        (jvm, game)
    };

    let mut jvm_args = jvm_args;
    if let Some(log_argument) = &plan.log_argument {
        jvm_args.push(log_argument.clone());
    }

    let main_class = s(version, "mainClass").unwrap_or("net.minecraft.client.main.Main");

    let mut cmd = Vec::new();
    cmd.push(java.display().to_string());
    cmd.extend(extra_jvm.iter().cloned());
    cmd.push(format!("-Xmx{memory}G"));
    cmd.extend(jvm_args);
    cmd.push(main_class.to_string());
    cmd.extend(game_args);
    cmd
}

// ---------------------------------------------------------------------------
// Jalankan
// ---------------------------------------------------------------------------

pub fn start_launch(cfg: Config, base: PathBuf, tx: Sender<Msg>) -> LaunchHandle {
    let handle = LaunchHandle::new();
    let worker = handle.clone();
    thread::spawn(move || {
        if let Err(err) = run_launch(&cfg, &base, &tx, &worker, true) {
            let _ = tx.send(Msg::Log("ERROR".to_string(), err.clone()));
            let _ = tx.send(Msg::Error(err));
        }
    });
    handle
}

fn run_launch(
    cfg: &Config,
    base: &Path,
    tx: &Sender<Msg>,
    handle: &LaunchHandle,
    launch_game: bool,
) -> Result<(), String> {
    let client = http_client();

    let _ = tx.send(Msg::Status("mengambil manifest…".to_string()));
    let base_id = cfg.version.clone();
    let base_version = fetch_official_version(&client, &base_id)?;
    let required = base_version
        .get("javaVersion")
        .and_then(|j| j.get("majorVersion"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let _ = tx.send(Msg::RequiredJava(required));

    let game_dir = {
        let raw = PathBuf::from(&cfg.dir);
        fs::create_dir_all(&raw).map_err(|e| format!("mkdir {}: {e}", raw.display()))?;
        fs::canonicalize(&raw).unwrap_or(raw)
    };

    let java_override = if cfg.java == "auto" || cfg.java.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(&cfg.java))
    };

    let (java, java_version) = find_java(required, java_override.as_deref(), Some(base))?;
    let _ = tx.send(Msg::ActualJava(java_version));
    if let Some(req) = required {
        if req != java_version {
            let _ = tx.send(Msg::Log(
                "WARN".to_string(),
                format!("butuh Java {req}, memakai Java {java_version}"),
            ));
        }
    }

    let (version_id, version, extra_classpath) =
        build_launch_version(&client, cfg, &base_version, &base_id, &game_dir, &java, tx)?;
    let natives_dir = game_dir.join("natives").join(&version_id);

    // Mode "OptiFine + Forge/NeoForge": jar masuk mods/.
    // Mode standalone sudah ditangani build_launch_version (jar jadi library).
    if !cfg.optifine.trim().is_empty() && !cfg.loader.trim().is_empty() {
        install_optifine_jar(
            &cfg.version,
            cfg.optifine.trim(),
            &game_dir.join("mods"),
            tx,
        )?;
    }

    let mut plan = build_plan(&client, &version, &version_id, &base_id, &game_dir)?;
    for path in extra_classpath.into_iter().rev() {
        plan.classpath.insert(0, path);
    }
    let _ = tx.send(Msg::Status(format!(
        "memeriksa {} file",
        plan.downloads.len()
    )));

    download_all(
        plan.downloads.clone(),
        8,
        handle.cancel.clone(),
        tx,
    )?;
    if handle.cancel.load(Ordering::SeqCst) {
        return Err("dibatalkan".to_string());
    }

    let _ = tx.send(Msg::Status("mengekstrak natives".to_string()));
    extract_natives(&plan.natives, &natives_dir)?;

    let _ = tx.send(Msg::Status("menyiapkan assets".to_string()));
    materialize_virtual(&plan, &game_dir, &game_dir)?;

    if !launch_game {
        let _ = tx.send(Msg::Status("siap (tanpa menjalankan)".to_string()));
        return Ok(());
    }

    let username = {
        let name = cfg.username.trim();
        if name.is_empty() { "Player" } else { name }
    };
    let extra_jvm: Vec<String> = shlex::split(&cfg.jvm_args).unwrap_or_default();

    let cmd = build_command(
        &version,
        &version_id,
        &java,
        &plan,
        &game_dir,
        &game_dir,
        &natives_dir,
        username,
        cfg.memory.clamp(1, 64),
        &extra_jvm,
    );

    let _ = tx.send(Msg::Status("menjalankan Minecraft".to_string()));
    let _ = tx.send(Msg::Running(true));

    let mut command = Command::new(&cmd[0]);
    command
        .args(&cmd[1..])
        .current_dir(&game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .map_err(|e| format!("gagal menjalankan java: {e}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    if let Ok(mut guard) = handle.child.lock() {
        *guard = Some(child);
    }

    if let Some(stdout) = stdout {
        let tx = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(Msg::GameLine(line)).is_err() {
                    break;
                }
            }
        });
    }
    if let Some(stderr) = stderr {
        let tx = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(Msg::ErrLine(line)).is_err() {
                    break;
                }
            }
        });
    }

    loop {
        if handle.cancel.load(Ordering::SeqCst) {
            if let Ok(mut guard) = handle.child.lock() {
                if let Some(child) = guard.as_mut() {
                    let _ = child.kill();
                }
            }
        }
        let status = handle
            .child
            .lock()
            .ok()
            .and_then(|mut guard| guard.as_mut().and_then(|c| c.try_wait().ok().flatten()));
        if let Some(status) = status {
            if let Ok(mut guard) = handle.child.lock() {
                guard.take();
            }
            let _ = tx.send(Msg::Exited(status.code().unwrap_or(-1)));
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Mode cek (tanpa menjalankan game)
// ---------------------------------------------------------------------------

pub fn check(cfg: &Config, base: &Path) -> Result<String, String> {
    let client = http_client();
    let base_id = cfg.version.clone();
    let base_version = fetch_official_version(&client, &base_id)?;
    let required = base_version
        .get("javaVersion")
        .and_then(|j| j.get("majorVersion"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    let game_dir = {
        let raw = PathBuf::from(&cfg.dir);
        fs::create_dir_all(&raw).ok();
        fs::canonicalize(&raw).unwrap_or(raw)
    };

    let (version_id, version) = match cfg.loader.as_str() {
        "fabric" | "quilt" if !cfg.loader_version.is_empty() => {
            let profile = loader_profile(&client, &cfg.loader, &base_id, &cfg.loader_version)?;
            let mut merged = base_version.clone();
            deep_merge(&mut merged, &profile);
            (
                format!("{base_id}-{}-{}", cfg.loader, cfg.loader_version),
                merged,
            )
        }
        "forge" | "neoforge" if !cfg.loader_version.is_empty() => {
            let id = forge_version_id(&base_id, &cfg.loader, &cfg.loader_version);
            match local_version_json(&game_dir, &id) {
                Some(child) => {
                    let mut merged = base_version.clone();
                    deep_merge(&mut merged, &child);
                    (id, merged)
                }
                None => (base_id.clone(), base_version.clone()),
            }
        }
        _ => (base_id.clone(), base_version.clone()),
    };

    let natives_dir = game_dir.join("natives").join(&version_id);
    let java_override = if cfg.java == "auto" {
        None
    } else {
        Some(PathBuf::from(&cfg.java))
    };
    let (java, java_version) = find_java(required, java_override.as_deref(), Some(base))?;
    let plan = build_plan(&client, &version, &version_id, &base_id, &game_dir)?;
    let username = if cfg.username.trim().is_empty() {
        "Player"
    } else {
        cfg.username.trim()
    };
    let cmd = build_command(
        &version,
        &version_id,
        &java,
        &plan,
        &game_dir,
        &game_dir,
        &natives_dir,
        username,
        cfg.memory.clamp(1, 64),
        &[],
    );

    let mut out = String::new();
    out.push_str(&format!("versi        : {version_id}\n"));
    out.push_str(&format!(
        "java         : {} (versi {java_version}, butuh {})\n",
        java.display(),
        required.map(|r| r.to_string()).unwrap_or_else(|| "-".to_string())
    ));
    out.push_str(&format!("folder game  : {}\n", game_dir.display()));
    out.push_str(&format!("file         : {}\n", plan.downloads.len()));
    out.push_str(&format!(
        "classpath    : {} entri\n",
        plan.classpath.len()
    ));
    out.push_str(&format!("natives      : {}\n", plan.natives.len()));
    {
        let unique_natives: HashSet<PathBuf> =
            plan.natives.iter().map(|(p, _)| p.clone()).collect();
        let assets = plan
            .downloads
            .iter()
            .filter(|d| d.path.to_string_lossy().contains("/assets/objects/"))
            .count();
        let libs = plan
            .downloads
            .iter()
            .filter(|d| d.path.to_string_lossy().contains("/libraries/"))
            .count();
        let unique: HashSet<PathBuf> = plan.downloads.iter().map(|d| d.path.clone()).collect();
        out.push_str(&format!(
            "rincian      : {} unik, asset {}, library {}, lain {}\n",
            unique.len(),
            assets,
            libs,
            plan.downloads.len().saturating_sub(assets + libs)
        ));
        out.push_str(&format!("natives unik : {}\n", unique_natives.len()));
    }
    out.push_str(&format!("classpath str: {}\n", classpath_string(&plan.classpath)));
    out.push_str("perintah:\n");
    for arg in &cmd {
        out.push_str(&format!("  {arg}\n"));
    }
    if std::env::var("DUMP_PATHS").is_ok() {
        for download in &plan.downloads {
            out.push_str(&format!("PATH {}\n", download.path.display()));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Konfigurasi + util OS
// ---------------------------------------------------------------------------

pub fn config_path(base: &Path) -> PathBuf {
    base.join("tui-config.json")
}

pub fn load_config(base: &Path, default_dir: &str) -> Config {
    if let Ok(text) = fs::read_to_string(config_path(base)) {
        if let Ok(mut cfg) = serde_json::from_str::<Config>(&text) {
            if cfg.dir.trim().is_empty() {
                cfg.dir = default_dir.to_string();
            }
            return cfg;
        }
    }
    Config {
        dir: default_dir.to_string(),
        ..Config::default()
    }
}

pub fn save_config(base: &Path, cfg: &Config) {
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(config_path(base), text);
    }
}

pub fn pick_path(kind: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let script = if kind == "dir" {
            "POSIX path of (choose folder with prompt \"Pilih folder\")"
        } else {
            "POSIX path of (choose file with prompt \"Pilih file\")"
        };
        let out = Command::new("osascript").args(["-e", script]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if path.is_empty() { None } else { Some(path) };
    }
    #[cfg(target_os = "windows")]
    {
        let script = if kind == "dir" {
            "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; if ($f.ShowDialog() -eq 'OK') { $f.SelectedPath }"
        } else {
            "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; if ($f.ShowDialog() -eq 'OK') { $f.FileName }"
        };
        let out = Command::new("powershell").args(["-NoProfile", "-Command", script]).output().ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if path.is_empty() { None } else { Some(path) };
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (program, args) = if kind == "dir" {
            (
                "zenity",
                vec!["--file-selection", "--directory", "--title=Pilih folder"],
            )
        } else {
            ("zenity", vec!["--file-selection", "--title=Pilih file"])
        };
        match Command::new(program).args(args).output() {
            Ok(out) if out.status.success() => {
                let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if path.is_empty() {
                    None
                } else {
                    Some(path)
                }
            }
            _ => None,
        }
    }
}

pub fn open_path(path: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

/// Unduh + siapkan semua file tanpa menjalankan game (untuk tes / pra-unduh).
pub fn prepare(cfg: &Config, tx: &Sender<Msg>) -> Result<(), String> {
    let handle = LaunchHandle::new();
    run_launch(cfg, Path::new(""), tx, &handle, false)
}

// ---------------------------------------------------------------------------
// Auto-install Java (Eclipse Temurin via Adoptium API)
// ---------------------------------------------------------------------------

const JAVA_FEATURES: [u32; 5] = [8, 11, 17, 21, 25];

/// Versi Java yang bisa dipasang otomatis (LTS + terbaru).
pub fn java_features() -> &'static [u32] {
    &JAVA_FEATURES
}

fn adoptium_os() -> &'static str {
    match os_name() {
        "osx" => "mac",
        "windows" => "windows",
        _ => "linux",
    }
}

fn adoptium_arch() -> &'static str {
    match arch_name() {
        "arm64" => "aarch64",
        _ => "x64",
    }
}

fn find_installed_jdk(jdks: &Path, feature: u32) -> Option<(PathBuf, u32)> {
    for bin in jdk_bins(jdks) {
        if let Some((version, _)) = java_info(&bin) {
            if version == feature {
                return Some((bin, version));
            }
        }
    }
    None
}

fn download_to_file(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    expected_size: u64,
    tx: &Sender<Msg>,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    let mut response = client
        .get(url)
        .send()
        .map_err(|e| format!("unduh {url}: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("unduh {url}: HTTP {}", response.status()));
    }
    let total = response.content_length().unwrap_or(expected_size);

    let mut file =
        File::create(dest).map_err(|e| format!("tulis {}: {e}", dest.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 128 * 1024];
    let mut done: u64 = 0;
    let mut last_step: u64 = u64::MAX;

    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|e| format!("baca stream: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|e| format!("tulis {}: {e}", dest.display()))?;
        done += read as u64;
        if total > 0 {
            let step = done * 100 / total;
            if last_step == u64::MAX || step >= last_step + 2 || done >= total {
                last_step = step;
                let _ = tx.send(Msg::Progress(done as usize, total as usize));
            }
        }
    }

    Ok(hex(&hasher.finalize()))
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    if name.ends_with(".zip") {
        let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("zip: {e}"))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| format!("zip: {e}"))?;
            let out = dest.join(entry.name());
            if entry.is_dir() {
                fs::create_dir_all(&out).ok();
                continue;
            }
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).ok();
            }
            let mut target =
                File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            io::copy(&mut entry, &mut target).map_err(|e| format!("{}: {e}", out.display()))?;
        }
        Ok(())
    } else {
        let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
        let decoder = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(decoder);
        tar.unpack(dest).map_err(|e| format!("ekstrak: {e}"))
    }
}

/// Pasang Java di background lalu kirim `JavaInstalled`.
pub fn install_java(feature: u32, base: PathBuf, tx: Sender<Msg>) {
    thread::spawn(move || {
        let _ = tx.send(Msg::JavaInstalling(feature));
        match install_java_sync(feature, &base, &tx) {
            Ok((path, version, label)) => {
                let _ = tx.send(Msg::JavaInstalled {
                    path,
                    version,
                    label,
                });
            }
            Err(err) => {
                let _ = tx.send(Msg::Error(format!("pasang Java {feature} gagal: {err}")));
            }
        }
    });
}

pub fn install_java_sync(
    feature: u32,
    base: &Path,
    tx: &Sender<Msg>,
) -> Result<(PathBuf, u32, String), String> {
    let jdks = base.join("jdks");
    fs::create_dir_all(&jdks).map_err(|e| format!("mkdir {}: {e}", jdks.display()))?;

    if let Some((path, version)) = find_installed_jdk(&jdks, feature) {
        let home = java_info(&path)
            .map(|(_, h)| h)
            .unwrap_or_else(|| path.clone());
        let _ = tx.send(Msg::Status(format!("Java {version} sudah terpasang")));
        return Ok((path.clone(), version, display_label(&path, &home)));
    }

    let client = http_client();
    let _ = tx.send(Msg::Status(format!("mengambil info Java {feature}…")));
    let url = format!(
        "https://api.adoptium.net/v3/assets/latest/{feature}/hotspot?architecture={}&image_type=jdk&os={}&vendor=eclipse",
        adoptium_arch(),
        adoptium_os()
    );
    let assets = fetch_json(&client, &url)?;
    let first = assets
        .get(0)
        .ok_or_else(|| format!("tidak ada build Java {feature} untuk platform ini"))?;
    let package = first
        .get("binary")
        .and_then(|b| b.get("package"))
        .ok_or("metadata paket tidak ada")?;
    let link = s(package, "link")
        .ok_or("link unduhan tidak ada")?
        .to_string();
    let checksum = s(package, "checksum").unwrap_or("").to_lowercase();
    let name = s(package, "name").unwrap_or("jdk-archive").to_string();
    let size = package.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

    let archive = jdks.join(format!(".{name}"));
    let _ = tx.send(Msg::Status(format!("mengunduh Java {feature}…")));
    let _ = tx.send(Msg::Progress(0, size as usize));
    let digest = download_to_file(&client, &link, &archive, size, tx)?;

    if !checksum.is_empty() && digest != checksum {
        let _ = fs::remove_file(&archive);
        return Err("checksum SHA-256 tidak cocok, unduhan dibatalkan".to_string());
    }

    let _ = tx.send(Msg::Status(format!("mengekstrak Java {feature}…")));
    extract_archive(&archive, &jdks)?;
    let _ = fs::remove_file(&archive);

    let (path, version) = find_installed_jdk(&jdks, feature)
        .ok_or_else(|| "java tidak ditemukan setelah ekstrak".to_string())?;
    let home = java_info(&path).map(|(_, h)| h).unwrap_or_else(|| jdks.clone());
    let label = display_label(&path, &home);
    let _ = tx.send(Msg::Status(format!("Java {version} terpasang")));
    Ok((path, version, label))
}

// ---------------------------------------------------------------------------
// Varian: Fabric / Quilt / Forge / NeoForge / OptiFine
// ---------------------------------------------------------------------------

fn fetch_official_version(
    client: &reqwest::blocking::Client,
    id: &str,
) -> Result<Value, String> {
    let manifest = fetch_json(client, MANIFEST_URL)?;
    let entry = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .and_then(|list| list.iter().find(|v| s(v, "id") == Some(id)))
        .cloned()
        .ok_or_else(|| format!("versi {id} tidak ditemukan di manifest"))?;
    fetch_json(client, s(&entry, "url").ok_or("url versi tidak ada")?)
}

fn local_version_json(game_dir: &Path, id: &str) -> Option<Value> {
    let path = game_dir
        .join("versions")
        .join(id)
        .join(format!("{id}.json"));
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Merge mendalam ala `inheritsFrom`: objek digabung, array ditambahkan.
fn deep_merge(base: &mut Value, child: &Value) {
    match (base, child) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                match target.get_mut(key) {
                    Some(existing) => deep_merge(existing, value),
                    None => {
                        target.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (Value::Array(target), Value::Array(source)) => target.extend(source.iter().cloned()),
        (target, source) => *target = source.clone(),
    }
}

fn version_key(text: &str) -> Vec<u32> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn fabric_loaders(
    client: &reqwest::blocking::Client,
    mc: &str,
) -> Result<Vec<(String, bool)>, String> {
    let url = format!("https://meta.fabricmc.net/v2/versions/loader/{mc}");
    let list = fetch_json(client, &url)?;
    let mut out = Vec::new();
    for item in list.as_array().cloned().unwrap_or_default() {
        let loader = item.get("loader");
        let version = loader
            .and_then(|l| l.get("version"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let stable = loader
            .and_then(|l| l.get("stable"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !version.is_empty() {
            out.push((version.to_string(), stable));
        }
    }
    Ok(out)
}

fn quilt_loaders(
    client: &reqwest::blocking::Client,
    mc: &str,
) -> Result<Vec<(String, bool)>, String> {
    let url = format!("https://meta.quiltmc.org/v3/versions/loader/{mc}");
    let list = fetch_json(client, &url)?;
    let mut out = Vec::new();
    for item in list.as_array().cloned().unwrap_or_default() {
        let version = item
            .get("loader")
            .and_then(|l| l.get("version"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !version.is_empty() {
            out.push((version.to_string(), true));
        }
    }
    Ok(out)
}

fn loader_profile(
    client: &reqwest::blocking::Client,
    kind: &str,
    mc: &str,
    loader: &str,
) -> Result<Value, String> {
    let base = if kind == "quilt" {
        "https://meta.quiltmc.org/v3/versions/loader"
    } else {
        "https://meta.fabricmc.net/v2/versions/loader"
    };
    fetch_json(client, &format!("{base}/{mc}/{loader}/profile/json"))
}

fn forge_versions(mc: &str, client: &reqwest::blocking::Client) -> Result<Vec<(String, String)>, String> {
    let promos = fetch_json(
        client,
        "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
    )?;
    let map = promos
        .get("promos")
        .and_then(|p| p.as_object())
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<(String, String)> = Vec::new();
    for (label, key) in [
        ("recommended", format!("{mc}-recommended")),
        ("latest", format!("{mc}-latest")),
    ] {
        if let Some(value) = map.get(&key).and_then(|v| v.as_str()) {
            if !out.iter().any(|(v, _)| v == value) {
                out.push((value.to_string(), label.to_string()));
            }
        }
    }
    Ok(out)
}

fn neoforge_prefix(mc: &str) -> Option<String> {
    let parts: Vec<u32> = mc.split('.').filter_map(|p| p.parse().ok()).collect();
    if parts.len() < 2 {
        return None;
    }
    if mc == "1.20.1" {
        return Some("47.1".to_string());
    }
    let major = parts[1];
    let minor = parts.get(2).copied().unwrap_or(0);
    Some(format!("{major}.{minor}"))
}

fn neoforge_versions(mc: &str, client: &reqwest::blocking::Client) -> Result<Vec<String>, String> {
    // 1.20.1 memakai artefak `net.neoforged:forge` dengan versi `1.20.1-47.1.x`.
    if mc == "1.20.1" {
        let json = fetch_json(
            client,
            "https://maven.neoforged.net/api/maven/versions/releases/net%2Fneoforged%2Fforge",
        )?;
        let prefix = "1.20.1-";
        let mut out: Vec<String> = json
            .get("versions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|v| v.starts_with(prefix))
            .map(|v| v.trim_start_matches(prefix).to_string())
            .filter(|v| v.starts_with("47.1."))
            .collect();
        out.sort_by(|a, b| version_key(b).cmp(&version_key(a)));
        out.truncate(20);
        return Ok(out);
    }

    let json = fetch_json(
        client,
        "https://maven.neoforged.net/api/maven/versions/releases/net%2Fneoforged%2Fneoforge",
    )?;
    let prefix = neoforge_prefix(mc).ok_or_else(|| format!("NeoForge tidak mendukung {mc}"))?;
    let mut out: Vec<String> = json
        .get("versions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|v| *v == prefix || v.starts_with(&format!("{prefix}.")))
        .map(str::to_string)
        .collect();
    out.sort_by(|a, b| version_key(b).cmp(&version_key(a)));
    out.truncate(20);
    Ok(out)
}

fn forge_version_id(mc: &str, loader: &str, version: &str) -> String {
    if loader == "neoforge" {
        if mc == "1.20.1" {
            // NeoForge 1.20.1 masih memakai penamaan & artefak Forge.
            format!("{mc}-forge-{version}")
        } else {
            format!("neoforge-{version}")
        }
    } else {
        format!("{mc}-forge-{version}")
    }
}

fn loader_installed(game_dir: &Path, mc: &str, loader: &str, version: &str) -> bool {
    match loader {
        "fabric" => game_dir
            .join("libraries/net/fabricmc/fabric-loader")
            .join(version)
            .join(format!("fabric-loader-{version}.jar"))
            .exists(),
        "quilt" => game_dir
            .join("libraries/org/quiltmc/quilt-loader")
            .join(version)
            .join(format!("quilt-loader-{version}.jar"))
            .exists(),
        "forge" | "neoforge" => {
            let id = forge_version_id(mc, loader, version);
            game_dir
                .join("versions")
                .join(&id)
                .join(format!("{id}.json"))
                .exists()
        }
        _ => false,
    }
}

fn optifine_options(mc: &str, mods_dir: &Path) -> Result<Vec<VariantOption>, String> {
    use optifine_api::OptiFineClient;

    let client = OptiFineClient::new().map_err(|e| e.to_string())?;
    let mut versions = client.versions_for(mc).map_err(|e| e.to_string())?;
    versions.sort_by_key(|v| std::cmp::Reverse(v.date));
    versions.truncate(20);

    Ok(versions
        .into_iter()
        .map(|version| {
            let mut note = version.channel().to_string();
            if let Some(loader) = version.modloader {
                note.push_str(&format!(" · {}", loader.as_str()));
                if let Some(ver) = &version.modloader_version {
                    note.push(' ');
                    note.push_str(ver);
                }
            }
            VariantOption {
                installed: mods_dir.join(&version.file).exists(),
                id: version.file.clone(),
                label: version.display_name(),
                note,
                loader: version
                    .modloader
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default(),
                loader_version: version.modloader_version.clone().unwrap_or_default(),
            }
        })
        .collect())
}

/// Ambil daftar pilihan varian di background.
pub fn variant_options(mc: String, kind: String, game_dir: PathBuf, tx: Sender<Msg>) {
    thread::spawn(move || {
        let client = http_client();
        let mods_dir = game_dir.join("mods");
        let result: Result<Vec<VariantOption>, String> = match kind.as_str() {
            "fabric" => fabric_loaders(&client, &mc).map(|list| {
                list.into_iter()
                    .map(|(version, stable)| VariantOption {
                        installed: loader_installed(&game_dir, &mc, "fabric", &version),
                        label: version.clone(),
                        id: version,
                        note: if stable { "stabil".to_string() } else { String::new() },
                        loader: "fabric".to_string(),
                        loader_version: String::new(),
                    })
                    .collect()
            }),
            "quilt" => quilt_loaders(&client, &mc).map(|list| {
                list.into_iter()
                    .map(|(version, _)| VariantOption {
                        installed: loader_installed(&game_dir, &mc, "quilt", &version),
                        label: version.clone(),
                        id: version,
                        note: "stabil".to_string(),
                        loader: "quilt".to_string(),
                        loader_version: String::new(),
                    })
                    .collect()
            }),
            "forge" => forge_versions(&mc, &client).map(|list| {
                list.into_iter()
                    .map(|(version, label)| VariantOption {
                        installed: loader_installed(&game_dir, &mc, "forge", &version),
                        label: format!("{version} ({label})"),
                        id: version,
                        note: String::new(),
                        loader: "forge".to_string(),
                        loader_version: String::new(),
                    })
                    .collect()
            }),
            "neoforge" => neoforge_versions(&mc, &client).map(|list| {
                list.into_iter()
                    .map(|version| VariantOption {
                        installed: loader_installed(&game_dir, &mc, "neoforge", &version),
                        label: version.clone(),
                        id: version,
                        note: String::new(),
                        loader: "neoforge".to_string(),
                        loader_version: String::new(),
                    })
                    .collect()
            }),
            "optifine" | "optifine_standalone" => optifine_options(&mc, &mods_dir),
            other => Err(format!("varian '{other}' tidak dikenal")),
        };

        match result {
            Ok(items) => {
                let _ = tx.send(Msg::VariantOptions { kind, items });
            }
            Err(message) => {
                let _ = tx.send(Msg::VariantError { kind, message });
            }
        }
    });
}

fn ensure_loader_installed(
    client: &reqwest::blocking::Client,
    cfg: &Config,
    game_dir: &Path,
    java: &Path,
    tx: &Sender<Msg>,
) -> Result<String, String> {
    let mc = cfg.version.trim();
    let version = cfg.loader_version.trim();
    if version.is_empty() {
        return Err(format!("versi {} belum dipilih", cfg.loader));
    }
    let id = forge_version_id(mc, &cfg.loader, version);
    let json_path = game_dir
        .join("versions")
        .join(&id)
        .join(format!("{id}.json"));
    if json_path.exists() {
        return Ok(id);
    }

    let profiles = game_dir.join("launcher_profiles.json");
    if !profiles.exists() {
        let _ = fs::write(&profiles, r#"{"profiles":{},"settings":{},"version":3}"#);
    }

    let (url, file_name) = if cfg.loader == "neoforge" {
        if mc == "1.20.1" {
            (
                format!("https://maven.neoforged.net/releases/net/neoforged/forge/{mc}-{version}/forge-{mc}-{version}-installer.jar"),
                format!("neoforge-{mc}-{version}-installer.jar"),
            )
        } else {
            (
                format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar"),
                format!("neoforge-{version}-installer.jar"),
            )
        }
    } else {
        (
            format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{version}/forge-{mc}-{version}-installer.jar"),
            format!("forge-{mc}-{version}-installer.jar"),
        )
    };

    let installers = game_dir.join("installers");
    fs::create_dir_all(&installers).map_err(|e| format!("mkdir {}: {e}", installers.display()))?;
    let installer_path = installers.join(file_name);

    if !installer_path.exists() {
        let _ = tx.send(Msg::Status(format!(
            "mengunduh installer {} {}…",
            cfg.loader, version
        )));
        let bytes = fetch_bytes(client, &url)?;
        fs::write(&installer_path, bytes)
            .map_err(|e| format!("tulis installer: {e}"))?;
    }

    let _ = tx.send(Msg::Status(format!(
        "memasang {} {} (beberapa menit)…",
        cfg.loader, version
    )));
    let output = Command::new(java)
        .arg("-Djava.awt.headless=true")
        .arg("-jar")
        .arg(&installer_path)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .output()
        .map_err(|e| format!("jalankan installer: {e}"))?;

    if !output.status.success() || !json_path.exists() {
        let mut text = String::from_utf8_lossy(&output.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        let tail: Vec<&str> = text.lines().rev().take(6).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "installer {} {} gagal:\n{}",
            cfg.loader,
            version,
            tail.join("\n")
        ));
    }

    let _ = tx.send(Msg::Status(format!(
        "{} {} terpasang",
        cfg.loader, version
    )));
    Ok(id)
}

fn install_optifine_jar(
    mc: &str,
    file: &str,
    mods_dir: &Path,
    tx: &Sender<Msg>,
) -> Result<PathBuf, String> {
    let _ = mc;
    let target = mods_dir.join(file);
    if target.exists() {
        return Ok(target);
    }
    use optifine_api::OptiFineClient;

    let _ = tx.send(Msg::Status(format!("mengunduh {file}…")));
    let client = OptiFineClient::new().map_err(|e| e.to_string())?;
    let version = client
        .find(file)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("build OptiFine {file} tidak ditemukan"))?;
    let path = client
        .download_file(&version, mods_dir)
        .map_err(|e| format!("unduh OptiFine: {e}"))?;
    let _ = tx.send(Msg::Status("OptiFine terpasang di mods/".to_string()));
    Ok(path)
}

fn optifine_lib_version(file: &str) -> String {
    file.trim_start_matches("OptiFine_")
        .trim_end_matches(".jar")
        .to_string()
}

/// Unduh OptiFine lalu siapkan versi standalone (tanpa Forge):
/// jar disimpan di `libraries/optifine/OptiFine/<ver>/` dan `launchwrapper-of`
/// yang tertanam di dalam jar diekstrak ke `libraries/optifine/launchwrapper-of/`.
fn install_optifine_standalone(
    game_dir: &Path,
    file: &str,
    tx: &Sender<Msg>,
) -> Result<(PathBuf, PathBuf), String> {
    use optifine_api::OptiFineClient;

    let version = optifine_lib_version(file);
    let libs = game_dir.join("libraries");
    let of_dir = libs.join("optifine").join("OptiFine").join(&version);
    let of_jar = of_dir.join(format!("OptiFine-{version}.jar"));

    if !of_jar.exists() {
        let _ = tx.send(Msg::Status(format!("mengunduh {file}…")));
        let client = OptiFineClient::new().map_err(|e| e.to_string())?;
        let build = client
            .find(file)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("build OptiFine {file} tidak ditemukan"))?;
        fs::create_dir_all(&of_dir)
            .map_err(|e| format!("mkdir {}: {e}", of_dir.display()))?;
        let mut out =
            File::create(&of_jar).map_err(|e| format!("tulis {}: {e}", of_jar.display()))?;
        client
            .download_to(&build, &mut out)
            .map_err(|e| format!("unduh OptiFine: {e}"))?;
    }

    // launchwrapper-of tertanam di dalam jar OptiFine.
    let mut archive = zip::ZipArchive::new(
        File::open(&of_jar).map_err(|e| format!("{}: {e}", of_jar.display()))?,
    )
    .map_err(|e| format!("zip OptiFine: {e}"))?;

    let mut wrapper_name: Option<String> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("zip OptiFine: {e}"))?;
        let name = entry.name().to_string();
        if name.starts_with("launchwrapper-of-") && name.ends_with(".jar") {
            wrapper_name = Some(name);
            break;
        }
    }

    let name = wrapper_name.ok_or_else(|| {
        "jar OptiFine ini tidak menyertakan launchwrapper-of; pakai mode Forge".to_string()
    })?;
    let wrapper_version = name
        .trim_start_matches("launchwrapper-of-")
        .trim_end_matches(".jar")
        .to_string();
    let wrapper_dir = libs
        .join("optifine")
        .join("launchwrapper-of")
        .join(&wrapper_version);
    let wrapper_jar = wrapper_dir.join(&name);

    if !wrapper_jar.exists() {
        fs::create_dir_all(&wrapper_dir)
            .map_err(|e| format!("mkdir {}: {e}", wrapper_dir.display()))?;
        let mut entry = archive
            .by_name(&name)
            .map_err(|e| format!("launchwrapper-of: {e}"))?;
        let mut out = File::create(&wrapper_jar)
            .map_err(|e| format!("tulis {}: {e}", wrapper_jar.display()))?;
        io::copy(&mut entry, &mut out)
            .map_err(|e| format!("ekstrak {}: {e}", wrapper_jar.display()))?;
    }

    let _ = tx.send(Msg::Status("OptiFine standalone siap".to_string()));
    Ok((of_jar, wrapper_jar))
}

fn build_launch_version(
    client: &reqwest::blocking::Client,
    cfg: &Config,
    base_version: &Value,
    base_id: &str,
    game_dir: &Path,
    java: &Path,
    tx: &Sender<Msg>,
) -> Result<(String, Value, Vec<PathBuf>), String> {
    // OptiFine standalone: tanpa loader, cukup tweakClass + launchwrapper.
    if !cfg.optifine.trim().is_empty() && cfg.loader.trim().is_empty() {
        let file = cfg.optifine.trim();
        let (optifine_jar, wrapper_jar) =
            install_optifine_standalone(game_dir, file, tx)?;

        let mut merged = base_version.clone();
        let object = merged.as_object_mut().ok_or("version json bukan object")?;
        object.insert(
            "mainClass".to_string(),
            Value::String("net.minecraft.launchwrapper.Launch".to_string()),
        );

        if object.get("arguments").is_some() {
            let arguments = object
                .get_mut("arguments")
                .and_then(|a| a.as_object_mut())
                .ok_or("arguments tidak valid")?;
            let game = arguments
                .entry("game".to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(list) = game.as_array_mut() {
                list.push(Value::String("--tweakClass".to_string()));
                list.push(Value::String("optifine.OptiFineTweaker".to_string()));
            }
        } else {
            let legacy = object
                .get("minecraftArguments")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            object.insert(
                "minecraftArguments".to_string(),
                Value::String(format!("{legacy} --tweakClass optifine.OptiFineTweaker")),
            );
        }

        let id = format!("{base_id}-OptiFine-{}", optifine_lib_version(file));
        return Ok((id, merged, vec![wrapper_jar, optifine_jar]));
    }

    match cfg.loader.as_str() {
        "" => Ok((base_id.to_string(), base_version.clone(), Vec::new())),
        "fabric" | "quilt" => {
            if cfg.loader_version.trim().is_empty() {
                return Err(format!("versi {} belum dipilih", cfg.loader));
            }
            let _ = tx.send(Msg::Status(format!(
                "menyiapkan {} {}…",
                cfg.loader, cfg.loader_version
            )));
            let profile = loader_profile(client, &cfg.loader, base_id, &cfg.loader_version)?;
            let mut merged = base_version.clone();
            deep_merge(&mut merged, &profile);
            Ok((
                format!("{base_id}-{}-{}", cfg.loader, cfg.loader_version),
                merged,
                Vec::new(),
            ))
        }
        "forge" | "neoforge" => {
            let id = ensure_loader_installed(client, cfg, game_dir, java, tx)?;
            let child = local_version_json(game_dir, &id)
                .or_else(|| local_version_json(game_dir, base_id))
                .ok_or_else(|| format!("version json {id} tidak ditemukan"))?;
            let mut merged = base_version.clone();
            deep_merge(&mut merged, &child);
            Ok((id, merged, Vec::new()))
        }
        other => Err(format!("loader '{other}' tidak dikenal")),
    }
}
