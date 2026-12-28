//! A file-approved Droid order has a different contract from a behavior-witness job.
//! Both use the project's worktree and protected-ref locks, but never each other's receipts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use acan_core::{CommitId, Generation, TaskId};
use acan_droid::{SessionInit, SessionSettings, SpawnConfig};
use acan_git::TaskWorktree;
use acan_intent::{MAX_PROSE_CHARS, PathScope, RepoPath, RepoRules, ScopeEntry};
use anyhow::{Context, Result, bail, ensure};
use axum::extract::{Extension, Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::git::Workspace;
use crate::hook_gate::{ActiveOrderPolicy, HookRegistry, HookServer};
use crate::http::{ApiError, member};
use crate::land_v1::{
    CheckCommand, CheckPolicy, FrozenCheckSet, LandGateError, SecretMasker, V1LandReceipt,
    V1LandRequest, execute_v1_landing,
};
use crate::order_runner::{
    CardDecision, DeveloperAuthority, OrderRunSpec, OrderRunState, OrderRunnerManager, single_line,
};
use crate::plugin::{PluginConfig, install_plugin_bundle, verify_plugin_bundle};
use crate::settings::data::DataOwner;
use crate::{Host, Principal};

pub(crate) async fn interrupt_unfinished(store: &crate::EventStore) -> Result<()> {
    sqlx::query("UPDATE factory_orders SET phase='interrupted', error='Server restarted. Inspect the protected branch before retrying.' WHERE phase IN ('approved','running','checking')")
        .execute(&store.pool).await?;
    Ok(())
}

pub(crate) fn routes(api: &str) -> Router<Host> {
    Router::new()
        .route(&format!("{api}/factory"), get(map))
        .route(&format!("{api}/factory/orders"), get(orders).post(dispatch))
        .route(&format!("{api}/factory/orders/{{id}}"), get(detail))
        .route(&format!("{api}/factory/cards/{{id}}"), post(answer))
}

fn authorize(
    host: &Host,
    headers: &HeaderMap,
    owner: &DataOwner,
) -> Result<DeveloperAuthority, ApiError> {
    let caller = member(host, headers)?;
    if caller != owner.founder {
        return Err(ApiError::Forbidden("only the owner can operate Factory"));
    }
    host.note_view();
    if !host.is_mapped() {
        return Err(ApiError::NotMapped);
    }
    DeveloperAuthority::from_principal(&Principal::Member(caller))
        .map_err(|_| ApiError::Forbidden("developer required"))
}

fn workspace(host: &Host) -> Result<Arc<Workspace>, ApiError> {
    host.workspace()
        .ok_or(ApiError::Conflict("Factory needs a Git repository"))
}

#[derive(Default)]
pub(crate) struct Line {
    slot: Arc<AsyncMutex<()>>,
    pending: Mutex<Option<Job>>,
    runner: OrderRunnerManager,
}

impl Line {
    pub(crate) fn take(&self) -> Option<Job> {
        self.pending.lock().expect("Factory queue").take()
    }
}

#[derive(Serialize)]
struct Map {
    base: CommitId,
    branch: String,
    crates: BTreeMap<String, BTreeSet<RepoPath>>,
    checks: FrozenCheckSet,
}

async fn snapshot(workspace: &Workspace) -> Result<Map> {
    let repo = workspace.repo();
    let base = repo.protected_head().await?;
    let mut git = tokio::process::Command::new("git");
    acan_git::git_env::prepare(git.as_std_mut());
    let output = git
        .current_dir(repo.root())
        .args(["ls-tree", "-rz", &base.to_string()])
        .output()
        .await?;
    ensure!(
        output.status.success(),
        "could not read the protected Git tree"
    );
    let files: BTreeSet<_> = std::str::from_utf8(&output.stdout)?
        .split('\0')
        .filter_map(|record| record.split_once('\t'))
        .filter(|(mode, _)| mode.starts_with("100"))
        .map(|(_, path)| path)
        .collect();
    let mut crates = BTreeMap::<String, BTreeSet<RepoPath>>::new();
    for path in &files {
        if !path.ends_with(".rs")
            || path
                .split('/')
                .any(|part| matches!(part, ".git" | ".acan" | ".factory"))
        {
            continue;
        }
        let Some((root, _)) = path
            .rsplit_once("src/")
            .filter(|(root, _)| root.is_empty() || root.ends_with('/'))
        else {
            continue;
        };
        if !files.contains(format!("{root}Cargo.toml").as_str()) {
            continue;
        }
        if let Ok(file) = path.parse::<RepoPath>() {
            crates
                .entry(if root.is_empty() {
                    ".".into()
                } else {
                    root.trim_end_matches('/').into()
                })
                .or_default()
                .insert(file);
        }
    }
    let checks = FrozenCheckSet::freeze(
        vec![CheckCommand {
            id: "workspace-tests".into(),
            program: "cargo".into(),
            args: ["test", "--workspace", "--offline", "-j", "2"]
                .map(String::from)
                .into(),
        }],
        CheckPolicy::default(),
    )?;
    Ok(Map {
        base,
        branch: repo.protected_branch().into(),
        crates,
        checks,
    })
}

async fn map(
    State(host): State<Host>,
    Extension(owner): Extension<DataOwner>,
    headers: HeaderMap,
) -> Result<Json<Map>, ApiError> {
    authorize(&host, &headers, &owner)?;
    Ok(Json(snapshot(workspace(&host)?.as_ref()).await?))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    base: CommitId,
    branch: String,
    check_hash: String,
    intent: String,
    crates: Vec<String>,
    paths: Vec<RepoPath>,
}

impl Approval {
    fn prompt(&self) -> String {
        format!(
            "Edit only these worktree files: {}. Use Read and Edit, no shell, no Git. Acan runs checks. Intent: {}",
            self.paths
                .iter()
                .map(RepoPath::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            self.intent
        )
    }

    fn validate(&self, map: &Map) -> Result<PathScope, ApiError> {
        if self.base != map.base
            || self.branch != map.branch
            || self.check_hash != map.checks.sha256
        {
            return Err(ApiError::Conflict(
                "base or checks changed; reload and review again",
            ));
        }
        if self.intent.trim().is_empty() || !single_line(&self.prompt(), MAX_PROSE_CHARS) {
            return Err(ApiError::BadRequest(
                "use one line and fewer paths or a shorter intent",
            ));
        }
        if self.crates.is_empty()
            || self.crates.iter().collect::<BTreeSet<_>>().len() != self.crates.len()
            || self.crates.iter().any(|id| !map.crates.contains_key(id))
            || self.paths.is_empty()
            || self.paths.iter().collect::<BTreeSet<_>>().len() != self.paths.len()
            || self
                .paths
                .iter()
                .any(|file| !self.crates.iter().any(|id| map.crates[id].contains(file)))
        {
            return Err(ApiError::BadRequest(
                "select distinct files from the chosen crates",
            ));
        }
        PathScope::new(
            self.paths
                .iter()
                .cloned()
                .map(|path| ScopeEntry::File { path, new: false }),
        )
        .map_err(|_| ApiError::BadRequest("invalid file scope"))
    }
}

async fn dispatch(
    State(host): State<Host>,
    Extension(owner): Extension<DataOwner>,
    headers: HeaderMap,
    Json(approval): Json<Approval>,
) -> Result<Json<Value>, ApiError> {
    authorize(&host, &headers, &owner)?;
    let slot = host
        .factory()
        .slot
        .clone()
        .try_lock_owned()
        .map_err(|_| ApiError::Conflict("one Factory order is already in progress"))?;
    let workspace = workspace(&host)?;
    let map = snapshot(&workspace).await?;
    let scope = approval.validate(&map)?;
    let checks = map.checks;
    let record = json!({"selection":approval,"checks":checks,"owner":owner.founder});
    let id = sqlx::query("INSERT INTO factory_orders(approval, phase) VALUES (?, 'approved')")
        .bind(record.to_string())
        .execute(&host.store().pool)
        .await
        .map_err(anyhow::Error::from)?
        .last_insert_rowid();
    *host.factory().pending.lock().expect("Factory queue") = Some(Job {
        id,
        approval,
        checks,
        scope,
        _slot: slot,
    });
    host.wake_jobs();
    Ok(Json(json!({"id":id})))
}

async fn orders(
    State(host): State<Host>,
    Extension(owner): Extension<DataOwner>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize(&host, &headers, &owner)?;
    let rows: Vec<(i64,String,String)> = sqlx::query_as(
        "SELECT id, phase, json_extract(approval, '$.selection.intent') FROM factory_orders ORDER BY id DESC LIMIT 50"
    ).fetch_all(&host.store().pool).await.map_err(anyhow::Error::from)?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|(id, phase, intent)| json!({"id":id,"phase":phase,"intent":intent}))
            .collect(),
    )))
}

async fn detail(
    State(host): State<Host>,
    Extension(owner): Extension<DataOwner>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    authorize(&host, &headers, &owner)?;
    let row: Option<String> = sqlx::query_scalar(
        "SELECT json_object('id',id,'phase',phase,'approval',json(approval),'session_id',session_id,
        'error',error,'receipt',json(receipt)) FROM factory_orders WHERE id=?"
    ).bind(id).fetch_optional(&host.store().pool).await.map_err(anyhow::Error::from)?;
    let mut order: Value = serde_json::from_str(&row.ok_or(ApiError::NotFound("order"))?)
        .map_err(anyhow::Error::from)?;
    order["card"] = json!(host.factory().runner.pending_card(&id.to_string()));
    Ok(Json(order))
}

async fn answer(
    State(host): State<Host>,
    Extension(owner): Extension<DataOwner>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(decision): Json<CardDecision>,
) -> Result<Json<Value>, ApiError> {
    let authority = authorize(&host, &headers, &owner)?;
    host.factory()
        .runner
        .answer_card(&authority, &id, decision)
        .map_err(|_| ApiError::Conflict("Card closed or decision unavailable"))?;
    Ok(Json(json!({"answered":true})))
}

pub(crate) struct Job {
    id: i64,
    approval: Approval,
    checks: FrozenCheckSet,
    scope: PathScope,
    _slot: OwnedMutexGuard<()>,
}

impl Job {
    pub(crate) async fn run(self, host: Host) {
        let result = self.execute(&host).await;
        let (phase, error, receipt) = match result {
            Ok(receipt) => ("landed", None, Some(receipt)),
            Err(error) => {
                let reason = SecretMasker::default().mask(&format!("{error:#}"));
                let receipt = match error.downcast::<LandGateError>() {
                    Ok(LandGateError::ChecksFailed { receipt }) => Some(*receipt),
                    _ => None,
                };
                ("failed", Some(reason), receipt)
            }
        };
        if let Err(error) =
            sqlx::query("UPDATE factory_orders SET phase=?, error=?, receipt=? WHERE id=?")
                .bind(phase)
                .bind(error)
                .bind(receipt.map(|r| json!(r).to_string()))
                .bind(self.id)
                .execute(&host.store().pool)
                .await
        {
            tracing::error!(%error, order=self.id, "could not record Factory result");
        }
    }

    async fn execute(&self, host: &Host) -> Result<V1LandReceipt> {
        let workspace = host.workspace().context("Git workspace unavailable")?;
        // Core tasks count up from 1. Factory allocates down from the other end, never
        // crossing the midpoint, and refuses any existing slot instead of resetting it.
        let task: TaskId = format!("t-{}", u32::MAX - u32::try_from(self.id)? + 1).parse()?;
        let generation = Generation::new(1);
        let lock = workspace.lock_task(task).await;
        ensure!(
            workspace
                .repo()
                .worktrees()
                .generation(task)
                .await?
                .is_none(),
            "worktree slot occupied"
        );
        let tree = workspace.worktree(task, generation).await?;
        let result = self.process(host, &workspace, task, &tree).await;
        drop(lock);
        if let Err(error) = workspace.reset(task, generation).await {
            tracing::warn!(%error, %task, "Factory worktree cleanup failed");
        }
        result
    }

    async fn process(
        &self,
        host: &Host,
        workspace: &Workspace,
        task: TaskId,
        tree: &TaskWorktree,
    ) -> Result<V1LandReceipt> {
        ensure!(
            tree.head().await? == self.approval.base,
            "approved base changed before launch"
        );
        let rules = RepoRules::default();
        let session = self.turn(host, tree, &rules).await?;
        sqlx::query("UPDATE factory_orders SET phase='checking', session_id=? WHERE id=?")
            .bind(session)
            .bind(self.id)
            .execute(&host.store().pool)
            .await?;
        let _fence = host.fence_landings().await;
        let _write = workspace.lock_writes().await;
        let repo = workspace.repo();
        ensure!(
            repo.protected_head().await? == self.approval.base,
            "approved base changed during order"
        );
        Ok(execute_v1_landing(V1LandRequest {
            repo, task, worktree:tree, expected_base:&self.approval.base, expected_protected_head:&self.approval.base,
            scope:&self.scope, rules:&rules, author:&repo.author(),
            message:&format!("Factory order {}\n\nCo-authored-by: factory-droid[bot] <138933559+factory-droid[bot]@users.noreply.github.com>", self.id),
            frozen_checks:&self.checks, approved_check_hash:&self.approval.check_hash,
            masker:&SecretMasker::default(), event_sink:host.store(),
        }).await?)
    }

    async fn turn(&self, host: &Host, tree: &TaskWorktree, rules: &RepoRules) -> Result<String> {
        let id = self.id.to_string();
        let root = tempfile::tempdir()?;
        let hook_bin = std::env::current_exe()?
            .with_file_name(format!("acan-hook{}", std::env::consts::EXE_SUFFIX));
        ensure!(
            hook_bin.is_file(),
            "build acan-hook beside acan before starting an order"
        );
        let bundle = install_plugin_bundle(
            root.path(),
            &PluginConfig {
                hook_bin: hook_bin.clone(),
                mcp_url: None,
                version: env!("CARGO_PKG_VERSION").into(),
            },
        )?;
        verify_plugin_bundle(root.path(), &hook_bin)?;
        let registry = HookRegistry::new();
        registry.register_order(ActiveOrderPolicy {
            order_id: id.clone(),
            worktree_root: tree.path().to_owned(),
            scope: self.scope.clone(),
            rules: rules.clone(),
            allow_shell: false,
            allowed_mcp_tools: BTreeSet::new(),
        })?;
        #[cfg(unix)]
        let server = HookServer::bind_unix(root.path().join("gate.sock"), registry.clone()).await?;
        #[cfg(windows)]
        let server = HookServer::bind_default_named_pipe(registry.clone())?;
        let config = SpawnConfig::default()
            .with_working_dir(tree.path())
            .with_version_policy("=1.38.0".parse()?)
            .with_args([
                "--require-folder-trust".into(),
                "--settings".into(),
                bundle.hooks.into_os_string(),
            ])?;
        let runner = &host.factory().runner;
        sqlx::query("UPDATE factory_orders SET phase='running' WHERE id=?")
            .bind(self.id)
            .execute(&host.store().pool)
            .await?;
        runner.start(
            OrderRunSpec {
                order_id: id.clone(),
                prompt: self.approval.prompt(),
                spawn_config: config,
                init: SessionInit {
                    machine_id: "acan-factory",
                    cwd: tree.path(),
                },
                settings: SessionSettings {
                    model_id: "claude-haiku-4-5-20251001".into(),
                    reasoning_effort: "off".into(),
                    autonomy_level: "low".into(),
                },
                startup_timeout: Duration::from_secs(35),
                hook_endpoint: Some(server.endpoint().into()),
            },
            Some(registry.clone()),
        )?;
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            match runner.state(&id).context("missing Droid attempt")? {
                OrderRunState::Running
                | OrderRunState::WaitingCard { .. }
                | OrderRunState::PausedLimit { .. } => continue,
                OrderRunState::Completed => break,
                OrderRunState::Cancelled => bail!("Droid order cancelled"),
                OrderRunState::Interrupted { reason } | OrderRunState::Failed { reason } => {
                    bail!("{reason}")
                }
            }
        }
        server.shutdown().await?;
        registry
            .last_heartbeat(&id)
            .and_then(|h| h.session_id)
            .context("missing Droid session")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acan_intent::PathCoverage;

    #[test]
    fn selection_is_not_write_authority() -> Result<()> {
        let a: RepoPath = "a/src/lib.rs".parse()?;
        let b: RepoPath = "b/src/lib.rs".parse()?;
        let map = Map {
            base: "base".parse()?,
            branch: "main".into(),
            crates: BTreeMap::from([
                ("a".into(), BTreeSet::from([a.clone()])),
                ("b".into(), BTreeSet::from([b.clone()])),
            ]),
            checks: FrozenCheckSet::freeze(vec![], CheckPolicy::default())?,
        };
        let mut approval = Approval {
            base: map.base.clone(),
            branch: map.branch.clone(),
            check_hash: map.checks.sha256.clone(),
            intent: "Fix the fare".into(),
            crates: vec!["a".into(), "b".into()],
            paths: vec![a.clone()],
        };
        let rules = RepoRules::default();
        let scope = approval.validate(&map).expect("valid approval");
        assert_eq!(scope.coverage(&a, &rules), PathCoverage::Covered);
        assert_eq!(scope.coverage(&b, &rules), PathCoverage::Outside);
        approval.crates.remove(0);
        assert!(approval.validate(&map).is_err());
        approval.paths.clear();
        assert!(approval.validate(&map).is_err());
        approval.paths.push(b);
        approval.check_hash.clear();
        assert!(matches!(
            approval.validate(&map),
            Err(ApiError::Conflict(_))
        ));
        approval.check_hash = map.checks.sha256.clone();
        approval.base = "other".parse()?;
        assert!(matches!(
            approval.validate(&map),
            Err(ApiError::Conflict(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn restart_never_replays_approved_jobs_or_promotes_audit_to_success() -> Result<()> {
        let root = tempfile::tempdir()?;
        let store = crate::EventStore::open(&root.path().join("world.db")).await?;
        sqlx::query("INSERT INTO factory_orders(approval,phase) VALUES ('{}','approved'),('{}','running'),('{}','checking'),('{}','landed')")
            .execute(&store.pool).await?;
        interrupt_unfinished(&store).await?;
        let phases: Vec<String> =
            sqlx::query_scalar("SELECT phase FROM factory_orders ORDER BY id")
                .fetch_all(&store.pool)
                .await?;
        assert_eq!(
            phases,
            ["interrupted", "interrupted", "interrupted", "landed"]
        );
        Ok(())
    }
}
