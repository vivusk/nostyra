//! Generate a disposable desktop folder and matching synthetic save tree.
use cloud_sync::{providers::local_folder_provider::LocalFolderProvider, *};
use std::{env, fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or("expected a new output directory")?);
    let count = args
        .next()
        .ok_or("expected unit count")?
        .to_string_lossy()
        .parse::<usize>()?;
    if count == 0 || args.next().is_some() {
        return Err("expected <new directory> <positive unit count>".into());
    }
    fs::create_dir(&root)?;
    let data = root.join("local");
    let start = Instant::now();
    let ctx = SyncContext {
        provider: &LocalFolderProvider::new(&root),
        data_root: &data,
        bases: &BaseManifestStore::new(&data, &account_key("local_folder", "fixture")),
        device: &DeviceIdentity::load_or_create_named(&data, "Fixture")?,
        scope: SyncScope::default(),
        progress: &SyncProgress::new(),
    };
    let mut list = String::new();
    for n in 0..count {
        let sha = format!("{n:040x}");
        let system = system_catalog::SNES.id;
        let relative = format!("saves/{system}/Fixture-{n}");
        let dir = data.join(&relative);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(ipc_protocol::SRAM_FILE_NAME), [n as u8; 8192])?;
        let unit = SyncUnit::game(system, &sha, dir).ok_or("invalid unit")?;
        if sync_unit(&ctx, &unit, SyncOptions::both())?.status != SyncStatus::Synced {
            return Err("fixture sync failed".into());
        }
        list.push_str(&format!("{}\t{relative}\n", unit.key()));
    }
    fs::write(data.join("units.tsv"), list)?;
    println!("{count} units in {:?}", start.elapsed());
    Ok(())
}
