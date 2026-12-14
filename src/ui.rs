//! Render antarmuka TUI.

use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Gauge, Paragraph};
use ratatui::Frame;

use crate::app::{App, LogLine, Mode, FIELD_LABELS, OPEN, QUIT, START, STOP};

const BG: Color = Color::Rgb(15, 17, 20);
const PANEL: Color = Color::Rgb(23, 26, 31);
const BORDER: Color = Color::Rgb(52, 58, 68);
const TEXT: Color = Color::Rgb(226, 232, 240);
const MUTED: Color = Color::Rgb(136, 146, 162);
const ACCENT: Color = Color::Rgb(92, 200, 110);
const ACCENT_DIM: Color = Color::Rgb(62, 128, 76);
const SEL: Color = Color::Rgb(38, 45, 55);
const WARN: Color = Color::Rgb(232, 182, 76);
const DANGER: Color = Color::Rgb(239, 107, 98);
const INFO: Color = Color::Rgb(120, 170, 255);

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    f.render_widget(Block::default().style(Style::default().bg(BG)), area);

    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(area);

    draw_header(f, app, rows[0]);

    let cols = Layout::horizontal([Constraint::Length(44), Constraint::Min(0)]).split(rows[1]);
    draw_sidebar(f, app, cols[0]);
    draw_main(f, app, cols[1]);

    draw_footer(f, app, rows[2]);

    match app.mode {
        Mode::PickVersion { .. } => draw_version_picker(f, app, area),
        Mode::PickJava { .. } => draw_java_picker(f, app, area),
        Mode::PickJavaDownload { .. } => draw_java_download(f, app, area),
        Mode::PickVariant { .. } => draw_variant_picker(f, app, area),
        Mode::PickVariantVersion { .. } => draw_variant_version(f, app, area),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Header / footer
// ---------------------------------------------------------------------------

fn draw_header(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
        .title(Line::from(vec![
            Span::styled(" ⛏ ", Style::default().fg(ACCENT)),
            Span::styled(
                "MINECRAFT LAUNCHER ",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let mut info = vec![
        Span::styled("versi ", Style::default().fg(MUTED)),
        Span::styled(
            truncate(&app.cfg.version, 26),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        Span::styled("   ·   ", Style::default().fg(BORDER)),
        Span::styled("java ", Style::default().fg(MUTED)),
        Span::styled(
            app.java_used
                .or_else(|| app.auto_java().map(|j| j.version))
                .map(|v| v.to_string())
                .unwrap_or_else(|| "tidak ada".to_string()),
            Style::default().fg(TEXT),
        ),
    ];
    if let Some(req) = app.required_java {
        let ok = app
            .java_used
            .or_else(|| app.auto_java().map(|j| j.version))
            .map(|v| v >= req)
            .unwrap_or(false);
        info.push(Span::styled("   ·   ", Style::default().fg(BORDER)));
        info.push(Span::styled(
            format!("butuh Java {req}"),
            Style::default().fg(if ok { ACCENT } else { WARN }),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(info)), inner);

    let (status, color) = status_display(app);
    let line = Line::from(vec![
        Span::styled("● ", Style::default().fg(color)),
        Span::styled(status, Style::default().fg(color).add_modifier(Modifier::BOLD)),
        Span::raw(" "),
    ]);
    f.render_widget(Paragraph::new(line).alignment(Alignment::Right), inner);
}

fn draw_footer(f: &mut Frame, app: &App, area: Rect) {
    let hints: Vec<(&str, Color, &str)> = match app.mode {
        Mode::Edit { .. } => vec![
            (" ketik ", MUTED, "ubah nilai   "),
            (" ←/→ ", TEXT, "kursor   "),
            (" Enter ", ACCENT, "simpan   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::PickVersion { .. } => vec![
            (" ketik ", MUTED, "cari   "),
            (" ↑↓ ", TEXT, "pilih   "),
            (" Enter ", ACCENT, "pakai   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::PickJava { .. } => vec![
            (" ↑↓ ", TEXT, "pilih   "),
            (" Enter ", ACCENT, "pakai   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::PickJavaDownload { .. } => vec![
            (" ↑↓ ", TEXT, "pilih   "),
            (" Enter ", ACCENT, "unduh & pasang   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::PickVariant { .. } => vec![
            (" ↑↓ ", TEXT, "pilih   "),
            (" Enter ", ACCENT, "pakai   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::PickVariantVersion { .. } => vec![
            (" ↑↓ ", TEXT, "pilih   "),
            (" Enter ", ACCENT, "pakai   "),
            (" Esc ", TEXT, "batal"),
        ],
        Mode::Normal => vec![
            (" ↑↓/Tab ", TEXT, "pindah   "),
            (" Enter ", TEXT, "pilih/edit   "),
            (" s ", ACCENT, "main   "),
            (" x ", DANGER, "stop   "),
            (" p ", TEXT, "pilih path   "),
            (" PgUp/PgDn ", TEXT, "log   "),
            (" q ", TEXT, "keluar"),
        ],
    };

    let mut spans = Vec::new();
    for (key, color, tail) in hints {
        spans.push(Span::styled(key, Style::default().fg(color)));
        spans.push(Span::styled(tail, Style::default().fg(MUTED)));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(BG)),
        area,
    );
}

// ---------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------

fn draw_sidebar(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
        .title(Line::from(Span::styled(
            " Konfigurasi ",
            Style::default().fg(MUTED),
        )));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 12 {
        return;
    }

    let mut y = inner.y;
    let editing = match &app.mode {
        Mode::Edit {
            field,
            buffer,
            cursor,
        } => Some((*field, buffer.clone(), *cursor)),
        _ => None,
    };

    for (i, label) in FIELD_LABELS.iter().enumerate() {
        let (value, cursor) = match &editing {
            Some((field, buffer, cursor)) if *field == i => (buffer.clone(), Some(*cursor)),
            _ => (app.field_value(i), None),
        };
        draw_field_row(
            f,
            inner,
            y,
            app.focus == i,
            label,
            &value,
            cursor,
        );
        y += 1;
    }

    y += 1;
    draw_button(f, inner, y, app.focus == START, "▶", "Main", ACCENT, app.running);
    y += 1;
    draw_button(f, inner, y, app.focus == STOP, "■", "Berhenti", TEXT, !app.running);
    y += 1;
    draw_button(f, inner, y, app.focus == OPEN, "▤", "Buka folder", TEXT, false);
    y += 1;
    draw_button(f, inner, y, app.focus == QUIT, "✕", "Keluar", MUTED, false);
}

fn draw_field_row(
    f: &mut Frame,
    inner: Rect,
    y: u16,
    focused: bool,
    label: &str,
    value: &str,
    cursor: Option<usize>,
) {
    let rect = Rect {
        x: inner.x,
        y,
        width: inner.width,
        height: 1,
    };
    if focused {
        f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
    }

    let label_width = 12usize;
    let avail = (inner.width as usize).saturating_sub(label_width + 3);
    let text_color = if focused { TEXT } else { MUTED };

    let mut spans = vec![
        Span::styled(
            if focused { "▸ " } else { "  " },
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            format!("{label:<label_width$}"),
            Style::default().fg(MUTED),
        ),
    ];

    match cursor {
        Some(position) => spans.extend(value_with_caret(value, position, avail, text_color)),
        None => spans.push(Span::styled(
            truncate_middle(value, avail),
            Style::default().fg(text_color),
        )),
    }

    f.render_widget(Paragraph::new(Line::from(spans)), rect);
}

/// Render nilai yang sedang diedit: tampilkan buffer realtime + caret di posisi kursor.
/// Kalau terlalu panjang, potong dari kiri (yang penting: bagian akhir + caret tetap terlihat).
fn value_with_caret(
    value: &str,
    cursor: usize,
    max: usize,
    color: Color,
) -> Vec<Span<'static>> {
    const MARK: char = '\u{1}';

    let chars: Vec<char> = value.chars().collect();
    let mut marked: Vec<char> = chars.clone();
    marked.insert(cursor.min(marked.len()), MARK);

    if max > 0 && marked.len() > max {
        let skip = marked.len() - max;
        marked.drain(0..skip);
        marked.insert(0, '…');
    }

    let rendered: String = marked.iter().collect();
    match rendered.split_once(MARK) {
        Some((before, after)) => vec![
            Span::styled(before.to_string(), Style::default().fg(color)),
            Span::styled("▏", Style::default().fg(ACCENT)),
            Span::styled(after.to_string(), Style::default().fg(color)),
        ],
        None => vec![Span::styled(rendered, Style::default().fg(color))],
    }
}

fn draw_button(
    f: &mut Frame,
    inner: Rect,
    y: u16,
    focused: bool,
    icon: &str,
    label: &str,
    color: Color,
    dim: bool,
) {
    let rect = Rect {
        x: inner.x,
        y,
        width: inner.width,
        height: 1,
    };
    if focused {
        f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
    }
    let fg = if dim {
        MUTED
    } else {
        color
    };
    let spans = vec![
        Span::styled(
            if focused { "▸ " } else { "  " },
            Style::default().fg(ACCENT),
        ),
        Span::styled(format!("{icon} "), Style::default().fg(if dim { MUTED } else { color })),
        Span::styled(
            label,
            Style::default()
                .fg(fg)
                .add_modifier(if focused { Modifier::BOLD } else { Modifier::empty() }),
        ),
    ];
    f.render_widget(Paragraph::new(Line::from(spans)), rect);
}

// ---------------------------------------------------------------------------
// Panel utama (progres + log)
// ---------------------------------------------------------------------------

fn draw_main(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(PANEL))
        .title(Line::from(vec![
            Span::styled(" Progres ", Style::default().fg(MUTED)),
            Span::styled("& ", Style::default().fg(BORDER)),
            Span::styled("Log ", Style::default().fg(MUTED)),
        ]));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height < 4 {
        return;
    }

    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .split(inner);

    // gauge
    let (ratio, label) = match app.progress {
        Some((done, total)) if total > 0 => {
            let pct = (done as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            let label = if total >= 1_000_000 {
                format!(
                    "{pct:>5.1}%   {:.0}/{:.0} MB",
                    done as f64 / 1_000_000.0,
                    total as f64 / 1_000_000.0
                )
            } else {
                format!("{pct:>5.1}%   {done}/{total}")
            };
            (done as f64 / total as f64, label)
        }
        Some(_) => (0.0, "menyiapkan…".to_string()),
        None => (
            0.0,
            if app.running {
                "menyiapkan…".to_string()
            } else {
                "siap".to_string()
            },
        ),
    };
    let gauge = Gauge::default()
        .gauge_style(
            Style::default()
                .fg(if app.running { ACCENT } else { ACCENT_DIM })
                .bg(Color::Rgb(32, 37, 44)),
        )
        .ratio(ratio.clamp(0.0, 1.0))
        .label(Span::styled(
            label,
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ));
    f.render_widget(gauge, rows[0]);

    // status
    let (status, color) = status_display(app);
    let required = app
        .required_java
        .map(|r| format!("   butuh Java {r}"))
        .unwrap_or_default();
    let java_used = app
        .java_used
        .map(|v| format!("   java {v}"))
        .unwrap_or_default();
    let line = Line::from(vec![
        Span::styled("status  ", Style::default().fg(MUTED)),
        Span::styled(status, Style::default().fg(color)),
        Span::styled(required, Style::default().fg(WARN)),
        Span::styled(java_used, Style::default().fg(MUTED)),
    ]);
    f.render_widget(Paragraph::new(line), rows[1]);

    // log
    let log_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(Color::Rgb(18, 20, 24)))
        .title(Line::from(vec![
            Span::styled(" Log ", Style::default().fg(MUTED)),
            Span::styled(
                format!("({} baris) ", app.logs.len()),
                Style::default().fg(BORDER),
            ),
        ]));
    let log_inner = log_block.inner(rows[3]);
    f.render_widget(log_block, rows[3]);
    if log_inner.height == 0 {
        return;
    }

    let height = log_inner.height as usize;
    let total = app.logs.len();
    let scroll = app.log_scroll.min(total);
    let end = total - scroll;
    let start = end.saturating_sub(height);
    let width = log_inner.width as usize;

    for (i, entry) in app.logs[start..end].iter().enumerate() {
        let rect = Rect {
            x: log_inner.x,
            y: log_inner.y + i as u16,
            width: log_inner.width,
            height: 1,
        };
        f.render_widget(Paragraph::new(log_line(entry, width)), rect);
    }
}

fn log_line(entry: &LogLine, width: usize) -> Line<'static> {
    let (tag, color) = match entry.level.as_str() {
        "ERROR" => ("ERR", DANGER),
        "WARN" => ("WRN", WARN),
        "INFO" => ("INF", INFO),
        "TRACE" => ("   ", MUTED),
        "SYS" => ("SYS", Color::Rgb(110, 200, 200)),
        _ => ("RAW", TEXT),
    };
    let text_color = match entry.level.as_str() {
        "ERROR" => DANGER,
        "WARN" => WARN,
        "TRACE" => MUTED,
        "INFO" => TEXT,
        _ => MUTED,
    };
    Line::from(vec![
        Span::styled(format!("{tag} "), Style::default().fg(color)),
        Span::styled(
            truncate(&entry.text, width.saturating_sub(4)),
            Style::default().fg(text_color),
        ),
    ])
}

// ---------------------------------------------------------------------------
// Modal picker
// ---------------------------------------------------------------------------

fn modal_area(area: Rect, width_pct: u16, height_pct: u16) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - height_pct) / 2),
        Constraint::Percentage(height_pct),
        Constraint::Percentage((100 - height_pct) / 2),
    ])
    .split(area);
    let horizontal = Layout::horizontal([
        Constraint::Percentage((100 - width_pct) / 2),
        Constraint::Percentage(width_pct),
        Constraint::Percentage((100 - width_pct) / 2),
    ])
    .split(vertical[1]);
    horizontal[1]
}

fn draw_version_picker(f: &mut Frame, app: &App, full: Rect) {
    let (filter, index) = match &app.mode {
        Mode::PickVersion { filter, index } => (filter.clone(), *index),
        _ => return,
    };
    let list = app.filtered(&filter);
    let area = modal_area(full, 72, 62);
    f.render_widget(Clear, area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(PANEL))
        .title(Line::from(vec![
            Span::styled(
                " Pilih Versi ",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} hasil ", list.len()),
                Style::default().fg(MUTED),
            ),
        ]));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let filter_line = Line::from(vec![
        Span::styled("cari  ", Style::default().fg(MUTED)),
        Span::styled(
            if filter.is_empty() {
                "ketik nama versi…".to_string()
            } else {
                filter.clone()
            },
            Style::default().fg(if filter.is_empty() { MUTED } else { TEXT }),
        ),
        Span::styled("▏", Style::default().fg(ACCENT)),
    ]);
    f.render_widget(
        Paragraph::new(filter_line),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "↑↓ pilih   ·   Enter pakai   ·   Esc batal",
            Style::default().fg(MUTED),
        ))),
        Rect {
            x: inner.x,
            y: inner.y + 1,
            width: inner.width,
            height: 1,
        },
    );

    if inner.height < 3 {
        return;
    }
    let list_area = Rect {
        x: inner.x,
        y: inner.y + 2,
        width: inner.width,
        height: inner.height - 2,
    };
    let rows = list_area.height as usize;
    if rows == 0 || list.is_empty() {
        return;
    }
    let start = index
        .saturating_sub(rows / 2)
        .min(list.len().saturating_sub(rows));

    for (i, version) in list.iter().skip(start).take(rows).enumerate() {
        let selected = start + i == index;
        let rect = Rect {
            x: list_area.x,
            y: list_area.y + i as u16,
            width: list_area.width,
            height: 1,
        };
        if selected {
            f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
        }
        let kind = if version.kind == "release" { "release" } else { "snap" };
        let kind_color = if version.kind == "release" { ACCENT_DIM } else { MUTED };
        let line = Line::from(vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                format!("{:<24}", truncate(&version.id, 24)),
                Style::default().fg(if selected { TEXT } else { MUTED }),
            ),
            Span::styled(format!(" {kind}"), Style::default().fg(kind_color)),
        ]);
        f.render_widget(Paragraph::new(line), rect);
    }
}

fn draw_java_picker(f: &mut Frame, app: &App, full: Rect) {
    let index = match &app.mode {
        Mode::PickJava { index } => *index,
        _ => return,
    };
    let entries = app.java_entries();
    let area = modal_area(full, 60, 40);
    f.render_widget(Clear, area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(PANEL))
        .title(Line::from(Span::styled(
            " Pilih Java ",
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    f.render_widget(block, area);

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "↑↓ pilih   ·   Enter pakai   ·   Esc batal",
            Style::default().fg(MUTED),
        ))),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );

    for (i, entry) in entries.iter().enumerate() {
        if i + 1 >= inner.height as usize {
            break;
        }
        let selected = i == index;
        let rect = Rect {
            x: inner.x,
            y: inner.y + 1 + i as u16,
            width: inner.width,
            height: 1,
        };
        if selected {
            f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
        }
        let line = Line::from(vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                truncate(entry, inner.width as usize - 2),
                Style::default().fg(if selected { TEXT } else { MUTED }),
            ),
        ]);
        f.render_widget(Paragraph::new(line), rect);
    }
}

// ---------------------------------------------------------------------------
// Util
// ---------------------------------------------------------------------------

fn status_display(app: &App) -> (String, Color) {
    if app.running {
        return (app.status.clone(), ACCENT);
    }
    let lower = app.status.to_lowercase();
    let color = if lower.contains("gagal") || lower.contains("error") {
        DANGER
    } else if lower.contains("selesai") || lower.contains("berhenti") {
        MUTED
    } else {
        TEXT
    };
    (app.status.clone(), color)
}

fn truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Potong bagian tengah supaya awal dan akhir (mis. nama folder) tetap kelihatan.
fn truncate_middle(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    if max <= 4 {
        return truncate(text, max);
    }
    let head = (max - 1) / 2;
    let tail = max - 1 - head;
    let mut out: String = text.chars().take(head).collect();
    out.push('…');
    out.extend(text.chars().skip(count - tail));
    out
}

fn draw_java_download(f: &mut Frame, app: &App, full: Rect) {
    let index = match &app.mode {
        Mode::PickJavaDownload { index } => *index,
        _ => return,
    };
    let features = crate::engine::java_features();
    let area = modal_area(full, 56, 42);
    f.render_widget(Clear, area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(PANEL))
        .title(Line::from(Span::styled(
            " Unduh & pasang Java ",
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height < 3 {
        return;
    }

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "Eclipse Temurin · disimpan di folder jdks/",
            Style::default().fg(MUTED),
        ))),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );

    for (i, feature) in features.iter().enumerate() {
        if i + 2 >= inner.height as usize {
            break;
        }
        let selected = i == index;
        let rect = Rect {
            x: inner.x,
            y: inner.y + 2 + i as u16,
            width: inner.width,
            height: 1,
        };
        if selected {
            f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
        }
        let installed = app.java_installed(*feature);
        let (status, status_color) = if installed {
            ("terpasang", ACCENT)
        } else {
            ("belum", MUTED)
        };
        let tag = if *feature == 8 {
            "LTS lama"
        } else if *feature == 25 {
            "terbaru"
        } else {
            "LTS"
        };
        let line = Line::from(vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                format!("Java {:<3}", feature),
                Style::default().fg(if selected { TEXT } else { MUTED }),
            ),
            Span::styled(format!(" {tag:<9}"), Style::default().fg(MUTED)),
            Span::styled(status, Style::default().fg(status_color)),
        ]);
        f.render_widget(Paragraph::new(line), rect);
    }
}

fn variant_kind_title(kind: &str) -> &'static str {
    match kind {
        "fabric" => "Fabric",
        "quilt" => "Quilt",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        "optifine" => "OptiFine",
        "optifine_standalone" => "OptiFine standalone",
        _ => "Varian",
    }
}

fn draw_variant_picker(f: &mut Frame, app: &App, full: Rect) {
    let index = match &app.mode {
        Mode::PickVariant { index } => *index,
        _ => return,
    };
    const OPTIONS: [(&str, &str); 7] = [
        ("", "Vanilla (tanpa loader)"),
        ("fabric", "Fabric"),
        ("quilt", "Quilt"),
        ("forge", "Forge"),
        ("neoforge", "NeoForge"),
        ("optifine", "OptiFine + Forge/NeoForge"),
        ("optifine_standalone", "OptiFine standalone"),
    ];

    let area = modal_area(full, 58, 42);
    f.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(PANEL))
        .title(Line::from(Span::styled(
            " Varian Minecraft ",
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    f.render_widget(block, area);

    for (i, (kind, label)) in OPTIONS.iter().enumerate() {
        if i + 1 >= inner.height as usize {
            break;
        }
        let selected = i == index;
        let rect = Rect {
            x: inner.x,
            y: inner.y + 1 + i as u16,
            width: inner.width,
            height: 1,
        };
        if selected {
            f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
        }
        let active = if kind.is_empty() {
            app.cfg.loader.is_empty() && app.cfg.optifine.is_empty()
        } else if *kind == "optifine_standalone" {
            app.cfg.loader.is_empty() && !app.cfg.optifine.is_empty()
        } else if *kind == "optifine" {
            !app.cfg.optifine.is_empty()
        } else {
            app.cfg.loader == *kind
        };
        let mut spans = vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                (*label).to_string(),
                Style::default().fg(if selected { TEXT } else { MUTED }),
            ),
        ];
        if active {
            spans.push(Span::styled("  aktif", Style::default().fg(ACCENT)));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), rect);
    }
}

fn draw_variant_version(f: &mut Frame, app: &App, full: Rect) {
    let index = match &app.mode {
        Mode::PickVariantVersion { index } => *index,
        _ => return,
    };
    let title = format!(
        " {} untuk {} ",
        variant_kind_title(&app.variant_kind),
        app.cfg.version
    );
    let area = modal_area(full, 70, 68);
    f.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(PANEL))
        .title(Line::from(Span::styled(
            title,
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if app.variant_loading {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " memuat daftar…",
                Style::default().fg(MUTED),
            ))),
            Rect {
                x: inner.x,
                y: inner.y + 1,
                width: inner.width,
                height: 1,
            },
        );
        return;
    }

    if app.variant_items.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " tidak ada pilihan untuk versi Minecraft ini",
                Style::default().fg(MUTED),
            ))),
            Rect {
                x: inner.x,
                y: inner.y + 1,
                width: inner.width,
                height: 1,
            },
        );
        return;
    }

    let rows = inner.height as usize;
    if rows == 0 {
        return;
    }
    let start = index
        .saturating_sub(rows / 2)
        .min(app.variant_items.len().saturating_sub(rows));

    for (i, item) in app.variant_items.iter().skip(start).take(rows).enumerate() {
        let selected = start + i == index;
        let rect = Rect {
            x: inner.x,
            y: inner.y + i as u16,
            width: inner.width,
            height: 1,
        };
        if selected {
            f.render_widget(Block::default().style(Style::default().bg(SEL)), rect);
        }
        let mut spans = vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                format!("{:<24}", truncate(&item.label, 24)),
                Style::default().fg(if selected { TEXT } else { MUTED }),
            ),
        ];
        if !item.note.is_empty() {
            spans.push(Span::styled(
                format!(" {:<18}", truncate(&item.note, 18)),
                Style::default().fg(MUTED),
            ));
        }
        if item.installed {
            spans.push(Span::styled(" terpasang", Style::default().fg(ACCENT)));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), rect);
    }
}
