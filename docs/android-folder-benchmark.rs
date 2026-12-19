// Temporary debug-only include for cloud_app_host.rs. See deployment-guide.md.
fn bench(app: AppHandle, root: &Path) {
    use crate::cloud_library_pass::run_pass;
    use crate::cloud_sync_jobs::{run_within_budget, PRE_PLAY_BUDGET};
    use cloud_sync::SyncUnit;
    use std::{fs, io::Write, time::Instant};
    #[derive(Clone)]
    struct Sim(AppHandle);
    impl CloudHost for Sim {
        fn ctx(&self) -> CloudCtx<'_> {
            self.0.ctx()
        }
        fn unit_is_current(&self, _: &[i64], _: &SyncUnit, _: &str) -> bool {
            true
        }
        fn notify(&self, event: &str, payload: serde_json::Value) {
            self.0.notify(event, payload)
        }
    }
    let cfg = cloud_config(root);
    if cfg.provider != CloudProviderId::LocalFolder
        || !cfg.local_folder.ends_with("NostyraBenchmark")
    {
        return;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("p7.log"))
        .unwrap();
    let h = Sim(app);
    let a = ready_account(root, h.ctx().cloud, &cfg).unwrap();
    let p = &a.provider;
    // A second launch must never reuse populated directories as changed saves.
    if root.join("p7local").exists() {
        for i in 0..2 {
            let t = Instant::now();
            let count = p.list("games/snes").unwrap().len();
            writeln!(f, "list{i} {} {count}", t.elapsed().as_micros()).unwrap();
        }
        return;
    }
    let scope = sync_scope(&cfg);
    let units: Vec<_> = (0..1000)
        .map(|n| {
            SyncUnit::game(
                system_catalog::SNES.id,
                &format!("{n:040x}"),
                root.join(format!("p7local/{n}")),
            )
            .unwrap()
        })
        .collect();
    let job = |n: usize| GameSyncRequest {
        game_id: -(n as i64) - 1,
        account: a.clone(),
        scope,
        units: vec![units[n].clone()],
        options: SyncOptions::pull_only(),
    };
    let pass = || PassRequest {
        games: units
            .iter()
            .enumerate()
            .map(|(n, u)| PassGame {
                game_id: -(n as i64) - 1,
                units: vec![u.clone()],
            })
            .collect(),
        choice: None,
        only_changed: true,
    };
    for mode in ["fast", "generic"] {
        for i in 0..5 {
            let t = Instant::now();
            let count = p.list("games/snes").unwrap().len();
            writeln!(f, "{mode} list {} {count}", t.elapsed().as_micros()).unwrap();
            let t = Instant::now();
            p.write("bench/meta.json", &[i; 512], None).unwrap();
            writeln!(f, "{mode} meta {}", t.elapsed().as_micros()).unwrap();
            let t = Instant::now();
            p.write(&format!("bench/blobs/{mode}{i}"), &[i; 8192], None)
                .unwrap();
            writeln!(f, "{mode} blob {}", t.elapsed().as_micros()).unwrap();
        }
        if mode == "fast" {
            fs::write(root.join("p7generic"), b"1").unwrap();
        }
    }
    fs::remove_file(root.join("p7generic")).unwrap();
    for i in 0..5 {
        for phase in ["changed", "unchanged"] {
            let t = Instant::now();
            let result = run_within_budget(&h, job(i), PRE_PLAY_BUDGET);
            writeln!(f, "{phase} {} {result:?}", t.elapsed().as_micros()).unwrap();
        }
    }
    let t = Instant::now();
    let result = run_pass(&h, &a, scope, pass());
    writeln!(
        f,
        "initial {} synced={} pending={} errors={}",
        t.elapsed().as_micros(),
        result.synced_units,
        result.pending_units,
        result.errors.len()
    )
    .unwrap();
    for _ in 0..5 {
        let t = Instant::now();
        let result = run_pass(&h, &a, scope, pass());
        writeln!(
            f,
            "pass {} synced={} pending={} errors={} offline={}",
            t.elapsed().as_micros(),
            result.synced_units,
            result.pending_units,
            result.errors.len(),
            result.offline
        )
        .unwrap();
    }
    fs::write(root.join("p7stall"), b"1").unwrap();
    let t = Instant::now();
    let result = run_within_budget(&h, job(0), PRE_PLAY_BUDGET);
    writeln!(f, "stall {} {result:?}", t.elapsed().as_micros()).unwrap();
    let t = Instant::now();
    let result = run_pass(&h, &a, scope, pass());
    writeln!(
        f,
        "after {} pending={} offline={} busy={}",
        t.elapsed().as_micros(),
        result.pending_units,
        result.offline,
        result.not_started
    )
    .unwrap();
}
