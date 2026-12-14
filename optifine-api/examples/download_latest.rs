//! Download the newest stable OptiFine for a Minecraft version into `mods/`.
//!
//! ```bash
//! cargo run --example download_latest -- 1.21.4 ./instance/mods
//! ```

use std::env;

use optifine_api::OptiFineClient;

fn main() -> Result<(), optifine_api::Error> {
    let mut args = env::args().skip(1);
    let minecraft = args.next().unwrap_or_else(|| "1.21.4".to_string());
    let dir = args.next().unwrap_or_else(|| "mods".to_string());

    let client = OptiFineClient::new()?;
    let version =
        client
            .latest(&minecraft)?
            .ok_or_else(|| optifine_api::Error::UnexpectedPage {
                what: "a stable OptiFine build for that Minecraft version",
            })?;

    println!("{} ({}) → {}", version, version.date, version.file);
    println!("direct url: {}", client.download_url(&version)?);

    let path = client.download_file(&version, &dir)?;
    let size = std::fs::metadata(&path)?.len();
    println!("saved {} ({} bytes)", path.display(), size);

    let changelog = client.changelog(&version)?;
    println!("--- changelog (first 400 chars) ---");
    println!("{}", changelog.chars().take(400).collect::<String>());

    Ok(())
}
