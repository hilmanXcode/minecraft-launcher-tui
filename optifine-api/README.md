# optifine-api

Library Rust (blocking) untuk **mendaftar semua versi OptiFine dan mengunduh file
`.jar`-nya**, dibuat untuk diintegrasikan ke launcher Minecraft. Tidak butuh
browser, tidak butuh API key, dan tidak menarik iklan: semua permintaan HTTP
dilakukan langsung ke `optifine.net` lalu HTML-nya di-parse.

```
cargo run --example list_versions                 # 226 build, terverifikasi 2026-12-14
cargo run --example download_latest -- 1.20.1 mods
```

Crate ini berdiri sendiri (bukan bagian dari binary launcher), jadi bisa dipakai
proyek mana pun.

---

## Instalasi

Kalau launcher-nya ada di folder induk (`standalone/`), tambahkan path dependency:

```toml
# Cargo.toml launcher
[dependencies]
optifine-api = { path = "optifine-api" }

# opsional: supaya Version/Date bisa di-serialize (cache metadata, config, dsb.)
# optifine-api = { path = "optifine-api", features = ["serde"] }
```

Butuh Rust 1.74+. Dependency: `reqwest` (blocking + rustls, tanpa OpenSSL).

---

## Cara kerja (endpoint yang dipakai)

OptiFine tidak punya API JSON publik. Library ini memakai tiga halaman yang sama
dengan yang dipakai browser:

| Langkah | Request | Response |
|---|---|---|
| daftar versi | `GET /downloads` | HTML tabel semua rilis, dikelompokkan per versi Minecraft |
| ambil token | `GET /adloadx?f=<file>.jar` | HTML berisi link `downloadx?f=<file>&x=<token>` |
| unduh jar | `GET /downloadx?f=<file>&x=<token>` | isi `.jar` (`application/java-archive`) |
| changelog | `GET /changelog?f=<file>.jar` | teks changelog versi Minecraft tersebut |

Catatan penting:

- `adloadx` adalah halaman download ber-iklan milik OptiFine; tidak ada mirror
  bebas iklan, jadi setiap unduhan memang lewat sini.
- Token `x=…` **berumur pendek dan dipakai bersama antar file**, jadi library
  mengambil token baru pada setiap unduhan (tidak pernah di-cache).
- Token salah/kadaluarsa dijawab dengan HTTP **200** dan body `Invalid request.`
  — bukan 4xx. Karena itu library memeriksa `Content-Type` dan magic bytes `PK`.
- Halaman ber-encoding ISO-8859-1 tapi isinya ASCII.

---

## API

### Membuat client

```rust
use optifine_api::OptiFineClient;
use std::time::Duration;

let client = OptiFineClient::new()?;                    // 120 s timeout, UA bawaan

let client = OptiFineClient::builder()
    .timeout(Duration::from_secs(300))                  // unduhan besar / jaringan lambat
    .user_agent("launcher-saya/1.0")
    .build()?;
```

`OptiFineClient` murah untuk di-`Clone` dan aman dipakai berulang — buat sekali,
pakai terus.

### Menelusuri versi

```rust
let semua: Vec<Version> = client.versions()?;            // 226 build, urut halaman
let v1_20_1 = client.versions_for("1.20.1")?;            // preview ikut
let stabil  = client.latest("1.20.1")?;                  // Option<Version>, non-preview terbaru
let terbaru = client.latest_release()?;                  // non-preview terbaru dari semua MC
let ketemu  = client.find("OptiFine HD U J3")?;           // via nama file / edition
```

`find` menerima nama file (`"OptiFine_1.21.4_HD_U_J3.jar"`), edition
(`"HD U J3"`), atau label (`"OptiFine HD U J3"`); case-insensitive, ambil yang
paling baru bila ada beberapa kecocokan.

### Struktur `Version`

```rust
pub struct Version {
    pub minecraft: String,               // "1.21.4"
    pub edition: String,                 // "HD U J3"   (tanpa prefix "OptiFine")
    pub file: String,                    // "OptiFine_1.21.4_HD_U_J3.jar"
    pub is_preview: bool,                // true untuk preview_OptiFine_*
    pub modloader: Option<ModLoader>,    // Some(Forge) | Some(NeoForge) | None
    pub modloader_version: Option<String>, // Some("54.0.34") | None untuk "Forge N/A"
    pub date: Date,                      // Date { year, month, day }, urut kronologis
}
```

Method bantu:

```rust
version.display_name();       // "OptiFine HD U J3"
version.channel();            // "stable" | "preview"
version.to_string();          // "OptiFine 1.21.4 HD U J3"
version.download_page_url();  // https://optifine.net/adloadx?f=…
version.changelog_url();      // https://optifine.net/changelog?f=…
```

`Date` punya `Display` (`"09.02.2025"`, format situs) dan `Ord` kronologis, jadi
`versions.sort_by_key(|v| v.date)` langsung benar.

### Mengunduh

```rust
// 1) URL jar langsung (tanpa redirect) — bisa diserahkan ke download manager
let url: String = client.download_url(&version)?;

// 2) ke memori (~7 MB per build)
let bytes: Vec<u8> = client.download(&version)?;

// 3) streaming ke writer apa pun (file, Vec, socket, progress wrapper)
let mut file = std::fs::File::create("OptiFine.jar")?;
let bytes_written: u64 = client.download_to(&version, &mut file)?;

// 4) langsung ke folder, buat direktori, tulis atomik via .part
let path: PathBuf = client.download_file(&version, "instance/mods")?;
// → instance/mods/OptiFine_1.21.4_HD_U_J3.jar
```

`download_file` membuat folder tujuan bila belum ada, menulis ke
`<file>.part` lalu `rename`, jadi launcher tidak pernah melihat jar setengah jadi.

### Changelog

```rust
let teks: String = client.changelog(&version)?;   // plain text, semua build MC tsb.
```

### Error

```rust
pub enum Error {
    Http(reqwest::Error),                  // jaringan, TLS, timeout, decode
    Status { url: String, status: u16 },   // non-2xx
    UnexpectedPage { what: &'static str }, // layout situs berubah
    TokenMissing { file: String },         // halaman adloadx tanpa token (rate limit)
    NotAJar { file: String, detail: String }, // bukan jar (mis. "Invalid request.")
    Io(std::io::Error),
}
```

`Error` mengimplementasikan `Display`, `std::error::Error`, dan bisa di-`?`
langsung dari `reqwest::Error` / `io::Error`.

---

## Contoh integrasi ke launcher

```rust
use optifine_api::OptiFineClient;

/// Pasang OptiFine untuk satu instance: pilih build stabil terbaru yang cocok
/// dengan versi Minecraft instance, lalu unduh ke folder mods-nya.
fn install_optifine(instance_mc: &str, mods_dir: &std::path::Path)
    -> Result<Option<std::path::PathBuf>, optifine_api::Error>
{
    let client = OptiFineClient::new()?;

    let Some(version) = client.latest(instance_mc)? else {
        return Ok(None);                       // belum ada OptiFine untuk versi ini
    };

    // Loader harus cocok dengan yang dipakai instance (Forge vs NeoForge).
    println!("butuh {} {}", version.modloader.map(|m| m.as_str()).unwrap_or("-"),
             version.modloader_version.as_deref().unwrap_or(""));

    Ok(Some(client.download_file(&version, mods_dir)?))
}
```

Pola yang disarankan untuk launcher:

1. Panggil `versions()` **sekali** saat startup / saat user membuka menu, lalu
   simpan hasilnya (mis. di `serde_json`) — jangan panggil ulang per baris UI.
2. Saat user memilih "Install OptiFine", baru panggil `download_file`.
3. Setelah sukses, simpan `file`, `edition`, dan `date` ke metadata instance
   supaya bisa menampilkan "OptiFine HD U J3 terpasang" tanpa request baru.
4. Untuk update: bandingkan `latest(mc)?.date` dengan tanggal yang tersimpan.
5. Tampilkan `version.channel()` — jangan pernah memasang build `preview` tanpa
   persetujuan user.

> OptiFine tidak menerbitkan checksum resmi. Kalau launcher butuh verifikasi
> integritas, hitung SHA-256 sendiri setelah unduhan pertama dan simpan sebagai
> baseline (library ini tidak menyediakan hash karena sumbernya tidak ada).

---

## Testing

```bash
cargo test                 # 7 unit test + 3 doc test, tanpa jaringan
cargo test --features serde
cargo run --example list_versions
cargo run --example download_latest -- 1.20.1 /tmp/mods   # uji live + unduh 7 MB
```

Test parser memakai snapshot halaman asli di `tests/fixtures/`
(`downloads.html`, `adloadx.html`) sehingga tetap berjalan offline; kalau situs
mengubah layout, perbarui fixture dan test akan menunjukkannya.

---

## Batasan

- **Blocking only** (sesuai `reqwest` blocking yang sudah dipakai launcher).
- Parser bergantung pada markup `optifine.net`. Kalau situs berubah, `versions()`
  mengembalikan `Error::UnexpectedPage`.
- Tidak ada cache otomatis; metadata & hasil unduhan adalah tanggung jawab
  pemanggil.
- Hanya jalur resmi `optifine.net` (tanpa mirror pihak ketiga). Patuhi rate limit
  situs: satu request daftar per sesi, satu pasang request per unduhan.
- `edition` hanya teks tampilan (`"HD U J3"`); urutan versi yang benar datang dari
  `date`, bukan dari parsing huruf edition.
