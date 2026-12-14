# Minecraft Launcher TUI (Rust)

Launcher Minecraft offline **mandiri** dengan antarmuka terminal (Ratatui).
Seluruh engine ditulis di Rust — tanpa Python, tanpa launcher pihak ketiga.
Semua file game diambil dari CDN resmi Mojang dan diverifikasi SHA-1.

```
┌ ⛏ MINECRAFT LAUNCHER ───────────────────────────────────────────────┐
│ versi 1.20.1 · java 21 · butuh Java 17             ● mengunduh 58.8% │
├ Konfigurasi ──────────────┬ Progres & Log ───────────────────────────┤
│ ▸ Versi        1.20.1     │ ███████████████░░░░ 2140/3637           │
│   Nama         Budi       │ status  mengunduh…                       │
│   RAM (GB)     4          │ ┌ Log ─────────────────────────────────┐ │
│   Java         Otomatis   │ │ INF Setting user: Budi               │ │
│   Folder game  …/game     │ │ INF Sound engine started             │ │
│   JVM args     —          │ │ …                                    │ │
│   Varian       Fabric 0.16.5                                       │ │
│ ▸ ▶ Main                  │                                      │ │
│   ■ Berhenti              │                                      │ │
│   ▤ Buka folder           │                                      │ │
│   ✕ Keluar                │                                      │ │
└───────────────────────────┴────────────────────────────────────────┘
 ↑↓/Tab pindah  Enter pilih/edit  s main  x stop  p pilih path  q keluar
```

Fitur utama:

- Versi vanilla resmi Mojang (manifest v2), ratusan versi + snapshot.
- **Varian**: Fabric, Quilt, Forge, NeoForge, OptiFine (standalone maupun
  Forge/NeoForge) — dipasang otomatis saat pertama kali main.
- **Auto-install Java** (Temurin 8/11/17/21/25) dengan verifikasi SHA-256.
- Progres unduhan, verifikasi integritas, dan log game langsung di TUI.
- Konfigurasi tersimpan otomatis; semua offline-mode (tanpa akun Microsoft).

---

## Build & jalankan

Butuh Rust 1.74+ (`brew install rust` atau <https://rustup.rs>).

```bash
git clone https://github.com/hilmanXcode/minecraft-launcher-tui.git
cd minecraft-launcher-tui

cargo build --release
./target/release/minecraft-standalone
```

Atau:

- macOS: klik dua kali **`Minecraft.command`**
- Linux/macOS: `./play.sh`
- Windows: `play.bat` (jalankan di Windows Terminal)

Folder `game/` dan `tui-config.json` dibuat otomatis di folder kerja.
Binary-nya mandiri: tidak butuh Python.

---

## TUI

| Tombol | Aksi |
|---|---|
| `↑↓` / `Tab` | pindah baris |
| `Enter` | edit / buka pemilih versi / jalankan tombol |
| `s` | mulai |
| `x` | stop |
| `p` | dialog file/folder native |
| `PgUp` / `PgDn` | scroll log |
| `q` | keluar (game ikut dihentikan) |

Baris **Java** punya menu `Unduh & pasang Java…` (JDK 8/11/17/21/25 otomatis
diunduh ke `jdks/`). Baris **Varian** membuka pemilih loader.

---

## Mode CLI

| Perintah | Fungsi |
|---|---|
| `minecraft-standalone` | buka TUI |
| `--check` / `--dry-run` | cetak versi, Java, jumlah file, dan command java tanpa mengunduh |
| `--prepare` | unduh + siapkan semua file tanpa menjalankan game |
| `--version 1.20.1` | pilih versi |
| `--loader fabric` | varian: `fabric`, `quilt`, `forge`, `neoforge` |
| `--loader-version 0.16.5` | versi loader |
| `--optifine <file>.jar` | OptiFine; tanpa `--loader` = standalone |
| `--variants fabric` | cetak daftar pilihan varian (debug) |
| `--dir PATH` | folder game |
| `--username Nama` | nama pemain offline |
| `--memory 4` | RAM dalam GB |
| `--java PATH` | pakai Java tertentu |
| `--javas` | cetak daftar Java terdeteksi |
| `--install-java 21` | unduh + pasang Temurin JDK 21 ke `jdks/` |
| `--selftest`, `--selftest-edit`, `--selftest-variant` | render satu frame ke teks |

Contoh:

```bash
./minecraft-standalone --check --version 1.20.1
./minecraft-standalone --loader fabric --loader-version 0.16.5
./minecraft-standalone --optifine OptiFine_1.20.1_HD_U_I6.jar   # standalone
./minecraft-standalone --prepare --version 1.8.9 --dir test-game
```

---

## Struktur

```
├── Cargo.toml / Cargo.lock
├── src/
│   ├── main.rs      # entry point, argumen CLI, selftest
│   ├── app.rs       # state TUI, input, parser log
│   ├── engine.rs    # manifest, unduhan, SHA-1, native, Java, varian
│   └── ui.rs        # layout Ratatui
├── optifine-api/    # crate terpisah: daftar & unduh OptiFine (MIT)
├── Minecraft.command
├── play.sh
├── play.bat
└── README.md
```

---

## Yang diimplementasikan di Rust

- `version_manifest_v2.json`, aturan `rules` (os, arch, features), library
  klasik (`natives` + `classifiers`) dan format baru/`natives-`
- client jar, libraries, asset index, 3600+ asset, konfigurasi log4j
- verifikasi **SHA-1 + ukuran** tiap file; unduhan paralel 8 worker + retry
- ekstrak natives (`zip`) dan materialisasi asset virtual/legacy
- varian: merge `inheritsFrom`, library Maven lama (`name` + `url`),
  Fabric/Quilt meta, installer Forge/NeoForge, OptiFine via `optifine-api`
- deteksi Java lintas OS (JAVA_HOME, Homebrew, SDKMAN, `/Library/Java`,
  IntelliJ `.jdks`, `Program Files`, `/usr/lib/jvm`, PATH) dengan dedupe
  berdasarkan `java.home`
- auto-install Java (Adoptium API), verifikasi SHA-256, ekstrak tar.gz/zip
- penyusunan command: `arguments` modern & `minecraftArguments` lama,
  placeholder `${…}`, UUID offline ala `OfflinePlayer:`, `-Xmx`
- dialog file/folder: `osascript` (macOS), PowerShell (Windows), `zenity` (Linux)
- parser XML log4j → baris log ringkas berwarna

---

## Varian

| Varian | Sumber | Catatan |
|---|---|---|
| Fabric | `meta.fabricmc.net` profile JSON | langsung, tanpa installer |
| Quilt | `meta.quiltmc.org` | langsung |
| Forge | installer resmi (`--installClient`) + maven | otomatis saat pertama launch |
| NeoForge | installer resmi + maven | 1.20.1 memakai artefak `neoforge:forge` |
| OptiFine **standalone** | `optifine-api` | `launchwrapper-of` diekstrak dari jar, tweakClass `optifine.OptiFineTweaker` |
| OptiFine **+ Forge/NeoForge** | `optifine-api` | jar masuk `mods/`, Forge mengikuti metadata build |

Tidak ada langkah instal manual: pilih varian → tekan **`s` / Main** → launcher
mengunduh, mengekstrak, memasang loader, lalu langsung menjalankan game.

Catatan:

- Forge/NeoForge 1.17+ tidak memakai jar vanilla di classpath (kode game dari
  `client-*-srg.jar` hasil installer) agar tidak bentrok modul.
- `mods/` dipakai bersama semua profil (Forge/Fabric membacanya langsung).
  Pisahkan folder game (`--dir`) kalau ingin set mod berbeda.
- Java: Forge 1.17–1.21 butuh Java 17–21; Java 25 bisa gagal di bootstraplauncher
  Forge. Launcher memilih Java terdekat di atas kebutuhan (21 untuk 1.20.1).

---

## Kebutuhan Java

| Minecraft | Java |
|---|---|
| 1.20.5 – sekarang | 21+ |
| 1.18 – 1.20.4 | 17+ |
| 1.17 | 16/17 |
| 1.12 – 1.16.5 | 8 |
| ≤ 1.11 | 8 |

Versi lama di Apple Silicon butuh JDK **x86_64** (natives LWJGL2 bukan arm64).

---

## Cross-platform

Source-nya cross-platform (Ratatui/crossterm + reqwest/rustls + zip), tetapi
binary Rust tetap per OS/arsitektur:

| Target | Perintah |
|---|---|
| macOS arm64 / x86_64 | `cargo build --release --target …` (gabung `lipo` untuk universal) |
| Linux x86_64 / arm64 | `cargo build --release --target …` (atau `cross`) |
| Windows x86_64 | `cargo build --release --target x86_64-pc-windows-msvc` |

---

## Status uji

- `--check` 1.20.1: 3660 download, 3637 unik, 45 classpath, 14 natives.
- `--prepare` pada folder terisi: verifikasi 3637 file (±5 detik), unduh ulang
  file yang dihapus (SHA-1 cocok).
- Vanilla 1.20.1: `Setting user`, LWJGL 3.3.1, OpenAL, keluar bersih.
- Fabric 0.16.5: “Loading Minecraft 1.20.1 with Fabric Loader 0.16.5”.
- Forge 47.4.28: ModLauncher, `Setting user`, sound engine.
- OptiFine standalone `HD U I6`: `Loading tweak class name optifine.OptiFineTweaker`.
- OptiFine + Forge 47.2.18: `OptiFineTransformer` aktif, menu tercapai.
- 1.8.9 ke folder kosong: 769 file, natives LWJGL2 terekstrak, asset legacy siap.
- `optifine-api`: 7 unit test + 3 doc test lulus (tanpa jaringan).

---

## Lisensi

MIT — lihat [LICENSE](LICENSE).

Crate `optifine-api` disertakan di folder `optifine-api/` (juga MIT).
