//! Launcher Minecraft offline mandiri (Rust + Ratatui).
//!
//! Tidak butuh Python: manifest, unduhan, verifikasi SHA-1, ekstrak natives,
//! dan eksekusi Java semuanya di dalam binary ini.

mod app;
mod engine;
mod ui;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::Terminal;

use app::{App, Config, Mode};

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let default_dir = base.join("game").to_string_lossy().to_string();
    let mut cfg = engine::load_config(&base, &default_dir);
    let mut check = false;
    let mut prepare = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" | "--dry-run" => check = true,
            "--prepare" => prepare = true,
            "--dir" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.dir = value.clone();
                }
            }
            "--version" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.version = value.clone();
                }
            }
            "--username" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.username = value.clone();
                }
            }
            "--java" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.java = value.clone();
                }
            }
            "--loader" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.loader = value.clone();
                }
            }
            "--loader-version" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.loader_version = value.clone();
                }
            }
            "--optifine" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    cfg.optifine = value.clone();
                }
            }
            "--variants" => {
                i += 1;
                if let Some(kind) = args.get(i) {
                    let (tx, rx) = channel();
                    engine::variant_options(
                        cfg.version.clone(),
                        kind.clone(),
                        PathBuf::from(&cfg.dir),
                        tx,
                    );
                    loop {
                        match rx.recv_timeout(std::time::Duration::from_secs(60)) {
                            Ok(engine::Msg::VariantOptions { kind, items }) => {
                                println!("{kind}: {} pilihan", items.len());
                                for item in items {
                                    println!(
                                        "  {:<28} {:<20} {}",
                                        item.label,
                                        item.note,
                                        if item.installed { "terpasang" } else { "" }
                                    );
                                }
                                return Ok(());
                            }
                            Ok(engine::Msg::VariantError { kind, message }) => {
                                eprintln!("{kind}: {message}");
                                std::process::exit(1);
                            }
                            Ok(_) => {}
                            Err(err) => {
                                eprintln!("gagal memuat varian: {err}");
                                std::process::exit(1);
                            }
                        }
                    }
                }
            }
            "--memory" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    if let Ok(n) = value.trim_end_matches(['G', 'g']).parse::<u32>() {
                        cfg.memory = n.clamp(1, 64);
                    }
                }
            }
            "--install-java" => {
                i += 1;
                if let Some(value) = args.get(i) {
                    if let Ok(feature) = value.parse::<u32>() {
                        let (tx, rx) = channel();
                        let result = engine::install_java_sync(feature, &base, &tx);
                        while let Ok(msg) = rx.try_recv() {
                            match msg {
                                engine::Msg::Status(text) => println!("{text}"),
                                engine::Msg::Error(text) => eprintln!("{text}"),
                                _ => {}
                            }
                        }
                        return match result {
                            Ok((path, version, label)) => {
                                println!(
                                    "Java {version} ({label}) di {}",
                                    path.display()
                                );
                                Ok(())
                            }
                            Err(err) => {
                                eprintln!("error: {err}");
                                std::process::exit(1);
                            }
                        };
                    }
                }
            }
            "--javas" => {
                for java in engine::detect_javas(&base) {
                    println!("Java {} — {} ({})", java.version, java.label, java.path);
                }
                return Ok(());
            }
            "--selftest" => return selftest(false),
            "--selftest-edit" => return selftest(true),
            "--selftest-java" => return selftest_java(),
            "--selftest-variant" => return selftest_variant(false),
            "--selftest-variant-list" => return selftest_variant(true),
            "--help" | "-h" => {
                println!("minecraft-standalone [--check] [--prepare] [--dir PATH] [--version ID]");
                println!("                    [--username NAMA] [--memory GB]");
                println!("                    [--javas] [--install-java N] [--selftest]");
                return Ok(());
            }
            other => eprintln!("argumen tidak dikenal: {other}"),
        }
        i += 1;
    }

    if check {
        match engine::check(&cfg, &base) {
            Ok(text) => {
                print!("{text}");
                return Ok(());
            }
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
        }
    }

    if prepare {
        let (tx, rx) = channel();
        let result = engine::prepare(&cfg, &tx);
        let mut last_progress = String::new();
        while let Ok(msg) = rx.try_recv() {
            match msg {
                engine::Msg::Status(text) => println!("{text}"),
                engine::Msg::Progress(done, total) if total > 0 => {
                    last_progress = format!("{done}/{total}");
                }
                engine::Msg::Log(_, text) | engine::Msg::Error(text) => println!("{text}"),
                _ => {}
            }
        }
        if !last_progress.is_empty() {
            println!("file terunduh: {last_progress}");
        }
        return match result {
            Ok(()) => {
                println!("selesai");
                Ok(())
            }
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
        };
    }

    let (tx, rx) = channel();
    engine::load_versions(tx.clone());
    engine::load_javas(tx.clone(), base.clone());

    let mut app = App::new(base, cfg);
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app, rx, tx);
    ratatui::restore();
    result
}

fn run(
    terminal: &mut Terminal<ratatui::backend::CrosstermBackend<io::Stdout>>,
    app: &mut App,
    rx: Receiver<engine::Msg>,
    tx: Sender<engine::Msg>,
) -> io::Result<()> {
    loop {
        while let Ok(msg) = rx.try_recv() {
            app.handle(msg);
        }
        terminal.draw(|frame| ui::draw(frame, app))?;

        if event::poll(Duration::from_millis(60))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.on_key(key, &tx);
                }
            }
        }

        if app.quit {
            break;
        }
    }

    app.shutdown();
    Ok(())
}

// ---------------------------------------------------------------------------
// Selftest (render satu frame tanpa terminal interaktif)
// ---------------------------------------------------------------------------

fn selftest(editing: bool) -> io::Result<()> {
    let backend = TestBackend::new(118, 32);
    let mut terminal = Terminal::new(backend)?;
    let mut app = demo_app();
    if editing {
        app.focus = 4;
        let dir = "/Users/kamu/game/minecraft-1.20.1";
        app.mode = Mode::Edit {
            field: 4,
            buffer: dir.to_string(),
            cursor: dir.chars().count() - 3,
        };
    }
    terminal.draw(|frame| ui::draw(frame, &app))?;
    print_screen(terminal.backend().buffer());
    Ok(())
}

fn selftest_java() -> io::Result<()> {
    let backend = TestBackend::new(118, 32);
    let mut terminal = Terminal::new(backend)?;
    let mut app = demo_app();
    app.mode = Mode::PickJavaDownload { index: 2 };
    terminal.draw(|frame| ui::draw(frame, &app))?;
    print_screen(terminal.backend().buffer());
    Ok(())
}

fn selftest_variant(list: bool) -> io::Result<()> {
    let backend = TestBackend::new(118, 32);
    let mut terminal = Terminal::new(backend)?;
    let mut app = demo_app();
    if list {
        app.variant_kind = "fabric".to_string();
        app.variant_items = vec![
            engine::VariantOption {
                id: "0.16.5".to_string(),
                label: "0.16.5".to_string(),
                note: "stabil".to_string(),
                installed: true,
                loader: "fabric".to_string(),
                loader_version: String::new(),
            },
            engine::VariantOption {
                id: "0.16.4".to_string(),
                label: "0.16.4".to_string(),
                note: "stabil".to_string(),
                installed: false,
                loader: "fabric".to_string(),
                loader_version: String::new(),
            },
            engine::VariantOption {
                id: "0.15.11".to_string(),
                label: "0.15.11".to_string(),
                note: String::new(),
                installed: false,
                loader: "fabric".to_string(),
                loader_version: String::new(),
            },
        ];
        app.mode = Mode::PickVariantVersion { index: 0 };
    } else {
        app.mode = Mode::PickVariant { index: 1 };
    }
    terminal.draw(|frame| ui::draw(frame, &app))?;
    print_screen(terminal.backend().buffer());
    Ok(())
}

fn print_screen(buffer: &ratatui::buffer::Buffer) {
    for y in 0..buffer.area.height {
        let mut line = String::new();
        for x in 0..buffer.area.width {
            line.push_str(buffer[(x, y)].symbol());
        }
        println!("{}", line.trim_end());
    }
}

fn demo_app() -> App {
    let mut app = App::new(
        PathBuf::from("."),
        Config {
            version: "1.20.1".to_string(),
            username: "Budi".to_string(),
            memory: 4,
            java: "auto".to_string(),
            dir: "/Users/kamu/game".to_string(),
            jvm_args: String::new(),
            loader: "fabric".to_string(),
            loader_version: "0.16.5".to_string(),
            optifine: String::new(),
        },
    );

    app.versions = [
        ("26.4", "release"),
        ("1.21.4", "release"),
        ("1.21.1", "release"),
        ("1.20.6", "release"),
        ("1.20.1", "release"),
        ("1.19.4", "release"),
        ("1.18.2", "release"),
        ("1.16.5", "release"),
    ]
    .iter()
    .map(|(id, kind)| engine::VersionEntry {
        id: id.to_string(),
        kind: kind.to_string(),
    })
    .collect();

    app.javas = vec![
        engine::JavaEntry {
            path: "/opt/homebrew/opt/openjdk@27/bin/java".to_string(),
            version: 27,
            label: "openjdk@27".to_string(),
        },
        engine::JavaEntry {
            path: "/Users/kamu/.sdkman/candidates/java/25.0.4-tem/bin/java".to_string(),
            version: 25,
            label: "25.0.4-tem".to_string(),
        },
    ];

    app.required_java = Some(17);
    app.java_used = Some(25);
    app.running = true;
    app.progress = Some((2140, 3637));
    app.status = "mengunduh… 2140/3637".to_string();

    app.push_log("SYS", "── memulai Minecraft ──");
    app.push_log("INFO", "versi 1.20.1 · java 25 · 3637 file");
    app.push_log("WARN", "butuh Java 17, memakai Java 25");
    app.push_log("INFO", "Setting user: Budi");
    app.push_log("INFO", "Backend library: LWJGL version 3.3.1 build 7");
    app.push_log("INFO", "OpenAL initialized on device CoreAudio Default");
    app.push_log("INFO", "Sound engine started");
    app.push_log("ERROR", "Failed to verify authentication (normal untuk offline)");
    app.push_log("TRACE", "at com.mojang.authlib.yggdrasil.YggdrasilUserApiService.fetchProperties");

    app
}
