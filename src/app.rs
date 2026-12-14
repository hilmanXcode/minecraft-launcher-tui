//! State aplikasi TUI + input & penanganan pesan dari engine.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub use crate::engine::Config;
use crate::engine::{self, JavaEntry, LaunchHandle, Msg, VersionEntry};

pub const FIELD_LABELS: [&str; 7] = [
    "Versi",
    "Nama",
    "RAM (GB)",
    "Java",
    "Folder game",
    "JVM args",
    "Varian",
];
pub const ITEM_COUNT: usize = 11;
pub const START: usize = 7;
pub const STOP: usize = 8;
pub const OPEN: usize = 9;
pub const QUIT: usize = 10;

pub enum Mode {
    Normal,
    Edit {
        field: usize,
        buffer: String,
        cursor: usize,
    },
    PickVersion {
        filter: String,
        index: usize,
    },
    PickJava {
        index: usize,
    },
    PickJavaDownload {
        index: usize,
    },
    PickVariant {
        index: usize,
    },
    PickVariantVersion {
        index: usize,
    },
}

#[derive(Clone)]
pub struct LogLine {
    pub level: String,
    pub text: String,
}

pub struct App {
    pub base: PathBuf,
    pub cfg: Config,
    pub versions: Vec<VersionEntry>,
    pub javas: Vec<JavaEntry>,
    pub loaded_versions: bool,
    pub focus: usize,
    pub mode: Mode,
    pub logs: Vec<LogLine>,
    pub status: String,
    pub progress: Option<(usize, usize)>,
    pub running: bool,
    pub required_java: Option<u32>,
    pub java_used: Option<u32>,
    pub log_scroll: usize,
    pub quit: bool,
    pub installing_java: bool,
    pub variant_items: Vec<engine::VariantOption>,
    pub variant_kind: String,
    pub variant_loading: bool,
    handle: Option<LaunchHandle>,
    parser: LogParser,
}

impl App {
    pub fn new(base: PathBuf, cfg: Config) -> Self {
        Self {
            base,
            cfg,
            versions: Vec::new(),
            javas: Vec::new(),
            loaded_versions: false,
            focus: START,
            mode: Mode::Normal,
            logs: Vec::new(),
            status: "memuat data…".to_string(),
            progress: None,
            running: false,
            required_java: None,
            java_used: None,
            log_scroll: 0,
            quit: false,
            installing_java: false,
            variant_items: Vec::new(),
            variant_kind: String::new(),
            variant_loading: false,
            handle: None,
            parser: LogParser::new(),
        }
    }

    // ---------------------------------------------------------------- config

    pub fn field_value(&self, index: usize) -> String {
        match index {
            0 => self.cfg.version.clone(),
            1 => self.cfg.username.clone(),
            2 => self.cfg.memory.to_string(),
            3 => self.java_label(),
            4 => self.cfg.dir.clone(),
            5 => {
                if self.cfg.jvm_args.trim().is_empty() {
                    "—".to_string()
                } else {
                    self.cfg.jvm_args.clone()
                }
            }
            6 => self.variant_label(),
            _ => String::new(),
        }
    }

    /// Ringkasan varian untuk kolom "Varian".
    pub fn variant_label(&self) -> String {
        let mut label = match self.cfg.loader.as_str() {
            "" if !self.cfg.optifine.is_empty() => "OptiFine (standalone)".to_string(),
            "" => "Vanilla".to_string(),
            "fabric" => format!("Fabric {}", self.cfg.loader_version),
            "quilt" => format!("Quilt {}", self.cfg.loader_version),
            "forge" => format!("Forge {}", self.cfg.loader_version),
            "neoforge" => format!("NeoForge {}", self.cfg.loader_version),
            other => other.to_string(),
        };
        if !self.cfg.optifine.is_empty() {
            label.push_str(" + OptiFine");
        }
        label
    }

    pub fn java_label(&self) -> String {
        if self.cfg.java == "auto" || self.cfg.java.trim().is_empty() {
            match self.auto_java() {
                Some(j) => format!("Otomatis · Java {}", j.version),
                None => "Otomatis".to_string(),
            }
        } else {
            match self.javas.iter().find(|j| j.path == self.cfg.java) {
                Some(java) => format!("{} · Java {}", java.label, java.version),
                None => jdk_label_from_path(&self.cfg.java),
            }
        }
    }

    /// Java yang akan dipilih engine untuk versi ini.
    pub fn auto_java(&self) -> Option<&JavaEntry> {
        let mut sorted: Vec<&JavaEntry> = self.javas.iter().collect();
        sorted.sort_by_key(|j| j.version);
        if let Some(req) = self.required_java {
            if let Some(exact) = sorted.iter().find(|j| j.version == req) {
                return Some(*exact);
            }
            if let Some(newer) = sorted.iter().find(|j| j.version > req) {
                return Some(*newer);
            }
        }
        sorted.last().copied()
    }

    fn commit_field(&mut self, field: usize, value: String) {
        match field {
            1 => {
                let name = value.trim().to_string();
                self.cfg.username = if name.is_empty() {
                    "Player".to_string()
                } else {
                    name
                };
            }
            2 => match value.trim().parse::<u32>() {
                Ok(n) => self.cfg.memory = n.clamp(1, 64),
                Err(_) => self.status = "RAM harus angka (GB)".to_string(),
            },
            4 => {
                let v = value.trim();
                if !v.is_empty() {
                    self.cfg.dir = v.to_string();
                }
            }
            5 => self.cfg.jvm_args = value.trim().to_string(),
            _ => {}
        }
        engine::save_config(&self.base, &self.cfg);
    }

    // ------------------------------------------------------------------ data

    pub fn filtered(&self, filter: &str) -> Vec<&VersionEntry> {
        let needle = filter.to_lowercase();
        self.versions
            .iter()
            .filter(|v| needle.is_empty() || v.id.to_lowercase().contains(&needle))
            .collect()
    }

    pub fn java_entries(&self) -> Vec<String> {
        let mut items = vec!["Otomatis (pilih terbaik)".to_string()];
        for j in &self.javas {
            items.push(format!("Java {} — {}", j.version, j.label));
        }
        items.push("Unduh & pasang Java…".to_string());
        items.push("Pilih file lain…".to_string());
        items
    }

    /// Apakah versi Java (major) sudah ada di folder `jdks` hasil auto-install.
    pub fn java_installed(&self, feature: u32) -> bool {
        self.javas
            .iter()
            .any(|j| j.version == feature && j.path.contains("jdks"))
    }

    pub fn push_log(&mut self, level: &str, text: &str) {
        if self.logs.len() > 5000 {
            self.logs.drain(0..1000);
        }
        self.logs.push(LogLine {
            level: level.to_string(),
            text: text.to_string(),
        });
    }

    // ---------------------------------------------------------------- pesan

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::GameLine(line) => {
                for (level, text) in self.parser.feed(&line) {
                    self.push_log(&level, &text);
                }
            }
            Msg::ErrLine(line) => {
                let text = line.trim_end();
                if !text.is_empty() {
                    self.push_log("SYS", text);
                }
            }
            Msg::Log(level, text) => self.push_log(&level, &text),
            Msg::Progress(done, total) => {
                if total == 0 {
                    self.progress = None;
                    if !self.installing_java {
                        self.status = "semua file sudah ada".to_string();
                    }
                } else {
                    self.progress = Some((done, total));
                    if !self.installing_java {
                        self.status = format!("mengunduh… {done}/{total}");
                    }
                }
            }
            Msg::Status(text) => self.status = text,
            Msg::Running(flag) => self.running = flag,
            Msg::RequiredJava(required) => self.required_java = required,
            Msg::ActualJava(version) => self.java_used = Some(version),
            Msg::Versions(list) => {
                self.loaded_versions = true;
                if self.cfg.version.trim().is_empty() {
                    if let Some(first) = list.iter().find(|v| v.kind == "release") {
                        self.cfg.version = first.id.clone();
                    }
                }
                self.versions = list;
                self.status = "siap".to_string();
            }
            Msg::Javas(list) => self.javas = list,
            Msg::VersionInfo(required) => self.required_java = required,
            Msg::VariantOptions { kind, items } => {
                self.variant_kind = kind;
                self.variant_items = items;
                self.variant_loading = false;
            }
            Msg::VariantError { kind, message } => {
                self.variant_loading = false;
                self.push_log("ERROR", &format!("{kind}: {message}"));
                self.status = message;
            }
            Msg::JavaInstalling(feature) => {
                self.installing_java = true;
                self.progress = None;
                self.status = format!("menyiapkan Java {feature}…");
            }
            Msg::JavaInstalled {
                path,
                version,
                label,
            } => {
                self.installing_java = false;
                self.progress = None;
                let path = path.display().to_string();
                if !self.javas.iter().any(|j| j.path == path) {
                    self.javas.push(JavaEntry {
                        path: path.clone(),
                        version,
                        label: label.clone(),
                    });
                    self.javas.sort_by(|a, b| {
                        b.version
                            .cmp(&a.version)
                            .then_with(|| a.label.cmp(&b.label))
                    });
                }
                self.cfg.java = path;
                engine::save_config(&self.base, &self.cfg);
                self.status = format!("Java {version} ({label}) siap dipakai");
                self.push_log("INFO", &format!("Java {version} terpasang: {label}"));
            }
            Msg::Error(text) => {
                self.push_log("ERROR", &text);
                self.status = text;
                self.running = false;
                self.installing_java = false;
            }
            Msg::Exited(code) => {
                self.running = false;
                self.progress = None;
                self.status = format!("selesai (kode {code})");
                self.handle = None;
            }
            Msg::Fatal(text) => {
                self.push_log("ERROR", &text);
                self.status = "gagal memuat data".to_string();
            }
        }
    }

    // ---------------------------------------------------------------- aksi

    pub fn start(&mut self, tx: &Sender<Msg>) {
        if self.running {
            self.status = "masih berjalan — tekan x untuk berhenti".to_string();
            return;
        }
        if self.cfg.version.trim().is_empty() {
            self.status = "versi belum dipilih".to_string();
            return;
        }
        engine::save_config(&self.base, &self.cfg);
        self.progress = None;
        self.running = true;
        self.status = "menyiapkan…".to_string();
        self.log_scroll = 0;
        self.push_log("SYS", "── memulai Minecraft ──");
        self.handle = Some(engine::start_launch(
            self.cfg.clone(),
            self.base.clone(),
            tx.clone(),
        ));
    }

    pub fn stop(&mut self) {
        if let Some(handle) = &self.handle {
            if handle.is_running() {
                handle.stop();
                self.status = "menghentikan…".to_string();
                self.push_log("SYS", "menghentikan Minecraft…");
            }
        }
    }

    pub fn open_folder(&mut self) {
        let dir = self.cfg.dir.clone();
        std::fs::create_dir_all(&dir).ok();
        engine::open_path(&dir);
    }

    pub fn shutdown(&mut self) {
        if let Some(handle) = &self.handle {
            handle.stop();
        }
        self.handle = None;
    }

    // ---------------------------------------------------------------- input

    pub fn on_key(&mut self, key: KeyEvent, tx: &Sender<Msg>) {
        let mode = std::mem::replace(&mut self.mode, Mode::Normal);
        match mode {
            Mode::Normal => self.key_normal(key, tx),
            Mode::Edit {
                field,
                buffer,
                cursor,
            } => self.key_edit(key, field, buffer, cursor),
            Mode::PickVersion { filter, index } => self.key_pick_version(key, filter, index, tx),
            Mode::PickJava { index } => self.key_pick_java(key, index),
            Mode::PickJavaDownload { index } => self.key_pick_java_download(key, index, tx),
            Mode::PickVariant { index } => self.key_pick_variant(key, index, tx),
            Mode::PickVariantVersion { index } => {
                self.key_pick_variant_version(key, index, tx)
            }
        }
    }

    fn key_normal(&mut self, key: KeyEvent, tx: &Sender<Msg>) {
        match key.code {
            KeyCode::Up | KeyCode::BackTab => {
                self.focus = (self.focus + ITEM_COUNT - 1) % ITEM_COUNT;
            }
            KeyCode::Down | KeyCode::Tab => {
                self.focus = (self.focus + 1) % ITEM_COUNT;
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.activate(tx),
            KeyCode::Char('s') => self.start(tx),
            KeyCode::Char('x') => self.stop(),
            KeyCode::Char('o') => self.open_folder(),
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.quit = true;
            }
            KeyCode::Char('p') => match self.focus {
                3 => {
                    if let Some(path) = engine::pick_path("file") {
                        self.cfg.java = path;
                        engine::save_config(&self.base, &self.cfg);
                    }
                }
                4 => {
                    if let Some(path) = engine::pick_path("dir") {
                        self.cfg.dir = path;
                        engine::save_config(&self.base, &self.cfg);
                    }
                }
                _ => {}
            },
            KeyCode::PageUp => self.log_scroll = self.log_scroll.saturating_add(5),
            KeyCode::PageDown => self.log_scroll = self.log_scroll.saturating_sub(5),
            KeyCode::End => self.log_scroll = 0,
            KeyCode::Home => self.log_scroll = self.logs.len(),
            _ => {}
        }
    }

    fn activate(&mut self, tx: &Sender<Msg>) {
        match self.focus {
            0 => {
                self.mode = Mode::PickVersion {
                    filter: String::new(),
                    index: 0,
                };
            }
            1 | 2 | 4 | 5 => {
                let buffer = match self.focus {
                    2 => self.cfg.memory.to_string(),
                    5 => self.cfg.jvm_args.clone(),
                    _ => self.field_value(self.focus),
                };
                let cursor = buffer.chars().count();
                self.mode = Mode::Edit {
                    field: self.focus,
                    buffer,
                    cursor,
                };
            }
            3 => {
                let index = if self.cfg.java == "auto" { 0 } else { 1 };
                self.mode = Mode::PickJava { index };
            }
            6 => {
                let index = match self.cfg.loader.as_str() {
                    "fabric" => 1,
                    "quilt" => 2,
                    "forge" => 3,
                    "neoforge" => 4,
                    "" if !self.cfg.optifine.is_empty() => 6,
                    _ if !self.cfg.optifine.is_empty() => 5,
                    _ => 0,
                };
                self.mode = Mode::PickVariant { index };
            }
            START => self.start(tx),
            STOP => self.stop(),
            OPEN => self.open_folder(),
            QUIT => self.quit = true,
            _ => {}
        }
    }

    fn key_edit(&mut self, key: KeyEvent, field: usize, mut buffer: String, mut cursor: usize) {
        let mut chars: Vec<char> = buffer.chars().collect();
        let mut done = false;

        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Enter => {
                buffer = chars.iter().collect();
                self.commit_field(field, buffer);
                done = true;
            }
            KeyCode::Backspace => {
                if cursor > 0 {
                    cursor -= 1;
                    chars.remove(cursor);
                }
            }
            KeyCode::Delete => {
                if cursor < chars.len() {
                    chars.remove(cursor);
                }
            }
            KeyCode::Left => cursor = cursor.saturating_sub(1),
            KeyCode::Right => cursor = (cursor + 1).min(chars.len()),
            KeyCode::Home => cursor = 0,
            KeyCode::End => cursor = chars.len(),
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                chars.insert(cursor.min(chars.len()), c);
                cursor += 1;
            }
            _ => {}
        }

        if !done {
            buffer = chars.iter().collect();
            self.mode = Mode::Edit {
                field,
                buffer,
                cursor,
            };
        }
    }

    fn key_pick_version(
        &mut self,
        key: KeyEvent,
        mut filter: String,
        mut index: usize,
        tx: &Sender<Msg>,
    ) {
        let mut done = false;
        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Enter => {
                let selected = {
                    let list = self.filtered(&filter);
                    list.get(index.min(list.len().saturating_sub(1)))
                        .map(|v| v.id.clone())
                };
                if let Some(id) = selected {
                    self.cfg.version = id.clone();
                    self.required_java = None;
                    self.cfg.loader.clear();
                    self.cfg.loader_version.clear();
                    self.cfg.optifine.clear();
                    engine::save_config(&self.base, &self.cfg);
                    engine::version_info(id, tx.clone());
                }
                done = true;
            }
            KeyCode::Up => index = index.saturating_sub(1),
            KeyCode::Down => index = index.saturating_add(1),
            KeyCode::PageUp => index = index.saturating_sub(10),
            KeyCode::PageDown => index = index.saturating_add(10),
            KeyCode::Home => index = 0,
            KeyCode::End => index = usize::MAX,
            KeyCode::Backspace => {
                filter.pop();
                index = 0;
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                filter.push(c);
                index = 0;
            }
            _ => {}
        }

        if !done {
            let len = self.filtered(&filter).len();
            self.mode = Mode::PickVersion {
                filter,
                index: index.min(len.saturating_sub(1)),
            };
        }
    }

    fn key_pick_java(&mut self, key: KeyEvent, mut index: usize) {
        let entries = self.java_entries();
        let mut done = false;

        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Up => index = index.saturating_sub(1),
            KeyCode::Down => index = index.saturating_add(1),
            KeyCode::Enter => {
                let idx = index.min(entries.len().saturating_sub(1));
                if idx == 0 {
                    self.cfg.java = "auto".to_string();
                    engine::save_config(&self.base, &self.cfg);
                } else if idx <= self.javas.len() {
                    self.cfg.java = self.javas[idx - 1].path.clone();
                    engine::save_config(&self.base, &self.cfg);
                } else if idx == self.javas.len() + 1 {
                    self.mode = Mode::PickJavaDownload { index: 0 };
                } else if let Some(path) = engine::pick_path("file") {
                    self.cfg.java = path;
                    engine::save_config(&self.base, &self.cfg);
                }
                done = true;
            }
            _ => {}
        }

        if !done {
            self.mode = Mode::PickJava {
                index: index.min(entries.len().saturating_sub(1)),
            };
        }
    }
}

// ---------------------------------------------------------------------------
// Parser output game (log4j XML layout -> baris ringkas)
// ---------------------------------------------------------------------------

pub struct LogParser {
    in_event: bool,
    level: String,
    message: String,
    throwable: String,
}

impl LogParser {
    pub fn new() -> Self {
        Self {
            in_event: false,
            level: "INFO".to_string(),
            message: String::new(),
            throwable: String::new(),
        }
    }

    pub fn feed(&mut self, line: &str) -> Vec<(String, String)> {
        let trimmed = line.trim();

        if let Some(rest) = trimmed.strip_prefix("<log4j:Event") {
            self.in_event = true;
            self.level = attr(rest, "level").unwrap_or_else(|| "INFO".to_string());
            self.message.clear();
            self.throwable.clear();
            return Vec::new();
        }

        if self.in_event {
            if trimmed.starts_with("</log4j:Event") {
                self.in_event = false;
                let mut out = Vec::new();
                if !self.message.is_empty() {
                    out.push((self.level.clone(), self.message.clone()));
                }
                if !self.throwable.is_empty() {
                    for (i, l) in self.throwable.lines().enumerate() {
                        if i > 12 {
                            break;
                        }
                        let t = l.trim_end();
                        if !t.is_empty() {
                            out.push(("TRACE".to_string(), t.to_string()));
                        }
                    }
                }
                self.message.clear();
                self.throwable.clear();
                return out;
            }

            if let Some(rest) = trimmed.strip_prefix("<log4j:Message><![CDATA[") {
                let content = rest.strip_suffix("]]></log4j:Message>").unwrap_or(rest);
                self.message = content.to_string();
            } else if let Some(rest) = trimmed.strip_prefix("<log4j:Throwable><![CDATA[") {
                self.throwable = rest.to_string();
            } else if !self.throwable.is_empty() && !trimmed.starts_with("</log4j:Throwable") {
                self.throwable.push('\n');
                self.throwable.push_str(trimmed);
            }
            return Vec::new();
        }

        if trimmed.is_empty() {
            return Vec::new();
        }
        vec![("RAW".to_string(), line.to_string())]
    }
}

fn attr(text: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Tebak nama JDK dari path (untuk path yang dipilih manual dan belum terdeteksi).
fn jdk_label_from_path(path: &str) -> String {
    let path = std::path::Path::new(path);
    let home = path.parent().and_then(|bin| bin.parent()).unwrap_or(path);
    let mut base = home;
    if home
        .file_name()
        .map(|name| name.eq_ignore_ascii_case("Home"))
        .unwrap_or(false)
    {
        if let Some(parent) = home.parent() {
            base = parent;
        }
    }
    let raw = base
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let trimmed = raw.strip_suffix(".jdk").unwrap_or(&raw).to_string();
    if trimmed.is_empty() {
        "java".to_string()
    } else {
        trimmed
    }
}

impl App {
    fn key_pick_java_download(&mut self, key: KeyEvent, mut index: usize, tx: &Sender<Msg>) {
        let features = crate::engine::java_features();
        let mut done = false;

        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Up => index = index.saturating_sub(1),
            KeyCode::Down => index = index.saturating_add(1),
            KeyCode::Enter => {
                let idx = index.min(features.len().saturating_sub(1));
                let feature = features[idx];
                self.installing_java = true;
                self.status = format!("menyiapkan Java {feature}…");
                self.progress = None;
                self.push_log("SYS", &format!("memasang Java {feature}…"));
                engine::install_java(feature, self.base.clone(), tx.clone());
                done = true;
            }
            _ => {}
        }

        if !done {
            self.mode = Mode::PickJavaDownload {
                index: index.min(features.len().saturating_sub(1)),
            };
        }
    }
}

impl App {
    fn key_pick_variant(&mut self, key: KeyEvent, mut index: usize, tx: &Sender<Msg>) {
        const KINDS: [(&str, &str); 7] = [
            ("", "Vanilla"),
            ("fabric", "Fabric"),
            ("quilt", "Quilt"),
            ("forge", "Forge"),
            ("neoforge", "NeoForge"),
            ("optifine", "OptiFine + Forge/NeoForge"),
            ("optifine_standalone", "OptiFine standalone"),
        ];
        let mut done = false;

        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Up => index = index.saturating_sub(1),
            KeyCode::Down => index = index.saturating_add(1),
            KeyCode::Enter => {
                let idx = index.min(KINDS.len() - 1);
                let (kind, label) = KINDS[idx];
                if kind.is_empty() {
                    self.cfg.loader.clear();
                    self.cfg.loader_version.clear();
                    self.cfg.optifine.clear();
                    engine::save_config(&self.base, &self.cfg);
                    self.status = "varian: Vanilla".to_string();
                } else {
                    self.variant_kind = kind.to_string();
                    self.variant_items.clear();
                    self.variant_loading = true;
                    self.status = format!("memuat {label} untuk {}…", self.cfg.version);
                    engine::variant_options(
                        self.cfg.version.clone(),
                        kind.to_string(),
                        PathBuf::from(&self.cfg.dir),
                        tx.clone(),
                    );
                    self.mode = Mode::PickVariantVersion { index: 0 };
                }
                done = true;
            }
            _ => {}
        }

        if !done {
            self.mode = Mode::PickVariant { index: index.min(KINDS.len() - 1) };
        }
    }

    fn key_pick_variant_version(&mut self, key: KeyEvent, mut index: usize, _tx: &Sender<Msg>) {
        let len = self.variant_items.len();
        let mut done = false;

        match key.code {
            KeyCode::Esc => done = true,
            KeyCode::Up => index = index.saturating_sub(1),
            KeyCode::Down => index = index.saturating_add(1),
            KeyCode::Enter => {
                if let Some(item) = self.variant_items.get(index.min(len.saturating_sub(1))).cloned()
                {
                    if self.variant_kind == "optifine" {
                        if item.loader.is_empty() || item.loader_version.is_empty() {
                            self.status = "build OptiFine ini belum punya Forge/NeoForge".to_string();
                        } else {
                            self.cfg.loader = item.loader.clone();
                            self.cfg.loader_version = item.loader_version.clone();
                            self.cfg.optifine = item.id.clone();
                            engine::save_config(&self.base, &self.cfg);
                            self.status = format!(
                                "{} + {} {}",
                                item.label, item.loader, item.loader_version
                            );
                        }
                    } else if self.variant_kind == "optifine_standalone" {
                        self.cfg.loader.clear();
                        self.cfg.loader_version.clear();
                        self.cfg.optifine = item.id.clone();
                        engine::save_config(&self.base, &self.cfg);
                        self.status = format!("{} (standalone)", item.label);
                    } else {
                        self.cfg.loader = self.variant_kind.clone();
                        self.cfg.loader_version = item.id.clone();
                        self.cfg.optifine.clear();
                        engine::save_config(&self.base, &self.cfg);
                        self.status = format!(
                            "{} {} untuk {}",
                            self.variant_kind, item.id, self.cfg.version
                        );
                    }
                }
                done = true;
            }
            _ => {}
        }

        if !done {
            self.mode = Mode::PickVariantVersion {
                index: index.min(len.saturating_sub(1)),
            };
        }
    }
}
