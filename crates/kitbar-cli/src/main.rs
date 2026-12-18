use clap::{Parser, Subcommand};
use kitbar_core::transport::IpcClient;
use kitbar_core::KitbarPaths;
use kitbar_protocol::ipc::{
    DaemonSnapshot, DoctorReport, ReadLogsResponse, ReleaseEntryView, ReleaseNotesView,
};
use serde_json::{json, Value};

#[derive(Debug, Parser)]
#[command(name = "kitbar", about = "Kitbar 团队系统管理工具命令行入口")]
struct Cli {
    #[arg(long, global = true, help = "以 JSON 格式输出结果")]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    #[command(about = "查看所有团队系统的当前状态")]
    Status,
    #[command(about = "同步远端团队清单")]
    Sync,
    #[command(about = "启动或安装指定系统")]
    Start { id: String },
    #[command(about = "停止指定系统")]
    Stop { id: String },
    #[command(about = "重启指定系统")]
    Restart { id: String },
    #[command(about = "升级或安装到最新版本")]
    Upgrade { id: String },
    #[command(about = "回滚到上一版本或指定版本")]
    Rollback {
        id: String,
        version: Option<String>,
    },
    #[command(about = "查看或切换系统的发布分支")]
    Branch {
        id: String,
        branch: Option<String>,
        #[arg(long, help = "取消单独指定，恢复跟随团队默认通道")]
        reset: bool,
        #[arg(long, help = "仅记录分支偏好，暂不立即下载或重启")]
        no_apply: bool,
    },
    #[command(about = "安装或切换到任意指定版本")]
    Switch { id: String, version: String },
    #[command(about = "查看系统可安装版本与发布记录")]
    Releases {
        id: String,
        #[arg(long, help = "仅过滤指定分支")]
        branch: Option<String>,
    },
    #[command(about = "查看指定版本的 Release Notes 更新日志")]
    Notes {
        id: String,
        version: Option<String>,
    },
    #[command(about = "运行环境与端口自检")]
    Doctor {
        #[arg(long, help = "自动执行可修复项")]
        fix: bool,
    },
    #[command(about = "查看系统最近日志")]
    Logs {
        id: String,
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: usize,
    },
    #[command(about = "导出诊断摘要")]
    Diagnostics,
    #[command(about = "停止全部托管服务并退出 kitbard")]
    Shutdown,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let paths = KitbarPaths::resolve()?;
    let client = IpcClient::new(paths);

    // Ensure protocol handshake before dispatching commands.
    client.hello().await?;

    match cli.command {
        Commands::Status => {
            let snap: DaemonSnapshot = client.call("get_snapshot", Value::Null).await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Sync => {
            let snap: DaemonSnapshot = client.call("sync_catalog", Value::Null).await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Start { id } => {
            let snap: DaemonSnapshot = client
                .call("start_system", json!({ "systemId": id }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Stop { id } => {
            let snap: DaemonSnapshot = client
                .call("stop_system", json!({ "systemId": id }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Restart { id } => {
            let snap: DaemonSnapshot = client
                .call("restart_system", json!({ "systemId": id }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Upgrade { id } => {
            let snap: DaemonSnapshot = client
                .call("upgrade_system", json!({ "systemId": id }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Rollback { id, version } => {
            let snap: DaemonSnapshot = client
                .call("rollback_system", json!({ "systemId": id, "version": version }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Branch {
            id,
            branch,
            reset,
            no_apply,
        } => {
            if branch.is_none() && !reset {
                let snap: DaemonSnapshot = client.call("get_snapshot", Value::Null).await?;
                let sys = snap
                    .systems
                    .into_iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| anyhow::anyhow!("未找到系统: {id}"))?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&sys.branches)?);
                } else {
                    println!(
                        "{} 当前分支: {} ({}) | 团队通道: {}",
                        sys.name,
                        sys.active_branch,
                        if sys.branch_overridden {
                            "已单独指定"
                        } else {
                            "跟随团队默认"
                        },
                        snap.channel
                    );
                    for b in &sys.branches {
                        let active_mark = if b.is_active { "*" } else { " " };
                        let def_mark = if b.is_default { " [默认]" } else { "" };
                        let desc = b.description.as_deref().unwrap_or("");
                        println!(
                            " {active_mark} {} ({}) -> v{}{def_mark} {}",
                            b.name, b.label, b.latest_version, desc
                        );
                    }
                }
            } else {
                let target_branch = if reset { None } else { branch };
                let snap: DaemonSnapshot = client
                    .call(
                        "switch_branch",
                        json!({
                            "systemId": id,
                            "branch": target_branch,
                            "apply": !no_apply
                        }),
                    )
                    .await?;
                print_snapshot(&snap, cli.json);
            }
        }
        Commands::Switch { id, version } => {
            let snap: DaemonSnapshot = client
                .call("switch_version", json!({ "systemId": id, "version": version }))
                .await?;
            print_snapshot(&snap, cli.json);
        }
        Commands::Releases { id, branch } => {
            let snap: DaemonSnapshot = client.call("get_snapshot", Value::Null).await?;
            let sys = snap
                .systems
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| anyhow::anyhow!("未找到系统: {id}"))?;
            let filtered: Vec<ReleaseEntryView> = sys
                .releases
                .into_iter()
                .filter(|r| branch.as_deref().map(|b| r.branch == b).unwrap_or(true))
                .collect();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&filtered)?);
            } else {
                println!("{} 可用版本（当前分支: {}）:", sys.name, sys.active_branch);
                for rel in &filtered {
                    let mut flags = Vec::new();
                    if rel.is_installed {
                        flags.push("当前运行");
                    } else if rel.is_cached {
                        flags.push("已缓存");
                    }
                    if rel.is_latest_on_branch {
                        flags.push("分支最新");
                    }
                    if rel.yanked {
                        flags.push("已撤回");
                    }
                    let flag_str = if flags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", flags.join(", "))
                    };
                    let date = rel
                        .published_at
                        .map(|t| t.format("%Y-%m-%d").to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let summary = rel
                        .release_notes
                        .as_ref()
                        .map(|n| n.summary.as_str())
                        .unwrap_or("");
                    let breaking = rel
                        .release_notes
                        .as_ref()
                        .map(|n| !n.breaking_changes.is_empty())
                        .unwrap_or(false);
                    let warn_str = if breaking { " [含破坏性变更]" } else { "" };
                    println!(
                        "  v{} ({}) · {date}{flag_str}{warn_str} — {summary}",
                        rel.version, rel.branch
                    );
                }
            }
        }
        Commands::Notes { id, version } => {
            let snap: DaemonSnapshot = client.call("get_snapshot", Value::Null).await?;
            let sys = snap
                .systems
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| anyhow::anyhow!("未找到系统: {id}"))?;
            let target_ver = version.unwrap_or_else(|| sys.latest_version.clone());
            let rel = sys.releases.into_iter().find(|r| r.version == target_ver);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rel)?);
            } else {
                let notes = rel
                    .as_ref()
                    .and_then(|r| r.release_notes.as_ref())
                    .or_else(|| {
                        if target_ver == sys.latest_version {
                            sys.latest_release_notes.as_ref()
                        } else if sys.installed_version.as_deref() == Some(target_ver.as_str()) {
                            sys.installed_release_notes.as_ref()
                        } else {
                            None
                        }
                    });
                let branch_label = rel
                    .as_ref()
                    .map(|r| r.branch.as_str())
                    .unwrap_or(&sys.active_branch);
                print_release_notes(&sys.name, &target_ver, branch_label, notes);
            }
        }
        Commands::Doctor { fix } => {
            let report: DoctorReport = if fix {
                client
                    .call("fix_doctor", json!({ "checkId": null }))
                    .await?
            } else {
                client.call("run_doctor", Value::Null).await?
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("环境体检结果 ({:?}):", report.overall);
                for item in &report.checks {
                    println!("  - [{:?}] {}: {}", item.status, item.title, item.detail);
                }
            }
        }
        Commands::Logs { id, lines } => {
            let resp: ReadLogsResponse = client
                .call("read_logs", json!({ "systemId": id, "lines": lines }))
                .await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else {
                for line in resp.lines {
                    println!("{line}");
                }
            }
        }
        Commands::Diagnostics => {
            let val: Value = client.call("diagnostics", Value::Null).await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&val)?);
            } else if let Some(text) = val.get("text").and_then(|v| v.as_str()) {
                println!("{text}");
            }
        }
        Commands::Shutdown => {
            let val: Value = client.call("shutdown_daemon", Value::Null).await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&val)?);
            } else {
                println!("已通知 kitbard 停止全部服务并退出。");
            }
        }
    }

    Ok(())
}

fn print_snapshot(snap: &DaemonSnapshot, as_json: bool) {
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(snap).unwrap_or_default()
        );
        return;
    }
    println!(
        "团队: {} ({}) | 状态: {:?} | 离线模式: {} | 数据目录: {}",
        snap.team, snap.channel, snap.overall, snap.offline_mode, snap.kitbar_home
    );
    for sys in &snap.systems {
        let cur = sys.installed_version.as_deref().unwrap_or("-");
        let upd = if sys.update_available {
            format!(" -> 可升级 {}", sys.latest_version)
        } else if sys.branch_sync_needed {
            format!(" -> 切换分支目标 {}", sys.latest_version)
        } else {
            String::new()
        };
        let pid_str = sys
            .pid
            .map(|p| format!(" PID:{p}"))
            .unwrap_or_default();
        println!(
            "  [{:?}] {} ({:?}) [{}] v{cur}{upd}{pid_str}",
            sys.state, sys.name, sys.kind, sys.active_branch
        );
    }
}

fn print_release_notes(
    system_name: &str,
    version: &str,
    branch: &str,
    notes: Option<&ReleaseNotesView>,
) {
    println!("=== {system_name} v{version} ({branch}) 更新说明 ===");
    let Some(n) = notes else {
        println!("暂无该版本的 Release Notes。");
        return;
    };
    if !n.summary.is_empty() {
        println!("摘要: {}", n.summary);
    }
    if !n.breaking_changes.is_empty() {
        println!("\n[!] 破坏性变更:");
        for item in &n.breaking_changes {
            println!("  - {item}");
        }
    }
    if !n.highlights.is_empty() {
        println!("\n变更亮点:");
        for item in &n.highlights {
            println!("  - {item}");
        }
    }
    if let Some(body) = &n.body {
        if !body.trim().is_empty() {
            println!("\n详细说明:\n{body}");
        }
    }
    if let Some(url) = &n.url {
        println!("\n完整说明链接: {url}");
    }
}
