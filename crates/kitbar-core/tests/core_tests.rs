use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use kitbar_core::paths::KitbarPaths;
use kitbar_core::registry::{compute_file_sha256, current_platform_key, extract_archive_safe, RegistryClient};
use kitbar_core::slots::{gc_old_releases, install_release, list_installed_versions, resolve_current_dir, switch_current};
#[cfg(unix)]
use kitbar_core::supervisor::{run_bootstrap_hook, LaunchServiceConfig, ProcessSupervisor};
use kitbar_core::{KitbarEngine, KitbarError};
use kitbar_protocol::ipc::SystemRunState;
use kitbar_protocol::manifest::{
    ArtifactSpec, CatalogBranchSpec, CatalogReleaseItem, CatalogSystemEntry, HealthCheckSpec,
    ReleaseNotes, ShimSpec, SystemKind, SystemManifest, TeamCatalog,
};
#[cfg(unix)]
use kitbar_protocol::manifest::RestartPolicy;
use sha2::{Digest, Sha256};
use tar::Builder;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn make_tar_gz(files: &[(&str, &[u8], u32)], out_path: &Path) -> String {
    let file = File::create(out_path).unwrap();
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar = Builder::new(enc);
    for (name, bytes, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        tar.append_data(&mut header, *name, *bytes).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap();
    compute_file_sha256(out_path).unwrap()
}

fn make_raw_tar_gz_with_traversal(out_path: &Path) {
    let file = File::create(out_path).unwrap();
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar = Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    let data = b"evil";
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    // Write raw header path bypassing tar::Builder's safe path check using raw bytes
    let name_bytes = b"../../evil.txt";
    header.as_gnu_mut().unwrap().name[..name_bytes.len()].copy_from_slice(name_bytes);
    header.set_cksum();
    tar.append(&header, &data[..]).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
}

#[test]
fn zip_slip_path_traversal_is_blocked() {
    let tmp = TempDir::new().unwrap();
    let evil_tar = tmp.path().join("evil.tar.gz");
    make_raw_tar_gz_with_traversal(&evil_tar);

    let dest = tmp.path().join("extract");
    let res = extract_archive_safe(&evil_tar, &dest);
    assert!(matches!(res, Err(KitbarError::UnsafeArchivePath(_))));
    assert!(!tmp.path().join("evil.txt").exists());
}

#[test]
fn zip_slip_in_zip_is_blocked() {
    let tmp = TempDir::new().unwrap();
    let evil_zip = tmp.path().join("evil.zip");
    {
        let file = File::create(&evil_zip).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("../escape.txt", opts).unwrap();
        zw.write_all(b"boom").unwrap();
        zw.finish().unwrap();
    }
    let dest = tmp.path().join("extract");
    let res = extract_archive_safe(&evil_zip, &dest);
    assert!(matches!(res, Err(KitbarError::UnsafeArchivePath(_))));
}

#[test]
fn immutable_slots_upgrade_rollback_and_gc_preserve_data() {
    let tmp = TempDir::new().unwrap();
    let paths = KitbarPaths::from_root(tmp.path());
    paths.ensure_base_dirs().unwrap();

    let pkg1 = tmp.path().join("v1.tar.gz");
    make_tar_gz(&[("bin/tool", b"echo v1", 0o755)], &pkg1);

    let pkg2 = tmp.path().join("v2.tar.gz");
    make_tar_gz(&[("bin/tool", b"echo v2", 0o755)], &pkg2);

    let pkg3 = tmp.path().join("v3.tar.gz");
    make_tar_gz(&[("bin/tool", b"echo v3", 0o755)], &pkg3);

    let mk_manifest = |ver: &str| SystemManifest {
        schema_version: "1".into(),
        id: "demo-cli".into(),
        version: ver.into(),
        kind: SystemKind::Cli,
        branch: None,
        published_at: None,
        release_notes: None,
        artifacts: BTreeMap::from([(
            current_platform_key().into(),
            ArtifactSpec {
                url: "http://localhost/unused".into(),
                sha256: "unused".into(),
                ed25519_sig: None,
            },
        )]),
        requires: vec![],
        env: BTreeMap::new(),
        env_exports: BTreeMap::new(),
        path_exports: vec![],
        bootstrap: vec![],
        service: None,
        shims: vec![ShimSpec {
            name: "demo".into(),
            target: "./bin/tool".into(),
            default_args: vec![],
        }],
        actions: vec![],
    };

    install_release(&paths, &mk_manifest("1.0.0"), &pkg1).unwrap();
    switch_current(&paths, "demo-cli", "1.0.0").unwrap();
    fs::write(paths.data_dir("demo-cli").join("keep.txt"), b"persist").unwrap();

    install_release(&paths, &mk_manifest("1.1.0"), &pkg2).unwrap();
    switch_current(&paths, "demo-cli", "1.1.0").unwrap();
    assert_eq!(
        fs::read_to_string(resolve_current_dir(&paths, "demo-cli").unwrap().join("bin/tool")).unwrap(),
        "echo v2"
    );

    install_release(&paths, &mk_manifest("1.2.0"), &pkg3).unwrap();
    switch_current(&paths, "demo-cli", "1.2.0").unwrap();
    gc_old_releases(&paths, "demo-cli", "1.2.0", 2).unwrap();

    let remaining = list_installed_versions(&paths, "demo-cli");
    assert_eq!(remaining, vec!["1.2.0".to_string(), "1.1.0".to_string()]);

    // Rollback to 1.1.0 and ensure data/ file survived.
    switch_current(&paths, "demo-cli", "1.1.0").unwrap();
    assert_eq!(
        fs::read_to_string(resolve_current_dir(&paths, "demo-cli").unwrap().join("bin/tool")).unwrap(),
        "echo v2"
    );
    assert_eq!(
        fs::read_to_string(paths.data_dir("demo-cli").join("keep.txt")).unwrap(),
        "persist"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn supervisor_kills_entire_process_tree_without_orphans() {
    let tmp = TempDir::new().unwrap();
    let paths = KitbarPaths::from_root(tmp.path());
    paths.ensure_base_dirs().unwrap();

    let pid_file = tmp.path().join("grandchild.pid");
    let script_path = tmp.path().join("spawn_tree.sh");
    fs::write(
        &script_path,
        format!(
            "#!/bin/sh\nsleep 60 &\necho $! > \"{}\"\nwait\n",
            pid_file.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let (events_tx, _) = tokio::sync::broadcast::channel(32);
    let (changed_tx, _) = tokio::sync::mpsc::unbounded_channel();
    let supervisor = ProcessSupervisor::new(paths.clone(), events_tx, changed_tx);

    supervisor
        .start_service(LaunchServiceConfig {
            system_id: "tree-test".into(),
            work_dir: tmp.path().to_path_buf(),
            command: script_path.to_string_lossy().to_string(),
            args: vec![],
            env: BTreeMap::new(),
            ports: vec![],
            graceful_shutdown_ms: 400,
            restart_policy: RestartPolicy::default(),
            healthcheck: None,
        })
        .await
        .unwrap();

    // Wait for grandchild PID file to appear.
    let mut grandchild_pid: Option<i32> = None;
    for _ in 0..30 {
        if let Ok(raw) = fs::read_to_string(&pid_file) {
            if let Ok(p) = raw.trim().parse::<i32>() {
                grandchild_pid = Some(p);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let gpid = grandchild_pid.expect("grandchild pid should be recorded");

    supervisor.stop_service("tree-test").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    // SAFETY: signal 0 probes process existence without sending a signal.
    let alive = unsafe { libc::kill(gpid, 0) } == 0;
    assert!(!alive, "grandchild process {gpid} must be terminated");
}

#[tokio::test]
async fn engine_preflight_download_verify_and_offline_fallback() {
    let tmp = TempDir::new().unwrap();
    let paths = KitbarPaths::from_root(tmp.path().join("home"));
    paths.ensure_base_dirs().unwrap();

    let pkg_path = tmp.path().join("cli-1.0.0.tar.gz");
    let pkg_sha = make_tar_gz(&[("bin/hello", b"#!/bin/sh\necho hi\n", 0o755)], &pkg_path);
    let pkg_bytes = fs::read(&pkg_path).unwrap();

    // Also verify SHA256 mismatch rejection directly via RegistryClient against a bad hash.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let manifest = SystemManifest {
        schema_version: "1".into(),
        id: "hello-cli".into(),
        version: "1.0.0".into(),
        kind: SystemKind::Cli,
        branch: None,
        published_at: None,
        release_notes: None,
        artifacts: BTreeMap::from([(
            current_platform_key().into(),
            ArtifactSpec {
                url: format!("{base_url}/artifacts/hello-cli.tar.gz"),
                sha256: pkg_sha.clone(),
                ed25519_sig: None,
            },
        )]),
        requires: vec![],
        env: BTreeMap::new(),
        env_exports: BTreeMap::new(),
        path_exports: vec![],
        bootstrap: vec![],
        service: None,
        shims: vec![ShimSpec {
            name: "hello-cli".into(),
            target: "./bin/hello".into(),
            default_args: vec![],
        }],
        actions: vec![],
    };

    let catalog = TeamCatalog {
        schema_version: "1".into(),
        team: "Test-Team".into(),
        channel: "stable".into(),
        available_channels: vec![],
        updated_at: None,
        shared_env: BTreeMap::from([("TEAM_ENV".into(), "test".into())]),
        systems: vec![CatalogSystemEntry {
            id: "hello-cli".into(),
            name: "Hello CLI".into(),
            description: "CLI fixture".into(),
            kind: SystemKind::Cli,
            latest_version: "1.0.0".into(),
            min_supported_version: Some("1.0.0".into()),
            auto_start: false,
            required: true,
            depends_on: vec![],
            manifest_url: format!("{base_url}/manifest.json"),
            default_branch: None,
            branches: BTreeMap::new(),
            releases: vec![],
        }],
    };

    let catalog_json = serde_json::to_vec(&catalog).unwrap();
    let manifest_json = serde_json::to_vec(&manifest).unwrap();

    let server_handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let cat = catalog_json.clone();
            let man = manifest_json.clone();
            let pkg = pkg_bytes.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (ct, body) = match path {
                    "/catalog.json" => ("application/json", cat),
                    "/manifest.json" => ("application/json", man),
                    "/artifacts/hello-cli.tar.gz" => ("application/octet-stream", pkg),
                    _ => ("text/plain", b"not found".to_vec()),
                };
                let status = if ct == "text/plain" {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(header.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    // 1. Check SHA256 mismatch rejection
    let reg = RegistryClient::new().unwrap();
    let bad_art = ArtifactSpec {
        url: format!("{base_url}/artifacts/hello-cli.tar.gz"),
        sha256: hex::encode(Sha256::digest(b"corrupted")),
        ed25519_sig: None,
    };
    let bad_dest = tmp.path().join("bad.tar.gz");
    let bad_res = reg.download_and_verify(&bad_art, &bad_dest).await;
    assert!(
        matches!(bad_res, Err(KitbarError::ChecksumMismatch { .. })),
        "unexpected bad_res: {bad_res:?}"
    );
    assert!(!bad_dest.exists());

    // 2. Run preflight against local HTTP mock server
    let engine = KitbarEngine::new(paths.clone(), Some(format!("{base_url}/catalog.json"))).unwrap();
    engine.run_preflight().await.unwrap();

    let snap = engine.snapshot().await;
    assert!(!snap.offline_mode);
    assert_eq!(snap.systems.len(), 1);
    assert_eq!(snap.systems[0].state, SystemRunState::Ready);
    assert_eq!(snap.systems[0].installed_version.as_deref(), Some("1.0.0"));

    // 3. Shut down HTTP server and verify offline cache fallback
    server_handle.abort();
    let offline_snap = engine.sync_catalog().await.unwrap();
    assert!(offline_snap.offline_mode);
    assert_eq!(offline_snap.systems.len(), 1);
    let _ = HealthCheckSpec::Tcp {
        host: "127.0.0.1".into(),
        port: 1,
        interval_ms: 1000,
        timeout_ms: 500,
        failure_threshold: 1,
    };
}

#[tokio::test]
async fn multi_branch_release_notes_and_version_switching() {
    use kitbar_protocol::ipc::UpdateSettingsParams;

    let tmp = TempDir::new().unwrap();
    let paths = KitbarPaths::from_root(tmp.path().join("home"));
    paths.ensure_base_dirs().unwrap();

    let pkg100 = tmp.path().join("app-1.0.0.tar.gz");
    let sha100 = make_tar_gz(&[("bin/app", b"#!/bin/sh\necho 1.0.0\n", 0o755)], &pkg100);
    let bytes100 = fs::read(&pkg100).unwrap();

    let pkg110 = tmp.path().join("app-1.1.0.tar.gz");
    let sha110 = make_tar_gz(&[("bin/app", b"#!/bin/sh\necho 1.1.0\n", 0o755)], &pkg110);
    let bytes110 = fs::read(&pkg110).unwrap();

    let pkg120_beta = tmp.path().join("app-1.2.0-beta.1.tar.gz");
    let sha120_beta = make_tar_gz(
        &[("bin/app", b"#!/bin/sh\necho 1.2.0-beta.1\n", 0o755)],
        &pkg120_beta,
    );
    let bytes120_beta = fs::read(&pkg120_beta).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let mk_cli_manifest = |ver: &str, branch: &str, sha: String, summary: &str, breaking: Vec<&str>| SystemManifest {
        schema_version: "1".into(),
        id: "app".into(),
        version: ver.into(),
        kind: SystemKind::Cli,
        branch: Some(branch.into()),
        published_at: None,
        release_notes: Some(ReleaseNotes {
            summary: summary.into(),
            highlights: vec![format!("特性 {ver}")],
            breaking_changes: breaking.into_iter().map(String::from).collect(),
            body: None,
            url: None,
        }),
        artifacts: BTreeMap::from([(
            current_platform_key().into(),
            ArtifactSpec {
                url: format!("{base_url}/artifacts/app-{ver}.tar.gz"),
                sha256: sha,
                ed25519_sig: None,
            },
        )]),
        requires: vec![],
        env: BTreeMap::new(),
        env_exports: BTreeMap::new(),
        path_exports: vec![],
        bootstrap: vec![],
        service: None,
        shims: vec![ShimSpec {
            name: "app".into(),
            target: "./bin/app".into(),
            default_args: vec![],
        }],
        actions: vec![],
    };

    let m100 = serde_json::to_vec(&mk_cli_manifest(
        "1.0.0",
        "stable",
        sha100,
        "初始稳定版",
        vec![],
    ))
    .unwrap();
    let m110 = serde_json::to_vec(&mk_cli_manifest(
        "1.1.0",
        "stable",
        sha110,
        "稳定补丁版",
        vec![],
    ))
    .unwrap();
    let m120 = serde_json::to_vec(&mk_cli_manifest(
        "1.2.0-beta.1",
        "beta",
        sha120_beta,
        "Beta 预览版本",
        vec!["配置文件格式微调"],
    ))
    .unwrap();

    let catalog = TeamCatalog {
        schema_version: "1".into(),
        team: "IM-Team".into(),
        channel: "stable".into(),
        available_channels: vec!["stable".into(), "beta".into()],
        updated_at: None,
        shared_env: BTreeMap::new(),
        systems: vec![CatalogSystemEntry {
            id: "app".into(),
            name: "Demo App".into(),
            description: "Multi-branch CLI".into(),
            kind: SystemKind::Cli,
            latest_version: "1.0.0".into(),
            min_supported_version: Some("1.0.0".into()),
            auto_start: false,
            required: true,
            depends_on: vec![],
            manifest_url: format!("{base_url}/m/1.0.0.json"),
            default_branch: Some("stable".into()),
            branches: BTreeMap::from([
                (
                    "stable".into(),
                    CatalogBranchSpec {
                        label: Some("稳定版".into()),
                        description: None,
                        latest_version: "1.0.0".into(),
                        min_supported_version: Some("1.0.0".into()),
                        manifest_url: format!("{base_url}/m/1.0.0.json"),
                        stability: Some("stable".into()),
                    },
                ),
                (
                    "beta".into(),
                    CatalogBranchSpec {
                        label: Some("体验版".into()),
                        description: None,
                        latest_version: "1.2.0-beta.1".into(),
                        min_supported_version: None,
                        manifest_url: format!("{base_url}/m/1.2.0-beta.1.json"),
                        stability: Some("beta".into()),
                    },
                ),
            ]),
            releases: vec![
                CatalogReleaseItem {
                    version: "1.2.0-beta.1".into(),
                    branch: "beta".into(),
                    manifest_url: format!("{base_url}/m/1.2.0-beta.1.json"),
                    published_at: None,
                    release_notes: Some(ReleaseNotes {
                        summary: "Beta 预览版本".into(),
                        highlights: vec!["特性 1.2.0-beta.1".into()],
                        breaking_changes: vec!["配置文件格式微调".into()],
                        body: None,
                        url: None,
                    }),
                    yanked: false,
                },
                CatalogReleaseItem {
                    version: "1.1.0".into(),
                    branch: "stable".into(),
                    manifest_url: format!("{base_url}/m/1.1.0.json"),
                    published_at: None,
                    release_notes: Some(ReleaseNotes {
                        summary: "稳定补丁版".into(),
                        highlights: vec!["特性 1.1.0".into()],
                        breaking_changes: vec![],
                        body: None,
                        url: None,
                    }),
                    yanked: false,
                },
                CatalogReleaseItem {
                    version: "1.0.0".into(),
                    branch: "stable".into(),
                    manifest_url: format!("{base_url}/m/1.0.0.json"),
                    published_at: None,
                    release_notes: Some(ReleaseNotes {
                        summary: "初始稳定版".into(),
                        highlights: vec![],
                        breaking_changes: vec![],
                        body: None,
                        url: None,
                    }),
                    yanked: false,
                },
            ],
        }],
    };
    let cat_bytes = serde_json::to_vec(&catalog).unwrap();

    let server_handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let cat = cat_bytes.clone();
            let j100 = m100.clone();
            let j110 = m110.clone();
            let j120 = m120.clone();
            let b100 = bytes100.clone();
            let b110 = bytes110.clone();
            let b120 = bytes120_beta.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (ct, body) = match path {
                    "/catalog.json" => ("application/json", cat),
                    "/m/1.0.0.json" => ("application/json", j100),
                    "/m/1.1.0.json" => ("application/json", j110),
                    "/m/1.2.0-beta.1.json" => ("application/json", j120),
                    "/artifacts/app-1.0.0.tar.gz" => ("application/octet-stream", b100),
                    "/artifacts/app-1.1.0.tar.gz" => ("application/octet-stream", b110),
                    "/artifacts/app-1.2.0-beta.1.tar.gz" => ("application/octet-stream", b120),
                    _ => ("text/plain", b"not found".to_vec()),
                };
                let status = if ct == "text/plain" {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(header.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    let engine = KitbarEngine::new(paths.clone(), Some(format!("{base_url}/catalog.json"))).unwrap();
    engine.run_preflight().await.unwrap();

    let snap = engine.snapshot().await;
    assert_eq!(snap.available_channels, vec!["stable", "beta"]);
    let sys = &snap.systems[0];
    assert_eq!(sys.active_branch, "stable");
    assert_eq!(sys.installed_version.as_deref(), Some("1.0.0"));
    assert_eq!(sys.branches.len(), 2);
    assert_eq!(sys.releases.len(), 3);
    assert_eq!(
        sys.installed_release_notes.as_ref().unwrap().summary,
        "初始稳定版"
    );

    // 1. Switch system branch to beta and apply
    let snap_beta = engine.switch_branch("app", Some("beta".into()), true).await.unwrap();
    let sys_beta = &snap_beta.systems[0];
    assert_eq!(sys_beta.active_branch, "beta");
    assert_eq!(sys_beta.installed_branch.as_deref(), Some("beta"));
    assert!(sys_beta.branch_overridden);
    assert_eq!(sys_beta.installed_version.as_deref(), Some("1.2.0-beta.1"));
    assert_eq!(
        sys_beta.installed_release_notes.as_ref().unwrap().breaking_changes,
        vec!["配置文件格式微调".to_string()]
    );

    // 2. Switch to an arbitrary version (1.1.0)
    let snap_110 = engine.switch_version("app", "1.1.0").await.unwrap();
    assert_eq!(snap_110.systems[0].installed_version.as_deref(), Some("1.1.0"));
    assert_eq!(
        fs::read_to_string(resolve_current_dir(&paths, "app").unwrap().join("bin/app")).unwrap(),
        "#!/bin/sh\necho 1.1.0\n"
    );

    // 3. Reset branch override back to team default (stable -> 1.0.0)
    let snap_reset = engine.switch_branch("app", None, true).await.unwrap();
    assert!(!snap_reset.systems[0].branch_overridden);
    assert_eq!(snap_reset.systems[0].active_branch, "stable");
    assert_eq!(snap_reset.systems[0].installed_version.as_deref(), Some("1.0.0"));

    // 4. Switch global team channel -> system follows automatically & flags branch_sync_needed
    let snap_ch = engine
        .update_settings(UpdateSettingsParams {
            registry_url: None,
            channel: Some("beta".into()),
            keep_daemon_on_quit: None,
        })
        .await
        .unwrap();
    assert_eq!(snap_ch.channel, "beta");
    assert_eq!(snap_ch.systems[0].active_branch, "beta");
    assert_eq!(snap_ch.systems[0].latest_version, "1.2.0-beta.1");
    assert!(snap_ch.systems[0].branch_sync_needed);

    server_handle.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn bootstrap_hook_uses_child_path_and_logs_spawn_failure() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let bin_dir = tmp.path().join("custom-bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let script = bin_dir.join("kitbar-hook-echo");
    fs::write(&script, "#!/bin/sh\necho hook-ok\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let mut env = BTreeMap::new();
    env.insert("PATH".into(), bin_dir.to_string_lossy().to_string());
    let log_path = tmp.path().join("logs").join("bootstrap.log");

    run_bootstrap_hook(tmp.path(), "kitbar-hook-echo", &[], &env, &log_path)
        .await
        .expect("bootstrap hook should resolve command from child env PATH");
    let ok_log = fs::read_to_string(&log_path).unwrap();
    assert!(ok_log.contains("hook-ok"), "expected hook stdout in bootstrap.log, got: {ok_log}");

    let err = run_bootstrap_hook(tmp.path(), "missing-kitbar-hook-bin", &[], &env, &log_path)
        .await
        .expect_err("missing hook command should fail");
    assert!(matches!(err, KitbarError::BootstrapFailed { .. }));

    let fail_log = fs::read_to_string(&log_path).unwrap();
    assert!(
        fail_log.contains("missing-kitbar-hook-bin") && fail_log.contains("failed"),
        "expected spawn failure details in bootstrap.log, got: {fail_log}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn supervisor_spawn_failure_logs_error_without_double_prefix() {
    let tmp = TempDir::new().unwrap();
    let paths = KitbarPaths::from_root(tmp.path());
    paths.ensure_base_dirs().unwrap();

    let (events_tx, _) = tokio::sync::broadcast::channel(16);
    let (state_tx, _) = tokio::sync::mpsc::unbounded_channel();
    let supervisor = ProcessSupervisor::new(paths.clone(), events_tx, state_tx);

    let missing_cmd = "kitbar-nonexistent-daemon-cmd";
    let mut env = BTreeMap::new();
    env.insert("PATH".into(), tmp.path().to_string_lossy().to_string());

    supervisor
        .start_service(LaunchServiceConfig {
            system_id: "broken-svc".into(),
            work_dir: tmp.path().to_path_buf(),
            command: missing_cmd.into(),
            args: vec![],
            env,
            ports: vec![],
            graceful_shutdown_ms: 500,
            restart_policy: RestartPolicy {
                enabled: false,
                max_retries: 0,
                initial_backoff_ms: 100,
                max_backoff_ms: 500,
            },
            healthcheck: None,
        })
        .await
        .unwrap();

    let mut last_err = None;
    let mut state = None;
    for _ in 0..40 {
        let tel = supervisor.telemetry_snapshot().await;
        if let Some(entry) = tel.get("broken-svc") {
            state = entry.state;
            if entry.state == Some(SystemRunState::Error) {
                last_err = entry.last_error.clone();
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    assert_eq!(state, Some(SystemRunState::Error));
    let err_msg = last_err.expect("expected last_error on spawn failure");
    assert!(
        err_msg.contains(missing_cmd),
        "expected command name in last_error, got: {err_msg}"
    );
    assert!(
        !err_msg.contains("服务进程管理异常"),
        "last_error should not contain redundant wrapper prefix, got: {err_msg}"
    );

    let log_content = fs::read_to_string(paths.service_log_file("broken-svc"))
        .expect("service.log should be written on spawn failure");
    assert!(
        log_content.contains("[KITBAR] 启动失败:") && log_content.contains(missing_cmd),
        "expected spawn failure line in service.log, got: {log_content}"
    );
}
