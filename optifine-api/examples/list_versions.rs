//! List OptiFine builds, optionally for one Minecraft version.
//!
//! ```bash
//! cargo run --example list_versions              # everything
//! cargo run --example list_versions -- 1.20.1   # one Minecraft version
//! ```

use std::env;

use optifine_api::OptiFineClient;

fn main() -> Result<(), optifine_api::Error> {
    let minecraft = env::args().nth(1);
    let client = OptiFineClient::new()?;

    let versions = match minecraft.as_deref() {
        Some(mc) => client.versions_for(mc)?,
        None => client.versions()?,
    };

    println!("{} build(s)", versions.len());
    for version in &versions {
        let loader = match (&version.modloader, &version.modloader_version) {
            (Some(loader), Some(build)) => format!("{loader} {build}"),
            (Some(loader), None) => loader.to_string(),
            _ => "-".to_string(),
        };
        println!(
            "{:<9} {:<16} {:<34} {:<4} {:<16} {}",
            version.minecraft,
            version.edition,
            version.file,
            version.channel(),
            loader,
            version.date
        );
    }

    Ok(())
}
