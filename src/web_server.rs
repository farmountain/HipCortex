#[cfg(feature = "web-server")]
use crate::archive_store::ArchiveStore;
use crate::workspace::{WorkspaceId, WorkspaceRegistry};
#[cfg(feature = "web-server")]
use crate::aureus_bridge::AureusBridge;
#[cfg(feature = "web-server")]
use crate::coherence::CoherenceChecker;
#[cfg(feature = "web-server")]
use crate::consolidation::{compute_pressure, consolidate, ConsolidationConfig};
#[cfg(feature = "web-server")]
use crate::memory_record::{MemoryRecord, MemoryType};
#[cfg(feature = "web-server")]
use crate::memory_store::MemoryStore;
#[cfg(feature = "web-server")]
use crate::openapi_spec::spec_with_route_table;
#[cfg(feature = "web-server")]
use crate::persistence::MemoryBackend;
#[cfg(feature = "web-server")]
use crate::self_model::calibration::CalibrationTracker;
#[cfg(feature = "web-server")]
use crate::self_model::SelfModel;
#[cfg(feature = "web-server")]
use crate::symbolic_store::{InMemoryGraph, SymbolicStore};
#[cfg(feature = "web-server")]
use crate::tx_log::TxLog;
#[cfg(feature = "web-server")]
use crate::world_model_enhanced::WorldModelEnhanced;
#[cfg(feature = "web-server")]
use axum::extract::{Path, Query};
#[cfg(feature = "web-server")]
use axum::http::{HeaderMap, Method, Request};
#[cfg(feature = "web-server")]
use axum::middleware::{self, Next};
#[cfg(feature = "web-server")]
use axum::response::{Html, Response};
#[cfg(feature = "web-server")]
use axum::{
    http::StatusCode,
    routing::{delete, get, patch, post},
    Json, Router,
};
#[cfg(feature = "web-server")]
use serde::{Deserialize, Serialize};
#[cfg(feature = "web-server")]
use std::collections::HashMap;
#[cfg(feature = "web-server")]
use std::net::SocketAddr;
#[cfg(feature = "web-server")]
use std::sync::RwLock;
#[cfg(feature = "web-server")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct ForgetActorResponse {
    success: bool,
    actor: String,
    records_deleted: usize,
    symbolic_nodes_deleted: usize,
    error: Option<String>,
    /// Every record id erased by this call. `records_deleted` alone made the
    /// erasure unverifiable: the ids were counted and then discarded, so a
    /// success response was the only trace of what had been destroyed.
    /// `#[serde(default)]` keeps older clients parseable.
    #[serde(default)]
    deleted_ids: Vec<String>,
}

#[cfg(feature = "web-server")]
#[derive(Deserialize)]
struct ActorMergeRequest {
    source: String,
    target: String,
}

#[cfg(feature = "web-server")]
#[derive(Serialize)]
struct ActorMergeResponse {
    ok: bool,
    source: String,
    target: String,
    moved: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct CoherenceStatusResponse {
    coherence_score: f64,
    total_checks: u64,
    inconsistencies_found: u64,
    auto_resolutions_succeeded: u64,
    auto_resolutions_failed: u64,
    invariants_validated: u64,
    invariants_violated: u64,
    healthy: bool,
}

/// API tier definitions — limits enforced per billing period
#[cfg(feature = "web-server")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiTier {
    Free, // 10K records/month, no SLA
    Pro,  // 1M records/month, email support
    Team, // unlimited, priority support + GDPR endpoints unlocked
}

#[cfg(feature = "web-server")]
impl ApiTier {
    fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "pro" => ApiTier::Pro,
            "team" => ApiTier::Team,
            _ => ApiTier::Free,
        }
    }
    fn as_str(&self) -> &'static str {
        match self {
            ApiTier::Free => "free",
            ApiTier::Pro => "pro",
            ApiTier::Team => "team",
        }
    }
}

/// Parsed from HIPCORTEX_API_KEYS env var: "key1:free,key2:pro,key3:team"
#[cfg(feature = "web-server")]
fn default_priority_str() -> String {
    "normal".to_string()
}

#[cfg(feature = "web-server")]
fn load_api_keys() -> HashMap<String, ApiTier> {
    std::env::var("HIPCORTEX_API_KEYS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|entry| {
            let mut parts = entry.trim().splitn(2, ':');
            let key = parts.next()?.to_string();
            let tier = parts.next().unwrap_or("free");
            if key.is_empty() {
                None
            } else {
                Some((key, ApiTier::from_str(tier)))
            }
        })
        .collect()
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct TierResponse {
    tier: String,
    limits: TierLimits,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct TierLimits {
    records_per_month: Option<u64>, // None = unlimited
    gdpr_endpoints: bool,
    coherence_endpoints: bool,
    support: String,
}

/// Central server state bundling all stores and intelligence components.
/// Each handler closure Arc-clones only the fields it needs.
#[cfg(feature = "web-server")]
pub struct AppState<B: MemoryBackend + Send + Sync + 'static> {
    pub memory_store: Arc<Mutex<MemoryStore<B>>>,
    pub symbolic_store: Arc<Mutex<SymbolicStore<InMemoryGraph>>>,
    /// Dirichlet-Multinomial transitions + Kalman entity tracking + causal DAG
    pub world_model: Arc<RwLock<WorldModelEnhanced>>,
    /// Bayesian reflexion bridge — &mut self in reflexion_loop, so Mutex
    pub aureus: Arc<Mutex<AureusBridge>>,
    /// Self-awareness: capability registry, resource monitor, health, decision engine
    pub self_model: Arc<SelfModel>,
    /// Cross-module consistency checker — persistent, not recreated per request
    pub coherence: Arc<CoherenceChecker>,
    /// Memory-to-memory relational graph. Nodes use "mem-{uuid}" as symbolic_id.
    pub topo_graph: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    pub archive_store: Arc<Mutex<ArchiveStore>>,
    pub tx_log: Option<Arc<TxLog>>,
    pub calibration: Arc<CalibrationTracker>,
    pub cognitive: Arc<crate::cognitive_state::CognitiveHandle<B>>,
    pub forks: Arc<Mutex<std::collections::HashMap<uuid::Uuid, Arc<Mutex<crate::simulation_fork::SimulationFork<B>>>>>>,
    pub twins: Arc<Mutex<std::collections::HashMap<uuid::Uuid, Arc<Mutex<crate::digital_twin::DigitalTwin<B>>>>>>,
    pub daemon: Arc<Mutex<crate::substrate_daemon::SubstrateDaemon>>,
    pub workspace_registry: Arc<Mutex<WorkspaceRegistry>>,
    /// Resolved once at server start from `HIPCORTEX_PASSIVE_CAPTURE` env var.
    pub passive_capture_enabled: bool,
    /// Path to worldmodel.json — set by production server, None in tests.
    pub wm_path: Option<Arc<String>>,
}

/// Manual Clone: all fields are Arc<…> so clone is a ref-count bump regardless of B.
#[cfg(feature = "web-server")]
impl<B: MemoryBackend + Send + Sync + 'static> Clone for AppState<B> {
    fn clone(&self) -> Self {
        Self {
            memory_store: self.memory_store.clone(),
            symbolic_store: self.symbolic_store.clone(),
            world_model: self.world_model.clone(),
            aureus: self.aureus.clone(),
            self_model: self.self_model.clone(),
            coherence: self.coherence.clone(),
            topo_graph: self.topo_graph.clone(),
            archive_store: self.archive_store.clone(),
            tx_log: self.tx_log.clone(),
            calibration: self.calibration.clone(),
            cognitive: self.cognitive.clone(),
            forks: self.forks.clone(),
            twins: self.twins.clone(),
            daemon: self.daemon.clone(),
            workspace_registry: self.workspace_registry.clone(),
            passive_capture_enabled: self.passive_capture_enabled,
            wm_path: self.wm_path.clone(),
        }
    }
}

/// POST /memory/search — semantic + keyword search request
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct SearchMemoryRequest {
    /// Free-text query (used for keyword matching, and as label when no embedding)
    pub query: String,
    /// Optional embedding vector for cosine similarity search
    pub embedding: Option<Vec<f64>>,
    /// Max results (default 10)
    pub limit: Option<usize>,
    /// If provided, auto-generate query embedding before search.
    /// Format: "ollama/<model>" e.g. "ollama/nomic-embed-text"
    /// or "openai/<model>" e.g. "openai/text-embedding-3-small"
    pub embedding_model: Option<String>,
    /// If set, truncate results so total target text fits within max_tokens.
    /// Rough estimate: 1 token ≈ 4 chars. Default: no limit.
    pub max_tokens: Option<usize>,
    /// If true, include quarantined records in results. Default false.
    #[serde(default)]
    pub include_quarantined: Option<bool>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct SearchFlatParams {
    query: Option<String>,
    actor: Option<String>,
    limit: Option<usize>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct SearchFlatResponse {
    memories: Vec<String>,
    total: usize,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct SearchMemoryResponse {
    results: Vec<SearchResult>,
    total: usize,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct SearchResult {
    score: f64,
    record: MemoryRecordResponse,
}

/// POST /memory/bulk — add multiple records in one HTTP request
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct BulkAddRequest {
    records: Vec<AddMemoryRequest>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct BulkAddResponse {
    success: bool,
    inserted: usize,
    failed: usize,
    record_ids: Vec<String>,
    errors: Vec<crate::memory_store::BulkAddError>,
}

/// PATCH /memory/update/:id — partial in-place update of a memory record
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct UpdateMemoryRequest {
    target: Option<String>,
    action: Option<String>,
    confidence: Option<f32>,
    source: Option<String>,
    metadata: Option<serde_json::Value>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct UpdateMemoryResponse {
    success: bool,
    record_id: String,
    version: u32,
    error: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct LatestMemoryParams {
    actor: Option<String>,
    action: Option<String>,
    limit: Option<usize>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct CreateNodeRequest {
    label: String,
    properties: Option<std::collections::HashMap<String, String>>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct CreateEdgeRequest {
    from_id: String,
    to_id: String,
    relation: String,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct GraphWriteResponse {
    success: bool,
    id: Option<String>,
    error: Option<String>,
}

/// POST /memory/link — create a directed relational edge between two MemoryRecords.
/// relation: "supports" | "caused_by" | "follows" | "contradicts"
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct MemoryLinkRequest {
    #[serde(alias = "source_id")]
    pub from_id: String, // MemoryRecord UUID
    #[serde(alias = "target_id")]
    pub to_id: String, // MemoryRecord UUID
    #[serde(default = "default_link_relation")]
    pub relation: String,
}

#[cfg(feature = "web-server")]
fn default_link_relation() -> String {
    "related".to_string()
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct MemoryNeighborsResponse {
    pub id: String,
    /// Outgoing edges ("this memory supports/caused/follows these")
    pub neighbors: Vec<String>,
    /// Incoming edges ("these memories support/caused/led to this one")
    pub incoming: Vec<String>,
    pub records: Vec<crate::memory_record::MemoryRecord>,
    pub total: usize,
}

/// GET /memory/search/related — find memories related to a seed by Personalized PageRank.
/// The seed must have been linked via POST /memory/link before it will appear in the graph.
/// Returns an empty `related` array (not 404) if the seed has no graph edges yet.
#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
pub struct MemoryRelatedParams {
    /// UUID of the seed MemoryRecord (bare UUID, no "mem-" prefix)
    pub seed_id: String,
    /// Max results (default 10, capped at 50)
    pub limit: Option<usize>,
}

#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
pub struct GraphSearchParams {
    pub q: Option<String>,
    pub limit: Option<usize>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct ConsolidateParams {
    /// REQUIRED. Only records whose `actor` matches are ever considered.
    /// There is deliberately no "all actors" mode: the previous optional form let
    /// an omitted `actor` delete records belonging to every other actor.
    pub actor: String,
    /// Jaccard similarity threshold over the record token set, in [0.0, 1.0]. Default 0.80.
    pub threshold: Option<f64>,
    /// Preview-only mode. Defaults to **true** (safe by default).
    pub dry_run: Option<bool>,
    /// Explicit acknowledgement required to mutate. Defaults to false.
    /// Deletion happens only when `dry_run=false` AND `confirm=true`.
    pub confirm: Option<bool>,
}

/// Optional JSON body for `POST /memory/consolidate`. Body values take precedence
/// over query values.
///
/// This exists because `ConsolidateParams` previously declared `dry_run` as a
/// query parameter while callers passed `{"dry_run": true}` in the body, where it
/// was silently discarded — which is how three intended dry runs destroyed live
/// records. Guarded by `tests/integration/consolidate_safety.rs`.
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize, Default)]
pub struct ConsolidateBody {
    pub actor: Option<String>,
    pub threshold: Option<f64>,
    pub dry_run: Option<bool>,
    pub confirm: Option<bool>,
}

/// POST /memory/ingest — zero-config smart memory ingest.
/// Automatically classifies record_type, priority, TTL, tags, actor, action
/// from plain text. No memory architecture knowledge required.
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct IngestRequest {
    /// Plain text to remember
    pub text: String,
    /// Optional actor override (auto-extracted from text if absent)
    pub actor: Option<String>,
    /// Optional session grouping
    pub session_id: Option<String>,
    /// Optional context hint: "meeting", "code", "chat", "sensor", "decision"
    pub context: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct IngestResponse {
    pub record_id: String,
    pub record_type: String,
    pub priority: String,
    pub tags: Vec<String>,
    pub ttl_seconds: Option<u64>,
    pub confidence: f32,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub working_memory: bool,
    pub warning: Option<serde_json::Value>,
}

/// POST /memory/embed — auto-generate embedding then store memory.
/// Calls Ollama (OLLAMA_URL env) or OpenAI (OPENAI_API_KEY env).
#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct EmbedAndAddRequest {
    actor: String,
    action: String,
    target: String,
    record_type: Option<String>,
    metadata: Option<serde_json::Value>,
    /// "ollama/<model>" e.g. "ollama/nomic-embed-text"
    /// or "openai/<model>" e.g. "openai/text-embedding-3-small"
    embedding_model: String,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct AddMemoryRequest {
    actor: String,
    action: String,
    target: String,
    record_type: Option<String>,
    metadata: Option<serde_json::Value>,
    ttl_seconds: Option<u64>,
    /// [0.0, 1.0] reliability signal, default 1.0
    confidence: Option<f32>,
    /// Who or what is writing this memory (e.g. "user-input", "claude-3-7")
    source: Option<String>,
    /// Per-record decay factor [0.0-2.0]. 1.0=normal, <1.0=slower, >1.0=faster. Default 1.0.
    decay_factor: Option<f32>,
    /// Per-record decay half-life in seconds. Overrides server default.
    decay_half_life_secs: Option<u64>,
    /// Tags for categorization and RAG filtering (e.g. ["bug", "decision"])
    #[serde(default)]
    tags: Vec<String>,
    /// Priority: "pinned"|"high"|"normal"|"low". Pinned bypass decay in search. Default "normal".
    #[serde(default = "default_priority_str")]
    priority: String,
    /// Adapter field: if set on a Temporal record, the request is rejected with a redirect
    /// to POST /intent/receipt (AcceptReceipt seam). Env observations must NOT use /memory/add.
    #[serde(default)]
    intent_id: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct AddMemoryResponse {
    success: bool,
    record_id: Option<String>,
    error: Option<String>,
    warning: Option<serde_json::Value>, // possible contradiction detected
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct QueryMemoryParams {
    actor: Option<String>,
    /// Comma-separated actor list — returns records for ANY listed actor.
    /// If set, the `actor` single-value param is ignored.
    actors: Option<String>,
    action: Option<String>,
    record_type: Option<String>,
    limit: Option<usize>,
    tags: Option<String>, // comma-separated tags filter e.g. "bug,architecture"
    priority: Option<String>, // filter by priority
    as_of: Option<String>, // ISO 8601 timestamp — return records with timestamp <= as_of
    /// If "true", include quarantined records. Default: exclude quarantine.
    include_quarantined: Option<String>,
    /// If "true", include records whose `expires_at` is in the past.
    /// Default: exclude expired (consistent with /memory/query and /memory/search).
    /// Use ?include_expired=true for full backup/migration exports.
    include_expired: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct QueryMemoryResponse {
    records: Vec<MemoryRecordResponse>,
    total: usize,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct MemoryRecordResponse {
    pub id: String,
    pub record_type: String,
    pub timestamp: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub metadata: serde_json::Value,
    pub integrity: Option<String>,
    /// Reliability signal [0.0, 1.0]. Use to filter low-confidence memories before injection.
    pub confidence: f32,
    /// Who or what wrote this memory (e.g. "user-input", "claude-3-7").
    pub source: Option<String>,
    /// "pinned" | "high" | "normal" | "low". Pinned bypasses decay.
    pub priority: String,
    /// Domain tags for RAG filtering (e.g. ["database", "auth"]).
    pub tags: Vec<String>,
    /// Update counter. 0 = original. Increments on PATCH /memory/update/:id.
    pub version: u32,
    /// "active" | "quarantine" | "archived".
    pub status: String,
    /// Unix timestamp when record expires. None = never expires.
    pub expires_at: Option<i64>,
}

#[cfg(feature = "web-server")]
pub async fn run(addr: SocketAddr) {
    let store = Arc::new(Mutex::new(SymbolicStore::new()));
    run_with_store(addr, store).await;
}

#[cfg(feature = "web-server")]
pub async fn run_with_memory<B: MemoryBackend + Send + Sync + 'static>(
    addr: SocketAddr,
    memory_store: Arc<Mutex<MemoryStore<B>>>,
) {
    let coherence = Arc::new(CoherenceChecker::new());
    let calibration = Arc::new(CalibrationTracker::new());
    let world_model = Arc::new(RwLock::new(WorldModelEnhanced::new()));
    let self_model = Arc::new(SelfModel::new());
    let cognitive = Arc::new(crate::cognitive_state::CognitiveHandle::new(
        Arc::clone(&memory_store),
        Arc::clone(&world_model),
        Arc::clone(&self_model),
        None,
        Arc::clone(&coherence),
        Arc::clone(&calibration),
        Arc::new(crate::cognitive_gc::CognitiveGC::new()),
    ));
    let state = AppState {
        memory_store,
        symbolic_store: Arc::new(Mutex::new(SymbolicStore::new())),
        world_model,
        aureus: Arc::new(Mutex::new(AureusBridge::new())),
        self_model,
        coherence,
        topo_graph: Arc::new(Mutex::new(crate::topological_memory::CausalTopoGraph::new())),
        archive_store: Arc::new(Mutex::new(ArchiveStore::new(
            std::env::temp_dir().join("hipcortex-archive.jsonl"),
        ))),
        tx_log: None,
        calibration,
        cognitive,
        forks: Arc::new(Mutex::new(std::collections::HashMap::new())),
        twins: Arc::new(Mutex::new(std::collections::HashMap::new())),
        daemon: Arc::new(Mutex::new(crate::substrate_daemon::SubstrateDaemon::new())),
        workspace_registry: Arc::new(Mutex::new(WorkspaceRegistry::new())),
        passive_capture_enabled: crate::passive_capture::passive_capture_enabled(),
        wm_path: None,
    };
    run_with_state(addr, state).await;
}

/// Builds the full Axum Router with all routes wired. Does not spawn background
/// tasks or bind a socket — suitable for integration testing via axum_test::TestServer.
#[cfg(feature = "web-server")]
pub fn build_app<B: MemoryBackend + Send + Sync + 'static>(
    state: AppState<B>,
) -> axum::Router {
    // ── Unpack state into locals so closures can capture by value ─────────
    let passive_capture_on = state.passive_capture_enabled;
    let symbolic_store = state.symbolic_store.clone();
    let memory_store = state.memory_store.clone();
    let world_model = state.world_model.clone();
    let aureus = state.aureus.clone();
    let self_model_arc = state.self_model.clone();
    let coherence_arc = state.coherence.clone();
    let topo_arc = state.topo_graph.clone();
    let archive_store = state.archive_store.clone();
    let tx_log_arc = state.tx_log.clone();
    let calibration = state.calibration.clone();
    let cognitive = state.cognitive.clone();
    let forks = state.forks.clone();
    let twins = state.twins.clone();
    let daemon = state.daemon.clone();
    let workspace_registry = state.workspace_registry.clone();
    let wm_path = state.wm_path.clone();

    // ── Symbolic store routes ─────────────────────────────────────────────
    let graph_route = {
        let store = symbolic_store.clone();
        get(move || async move {
            let store = store.lock().unwrap();
            let graph = store.export_graph();
            Json(graph)
        })
    };
    let node_route = {
        let store = symbolic_store.clone();
        get(move |Path(id): Path<String>| async move {
            let node = {
                let store = store.lock().unwrap();
                uuid::Uuid::parse_str(&id)
                    .ok()
                    .and_then(|u| store.get_node(u))
            };
            Json(node)
        })
    };

    // ── Memory store routes ───────────────────────────────────────────────
    let add_memory_route = {
        let store = memory_store.clone();
        let wm = world_model.clone();
        let arc = archive_store.clone();
        let sym = symbolic_store.clone();
        let txl = tx_log_arc.clone();
        let cal = calibration.clone();
        post(move |Json(req): Json<AddMemoryRequest>| async move {
            handle_add_memory(store, wm, arc, sym, txl, cal, req).await
        })
    };

    let bulk_add_route = {
        let store = memory_store.clone();
        post(move |Json(req): Json<BulkAddRequest>| async move {
            handle_bulk_add(store, Json(req)).await
        })
    };

    let query_memory_route = {
        let store = memory_store.clone();
        get(move |Query(params): Query<QueryMemoryParams>| async move {
            handle_query_memory(store, params).await
        })
    };

    // Semantic / keyword search: POST /memory/search
    let search_route = {
        let store = memory_store.clone();
        post(move |Json(req): Json<SearchMemoryRequest>| async move {
            handle_search_memory(store, Json(req)).await
        })
    };

    // Actor merge: POST /v1/actor/merge
    let actor_merge_route = {
        let ms = memory_store.clone();
        post(move |Json(req): Json<ActorMergeRequest>| async move {
            handle_actor_merge(ms, Json(req)).await
        })
    };

    // GDPR forget: DELETE /memory/forget/:actor
    let forget_route = {
        let ms = memory_store.clone();
        let ss = symbolic_store.clone();
        delete(
            move |Path(actor): Path<String>| async move { handle_forget_actor(ms, ss, actor).await },
        )
    };

    // Embed and add: POST /memory/embed
    let embed_add_route = {
        let store = memory_store.clone();
        post(move |Json(req): Json<EmbedAndAddRequest>| async move {
            handle_embed_and_add(store, Json(req)).await
        })
    };

    // Coherence status: GET /coherence/status
    let coherence_route = {
        let c = coherence_arc.clone();
        get(move || {
            let cc = c.clone();
            async move { handle_coherence_status(cc).await }
        })
    };

    // Live stats: GET /stats
    let stats_route = {
        let store = memory_store.clone();
        get(move || handle_stats(store))
    };

    // Data export: GET /memory/export?actor=optional
    let export_route = {
        let store = memory_store.clone();
        get(move |Query(params): Query<QueryMemoryParams>| async move {
            handle_export_memory(store, Query(params)).await
        })
    };

    // Flat search: GET /memory/search-flat?query=&actor=&limit=
    let search_flat_route = {
        let store = memory_store.clone();
        get(move |Query(params): Query<SearchFlatParams>| async move {
            handle_search_flat(store, Query(params)).await
        })
    };

    // PATCH /memory/update/:id — versioned in-place update
    let update_route = {
        let store = memory_store.clone();
        patch(
            move |Path(id): Path<String>, Json(req): Json<UpdateMemoryRequest>| async move {
                handle_update_memory(store, id, Json(req)).await
            },
        )
    };

    // GET /memory/latest — most recent unique fact per (actor, action)
    let latest_route = {
        let store = memory_store.clone();
        get(move |Query(params): Query<LatestMemoryParams>| async move {
            handle_latest_memory(store, Query(params)).await
        })
    };

    let audit_verify_route = {
        let store = memory_store.clone();
        get(move || {
            let s = store.clone();
            async move { handle_audit_verify(s).await }
        })
    };
    let audit_export_route = {
        let store = memory_store.clone();
        get(move || {
            let s = store.clone();
            async move { handle_audit_export(s).await }
        })
    };

    let create_node_route = {
        let ss = symbolic_store.clone();
        post(move |Json(req): Json<CreateNodeRequest>| async move {
            handle_create_node(ss, Json(req)).await
        })
    };
    let create_edge_route = {
        let ss = symbolic_store.clone();
        post(move |Json(req): Json<CreateEdgeRequest>| async move {
            handle_create_edge(ss, Json(req)).await
        })
    };
    let delete_node_route = {
        let ss = symbolic_store.clone();
        delete(move |Path(id): Path<String>| async move { handle_delete_node(ss, id).await })
    };
    let graph_search_route = {
        let ss = symbolic_store.clone();
        get(move |Query(params): Query<GraphSearchParams>| async move {
            handle_graph_search(ss, Query(params)).await
        })
    };
    let consolidate_route = {
        let store = memory_store.clone();
        let arc = archive_store.clone();
        post(
            move |Query(params): Query<ConsolidateParams>,
                  body: Option<Json<ConsolidateBody>>| async move {
                handle_consolidate(store, arc, Query(params), body).await
            },
        )
    };

    let memory_link_route: axum::routing::MethodRouter = {
        let ms = memory_store.clone();
        let tg = topo_arc.clone();
        post(move |Json(req): Json<MemoryLinkRequest>| {
            let ms2 = ms.clone();
            let tg2 = tg.clone();
            async move { handle_memory_link(ms2, tg2, req).await }
        })
    };
    let memory_neighbors_route: axum::routing::MethodRouter = {
        let tg = topo_arc.clone();
        let ms = memory_store.clone();
        get(move |Path(id): Path<String>| async move { handle_memory_neighbors(tg, ms, id).await })
    };

    let memory_search_related_route: axum::routing::MethodRouter = {
        let tg = topo_arc.clone();
        let ms = memory_store.clone();
        get(move |Query(p): Query<MemoryRelatedParams>| async move {
            handle_memory_search_related(tg, ms, Query(p)).await
        })
    };

    let ingest_route = {
        let store = memory_store.clone();
        let wm = world_model.clone();
        post(move |Json(req): Json<IngestRequest>| async move {
            handle_ingest(store, wm, Json(req)).await
        })
    };

    let quarantine_route = {
        let store = memory_store.clone();
        post(move |Path(id): Path<String>| {
            let s = store.clone();
            async move { handle_quarantine_memory(s, id).await }
        })
    };
    let restore_route = {
        let store = memory_store.clone();
        post(move |Path(id): Path<String>| {
            let s = store.clone();
            async move { handle_restore_memory(s, id).await }
        })
    };
    let corroborate_route = {
        let store = memory_store.clone();
        post(move |Path(id): Path<String>| {
            let s = store.clone();
            async move { handle_corroborate(s, id).await }
        })
    };
    let contradict_route = {
        let store = memory_store.clone();
        post(move |Path(id): Path<String>| {
            let s = store.clone();
            async move { handle_contradict(s, id).await }
        })
    };
    let context_route = {
        let store = memory_store.clone();
        post(move |Json(req): Json<ContextRequest>| async move {
            handle_memory_context(store, Json(req)).await
        })
    };

    // Unified live beliefs (symbolic + hyp + world + coherence/self) — surgical per agent-substrate-autonomy
    let live_beliefs_route = {
        let ms = memory_store.clone();
        let ss = symbolic_store.clone();
        let wm = world_model.clone();
        let au = aureus.clone();
        let sm = self_model_arc.clone();
        let cc = coherence_arc.clone();
        get(move |Query(p): Query<LiveBeliefsParams>| async move {
            handle_memory_live_beliefs(ms, ss, wm, au, sm, cc, Query(p)).await
        })
    };

    let delete_memory_route = {
        let ms = memory_store.clone();
        delete(
            move |Path(id): Path<String>| async move { handle_delete_memory(ms, Path(id)).await },
        )
    };

    let metrics_route = {
        let store = memory_store.clone();
        get(move || {
            let s = store.clone();
            async move { handle_prometheus_metrics(s).await }
        })
    };

    // ── Intelligence routes (filled in Tasks 5-8) ────────────────────────
    let wm_states_route = {
        let wm = world_model.clone();
        get(move || {
            let w = wm.clone();
            async move { handle_wm_states(w).await }
        })
    };
    let wm_transitions_route = {
        let wm = world_model.clone();
        get(move |Query(p): Query<WmTransitionsParams>| async move {
            handle_wm_transitions(wm, Query(p)).await
        })
    };
    let wm_uncertainty_route = {
        let wm = world_model.clone();
        get(move || {
            let w = wm.clone();
            async move { handle_wm_uncertainty(w).await }
        })
    };
    let wm_observe_route = {
        let wm = world_model.clone();
        post(move |Json(req): Json<serde_json::Value>| async move {
            handle_wm_observe(wm, Json(req)).await
        })
    };
    let wm_predict_route = {
        let wm = world_model.clone();
        let wm2 = world_model.clone();
        get(move |Query(p): Query<WmPredictParams>| async move {
            handle_wm_predict(wm, Query(p)).await
        })
        .post(move |Json(p): Json<WmPredictParams>| async move {
            handle_wm_predict_post(wm2, Json(p)).await
        })
    };
    let wm_entities_route = {
        let wm = world_model.clone();
        get(move || {
            let w = wm.clone();
            async move { handle_wm_entities(w).await }
        })
    };
    let wm_entity_route = {
        let wm = world_model.clone();
        post(move |Json(req): Json<serde_json::Value>| async move {
            handle_wm_register_entity(wm, Json(req)).await
        })
    };
    let wm_causal_route = {
        let wm = world_model.clone();
        get(move || {
            let w = wm.clone();
            async move { handle_wm_causal(w).await }
        })
    };
    let wm_intervention_route = {
        let wm = world_model.clone();
        post(move |Json(req): Json<serde_json::Value>| async move {
            handle_wm_causal_intervention(wm, Json(req)).await
        })
    };
    let wm_counterfactual_route = {
        let wm = world_model.clone();
        post(move |Json(req): Json<serde_json::Value>| async move {
            handle_wm_causal_counterfactual(wm, Json(req)).await
        })
    };
    let memory_reflect_route = {
        let ms = memory_store.clone();
        let au = aureus.clone();
        post(move |Json(req): Json<serde_json::Value>| async move {
            handle_memory_reflect(ms, au, Json(req)).await
        })
    };
    let memory_hypotheses_route = {
        let au = aureus.clone();
        get(move || {
            let a = au.clone();
            async move { handle_memory_hypotheses(a).await }
        })
    };
    let self_health_route = {
        let sm = self_model_arc.clone();
        let cal = calibration.clone();
        get(move || {
            let s = sm.clone();
            let c = cal.clone();
            async move { handle_self_health(s, c).await }
        })
    };
    let app = Router::new()
        .route("/", get(|| async { axum::response::Redirect::permanent("/pricing") }))
        .route("/health", get(|| async {
    axum::Json(serde_json::json!({
        "service": "hipcortex",
        "version": env!("CARGO_PKG_VERSION"),
        "status": "ok"
    }))
}))
        .route("/graph", graph_route)
        .route("/node/:id", node_route)
        .route("/memory/add", add_memory_route)
        .route("/memory/bulk", bulk_add_route)
        .route("/memory/embed", embed_add_route)
        .route("/memory/query", query_memory_route)
        .route("/memory/search", search_route)
        .route("/memory/export", export_route)
        .route("/memory/forget/:actor", forget_route)
        .route("/v1/actor/merge", actor_merge_route)
        .route("/memory/search-flat", search_flat_route)
        .route("/memory/update/:id", update_route)
        .route("/memory/latest", latest_route)
        .route("/audit/verify", audit_verify_route)
        .route("/audit/export", audit_export_route)
        .route("/coherence/status", coherence_route)
        .route("/coherence/inconsistencies", {
            let c = coherence_arc.clone();
            get(move || { let cc = c.clone(); async move { handle_coherence_inconsistencies(cc).await } })
        })
        .route("/worldmodel/status", {
            let wm = world_model.clone();
            get(move || { let w = wm.clone(); async move { handle_worldmodel_status(w).await } })
        })
        .route("/webhooks", get(handle_list_webhooks).post(handle_register_webhook))
        .route("/webhooks/:id", delete(handle_delete_webhook))
        .route("/graph/node", create_node_route)
        .route("/graph/edge", create_edge_route)
        .route("/graph/node/:id", delete_node_route)
        .route("/graph/search", graph_search_route)
        .route("/memory/consolidate", consolidate_route)
        .route("/memory/link",            memory_link_route)
        .route("/memory/neighbors/:id",   memory_neighbors_route)
        .route("/memory/search/related",  memory_search_related_route)
        // Topological substrate APIs (search / contradiction / deconstructor)
        .route("/topo/ppr", {
            let tg = topo_arc.clone();
            get(move |Query(p): Query<TopoPprParams>| async move {
                handle_topo_ppr(tg, Query(p)).await
            })
        })
        .route("/topo/check-edge", {
            let tg = topo_arc.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                handle_topo_check_edge(tg, Json(req)).await
            })
        })
        .route("/topo/deconstruct", {
            post(move |Json(req): Json<serde_json::Value>| async move {
                handle_topo_deconstruct(Json(req)).await
            })
        })
        .route("/topo/apply-hyp", {
            let tg = topo_arc.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                handle_topo_apply_hyp(tg, Json(req)).await
            })
        })
        .route("/memory/ingest", ingest_route)
        .route("/memory/quarantine/:id", quarantine_route)
        .route("/memory/restore/:id", restore_route)
        .route("/memory/corroborate/:id", corroborate_route)
        .route("/memory/contradict/:id", contradict_route)
        .route("/memory/context", context_route)
        .route("/memory/live_beliefs", live_beliefs_route)
        .route("/agent/recommend-tools",  {
            let wm_rt = world_model.clone();
            post(move |body: axum::Json<serde_json::Value>| {
                let w = wm_rt.clone();
                async move { handle_agent_recommend_tools(body, w).await }
            })
        })
        .route("/agent/clarify-goal",     post(handle_agent_clarify_goal))
        .route("/agent/plan-validation",  post(handle_agent_plan_validation))
        .route("/agent/check-progress",   post(handle_agent_check_progress))
        .route("/agent/should-exit",      post(handle_agent_should_exit))
        .route("/memory/:id",             delete_memory_route)
        .route("/metrics", metrics_route)
        .route("/stats", stats_route)
        .route("/tier", get(handle_tier))
        .route("/pricing", get(handle_pricing))
        .route("/substrate/scorecard", {
            let ms = memory_store.clone();
            get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
                let ms = ms.clone();
                async move {
                    let actor = params.get("actor").cloned().unwrap_or_else(|| "default".to_string());
                    let live = ms.lock().ok().map(|store| {
                        let report = crate::cognitive_report::build_report(&*store, &actor, 0.8);
                        let api_mutations_captured = store
                            .all_by_type(crate::memory_record::MemoryType::Temporal)
                            .iter()
                            .filter(|r| r.actor == actor && r.source.as_deref() == Some("server-passive-capture"))
                            .count();
                        let env_receipts = store
                            .all_by_type(crate::memory_record::MemoryType::Temporal)
                            .iter()
                            .filter(|r| r.actor == actor && r.action.contains("receipt"))
                            .count();
                        serde_json::json!({
                            "actor": actor,
                            "uncertain_count": report.open_uncertainties.uncertain_beliefs.len(),
                            "invalidated_count": report.open_uncertainties.invalidated_count,
                            "recommended_op": report.next_recommendation.recommended_op,
                            "goal_target": report.next_recommendation.goal_target,
                            "api_mutations_captured": api_mutations_captured,
                            "env_receipts": env_receipts,
                        })
                    });
                    axum::Json(serde_json::json!({
                        "version": env!("CARGO_PKG_VERSION"),
                        "live": live,
                        "scorecard": {
                            "restart_survivability":    { "pass": true, "ref": "tests/integration/restart_survivability_sit.rs" },
                            "hallucination_prevention": { "pass": true, "ref": "src/belief_executive.rs::retract" },
                            "action_gating":            { "pass": true, "ref": "src/substrate_daemon.rs::subscribe_with_config (G7c)" },
                            "world_model_learning":     { "pass": true, "ref": "src/wm_updater.rs::update_from_receipt" },
                            "causal_credit_assignment": { "pass": true, "ref": "src/cognitive_state.rs::accept_receipt_impl (G7b)" },
                            "temporal_decay":           { "pass": true, "ref": "tests/integration/soak_sit.rs::ac_s1" },
                            "epistemic_uncertainty":    { "pass": true, "ref": "src/grounding_gate.rs" },
                            "multi_actor":              { "pass": true, "ref": "src/substrate_daemon.rs::subscribe" },
                            "audit_trail":              { "pass": true, "ref": "src/memory_store.rs (Merkle audit.log)" },
                            "zero_external_deps":       { "pass": true, "ref": "cargo build --no-default-features --features petgraph_backend" }
                        },
                        "docs": "docs/substrate_scorecard.md"
                    }))
                }
            })
        })
        .route("/substrate/budget", {
            let ms = memory_store.clone();
            get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
                let ms = ms.clone();
                async move {
                    use crate::memory_record::MemoryType;
                    let actor = params.get("actor").cloned().unwrap_or_else(|| "default".to_string());
                    let history = ms.lock().ok().map(|store| {
                        store.all_by_type(MemoryType::Reflexion)
                            .into_iter()
                            .filter(|r| r.action == "consolidation_ratio" && r.actor == actor)
                            .map(|r| serde_json::json!({
                                "recorded_at": r.timestamp,
                                "pre_tokens":  r.metadata.get("pre_tokens"),
                                "post_tokens": r.metadata.get("post_tokens"),
                                "ratio":       r.metadata.get("ratio"),
                                "savings":     r.metadata.get("savings"),
                            }))
                            .collect::<Vec<_>>()
                    }).unwrap_or_default();
                    axum::Json(serde_json::json!({
                        "actor": actor,
                        "consolidation_history": history,
                        "note": "session budget (substrate_tokens/turns) via MCP get_budget tool",
                        "version": env!("CARGO_PKG_VERSION"),
                    }))
                }
            })
        })
        .route("/openapi.json", get(handle_openapi))
        .route("/ns", get(handle_list_namespaces))
        .route("/regulatory/hold", get(handle_list_regulatory_holds).post(handle_set_regulatory_hold))
        .route("/regulatory/hold/:actor", delete(handle_release_regulatory_hold))
        // ── Intelligence endpoints (Tasks 5-8) ───────────────────────────
        .route("/worldmodel/states",       wm_states_route)
        .route("/worldmodel/transitions",  wm_transitions_route)
        .route("/worldmodel/uncertainty",  wm_uncertainty_route)
        .route("/worldmodel/observe",   wm_observe_route)
        .route("/worldmodel/predict",   wm_predict_route)
        .route("/worldmodel/rollout", post({
            let wm = world_model.clone();
            move |Json(req): Json<WmRolloutRequest>| async move {
                handle_wm_rollout(wm, Json(req)).await
            }
        }))
        .route("/worldmodel/entities",  wm_entities_route)
        .route("/worldmodel/entity",    wm_entity_route)
        // ── 12.6: GET /predict/entity/:id — predict entity state N steps ahead ──
        .route("/predict/entity/:id", {
            let wm = world_model.clone();
            get(move |Path(id): Path<String>, Query(params): Query<PredictEntityParams>| async move {
                handle_predict_entity(wm, Path(id), Query(params)).await
            })
        })
        .route("/worldmodel/causal",         wm_causal_route)
        .route("/worldmodel/causal/edge", {
            let wm = world_model.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                handle_wm_causal_add_edge(wm, Json(req)).await
            })
        })
        .route("/worldmodel/causal/intervention",   wm_intervention_route)
        .route("/worldmodel/causal/counterfactual", wm_counterfactual_route)
        .route("/v1/cognitive/snapshot", {
            let cog = cognitive.clone();
            axum::routing::get(move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| {
                let cog = cog.clone();
                async move {
                    let actor = params.get("actor").cloned().unwrap_or_default();
                    match cog.snapshot(&actor) {
                        Ok(snap) => (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(snap).unwrap_or_default())),
                        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                    }
                }
            })
        })
        .route("/memory/reflect",       memory_reflect_route)
        .route("/memory/hypotheses",    memory_hypotheses_route)
        .route("/memory/hypotheses/reset", {
            let au = aureus.clone();
            post(move || { let a = au.clone(); async move {
                match a.lock() {
                    Ok(mut b) => { b.reset_hypotheses(); axum::Json(serde_json::json!({"success": true})) },
                    Err(e)    => axum::Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
                }
            }})
        })
        .route("/self/health",          self_health_route)
        .route("/self/capabilities", {
            let sm_get  = self_model_arc.clone();
            let sm_post = self_model_arc.clone();
            get(move || { let s = sm_get.clone(); async move { handle_self_capabilities(s).await } })
            .post(move |Json(req): Json<serde_json::Value>| async move {
                handle_self_register_capability(sm_post, Json(req)).await
            })
        })
        .route("/self/can-execute", {
            let sm = self_model_arc.clone();
            get(move |Query(p): Query<SelfCanExecuteParams>| async move {
                handle_self_can_execute(sm, Query(p)).await
            })
        })
        // ── 12.8: POST /decide/batch — batch can_execute ─────────────────────
        .route("/decide/batch", {
            let sm = self_model_arc.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                handle_decide_batch(sm, Json(req)).await
            })
        })
        // ── 12.9: POST /coherence/check — full consistency check ───────────────
        .route("/coherence/check", {
            let cc = coherence_arc.clone();
            post(move || { let c = cc.clone(); async move { handle_coherence_check(c).await } })
        })
        // ── 12.11: POST /coherence/resolve/:id — resolve inconsistency ───────
        .route("/coherence/resolve/:id", {
            let cc = coherence_arc.clone();
            post(move |Path(id): Path<String>, Json(req): Json<serde_json::Value>| async move {
                handle_coherence_resolve(cc, Path(id), Json(req)).await
            })
        })
        // ── 12.12: GET /health/summary — aggregated health ───────────────────
        .route("/health/summary", {
            let sm = self_model_arc.clone();
            let wm = world_model.clone();
            let cc = coherence_arc.clone();
            get(move || {
                let s = sm.clone(); let w = wm.clone(); let c = cc.clone();
                async move { handle_health_summary(s, w, c).await }
            })
        })
        // ── v0.7.0: /v1/* routes ─────────────────────────────────────────────
        .route("/v1/state/diff", {
            let store = memory_store.clone();
            let txl = tx_log_arc.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let from_tx = req.get("from_tx").and_then(|v| v.as_u64()).unwrap_or(0);
                let to_tx = req.get("to_tx").and_then(|v| v.as_u64()).unwrap_or(0);
                match &txl {
                    None => Json(serde_json::json!({"from_tx": from_tx, "to_tx": to_tx, "error": "tx_log not configured"})),
                    Some(log) => {
                        let ms = store.lock().unwrap();
                        match crate::state_diff::compute_tx_diff(log, from_tx, to_tx, &*ms) {
                            Ok(diff) => Json(
                                serde_json::to_value(diff)
                                    .unwrap_or(serde_json::json!({"from_tx": from_tx, "to_tx": to_tx, "error": "serialization failed"})),
                            ),
                            Err(e) => Json(serde_json::json!({"from_tx": from_tx, "to_tx": to_tx, "error": e})),
                        }
                    }
                }
            })
        })
        .route("/v1/memory/consolidate", {
            let store = memory_store.clone();
            let arc = archive_store.clone();
            let sym = symbolic_store.clone();
            let txl = tx_log_arc.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let min_group = req
                    .get("min_group_size")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(3) as usize;
                let config = crate::consolidation::ConsolidationConfig {
                    min_group_size: min_group,
                    ..Default::default()
                };
                let dummy_log;
                let log_ref: &crate::tx_log::TxLog = match &txl {
                    Some(l) => l,
                    None => {
                        let dir = std::env::temp_dir();
                        dummy_log = crate::tx_log::TxLog::open(dir.join("hc-consolidate-tmp.jsonl")).unwrap();
                        &dummy_log
                    }
                };
                let mut ms = store.lock().unwrap();
                let mut arc = arc.lock().unwrap();
                let mut sym = sym.lock().unwrap();
                match crate::consolidation::consolidate(&mut ms, &mut arc, &mut sym, log_ref, &config) {
                    Ok(r) => Json(serde_json::to_value(r).unwrap_or(serde_json::json!({"error": "serialization failed"}))),
                    Err(e) => Json(serde_json::json!({"error": e})),
                }
            })
        })
        .route("/v1/state/tx", {
            let txl = tx_log_arc.clone();
            get(move || async move {
                match &txl {
                    None => Json(serde_json::json!({"current_tx": null, "configured": false})),
                    Some(log) => Json(serde_json::json!({"current_tx": log.current_tx(), "configured": true})),
                }
            })
        })
        .route("/v1/state/export", {
            let cog = cognitive.clone();
            get(move || async move {
                match cog.snapshot("") {
                    Ok(snap) => {
                        let mut val = serde_json::to_value(&snap)
                            .unwrap_or_else(|_| serde_json::json!({"error": "serialization failed"}));
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("schema_version".to_string(), serde_json::json!(crate::knowledge_export::EXPORT_SCHEMA_VERSION));
                            obj.insert(
                                "exported_at_ms".to_string(),
                                serde_json::json!(
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_millis() as u64
                                ),
                            );
                        }
                        (axum::http::StatusCode::OK, axum::Json(val))
                    }
                    Err(e) => (
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        axum::Json(serde_json::json!({"error": e.to_string()})),
                    ),
                }
            })
        })
        .route("/v1/beliefs", {
            let store = memory_store.clone();
            get(
                move |axum::extract::Query(params): axum::extract::Query<
                    std::collections::HashMap<String, String>,
                >| async move {
                    let min_conf: f32 = params
                        .get("min_conf")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0.0);
                    handle_v1_beliefs(store, min_conf).await
                },
            )
        })
        // ── v0.8.0: CognitiveSurface routes ─────────────────────────────────
        .route("/v1/cognitive/transact", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if actor.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "actor required"})));
                }
                let delta_val = match req.get("delta") {
                    Some(v) => v.clone(),
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "missing delta"}))),
                };
                match serde_json::from_value::<crate::cognitive_state::CognitiveDelta>(delta_val) {
                    Err(e) => (axum::http::StatusCode::UNPROCESSABLE_ENTITY, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                    Ok(delta) => match cog.transact_ex(delta, &actor) {
                        Ok(r) => {
                            let mut body = serde_json::json!({"ok": true, "tx_cursor": r.tx_cursor});
                            if let Some(n) = r.records_deleted {
                                body["records_deleted"] = serde_json::json!(n);
                            }
                            (axum::http::StatusCode::OK, axum::Json(body))
                        }
                        Err(crate::cognitive_state::CognitiveError::CoherenceRejection(r)) => (axum::http::StatusCode::CONFLICT, axum::Json(serde_json::json!({"ok": false, "error": r, "code": "CoherenceRejection"}))),
                        Err(crate::cognitive_state::CognitiveError::NotImplemented(op)) => (axum::http::StatusCode::NOT_IMPLEMENTED, axum::Json(serde_json::json!({"ok": false, "error": format!("{op} not implemented"), "code": "NotImplemented"}))),
                        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                    },
                }
            })
        })
        // ── v1.0.0: SCM causal routes ────────────────────────────────────────
        .route("/v1/causal/intervene", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let var = req.get("var").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let value = req.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0);
                match cog.transact(crate::cognitive_state::CognitiveDelta::Intervene { var, value }, &actor) {
                    Ok(tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "tx": tx}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            })
        })
        .route("/v1/causal/counterfactual", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let intervention_var = req.get("intervention_var").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let intervention_value = req.get("intervention_value").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let actual_state: std::collections::HashMap<String, f64> = req.get("actual_state")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                match cog.transact(crate::cognitive_state::CognitiveDelta::Counterfactual { actual_state, intervention_var, intervention_value }, &actor) {
                    Ok(tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "tx": tx}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            })
        })
        .route("/v1/causal/credit-assign", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let signal_str = req.get("failure_signal").and_then(|v| v.as_str()).unwrap_or("MaxIterations");
                let signal = match signal_str {
                    "CoherenceViolation" => crate::world_model_enhanced::causal::FailureSignal::CoherenceViolation,
                    other => crate::world_model_enhanced::causal::FailureSignal::ExplicitFail(other.to_string()),
                };
                match cog.transact(crate::cognitive_state::CognitiveDelta::CreditAssign(signal), &actor) {
                    Ok(tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "tx": tx}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            })
        })
        .route("/v1/causal/rewrite-equation", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let node_id = req.get("node_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let new_weights: Vec<f64> = req.get("new_weights")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                match cog.transact(crate::cognitive_state::CognitiveDelta::RewriteStructuralEquation { node_id, new_weights }, &actor) {
                    Ok(tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "tx": tx}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            })
        })
        // ── v2.3.0: Intent/Receipt seam — the only valid env API ────────────────
        .route("/intent/open", {
            let cog_post = cognitive.clone();
            let cog_get  = cognitive.clone();
            let post_handler = post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog_post.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if actor.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "actor required"})));
                }
                let target_entity = match req.get("target_entity").and_then(|v| v.as_str()) {
                    Some(e) => e.to_string(),
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "target_entity required"}))),
                };
                let deadline_ms = req.get("deadline_ms").and_then(|v| v.as_u64()).unwrap_or(30_000);
                let goal_id: Option<uuid::Uuid> = req.get("goal_id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| uuid::Uuid::parse_str(s).ok());
                let intent = crate::action_intent::ActionIntent::new_probe(actor.clone(), target_entity, goal_id, deadline_ms);
                let intent_id = intent.id;
                match cog.transact(crate::cognitive_state::CognitiveDelta::OpenIntent(intent), &actor) {
                    Ok(_) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "intent_id": intent_id.to_string()}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            });
            let get_handler = axum::routing::get(move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let cog = cog_get.clone();
                let actor_filter = params.get("actor").cloned().unwrap_or_default();
                let intents = cog.open_intents.lock()
                    .map(|g| g.iter()
                        .filter(|i| actor_filter.is_empty() || i.actor == actor_filter)
                        .cloned()
                        .collect::<Vec<_>>())
                    .unwrap_or_default();
                let count = intents.len();
                axum::Json(serde_json::json!({"ok": true, "intents": intents, "count": count}))
            });
            post_handler.merge(get_handler)
        })
        .route("/intent/receipt", {
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if actor.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "actor required"})));
                }
                let intent_id = match req.get("intent_id").and_then(|v| v.as_str()).and_then(|s| uuid::Uuid::parse_str(s).ok()) {
                    Some(id) => id,
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "intent_id (uuid) required"}))),
                };
                let ok_flag = req.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
                let observation = req.get("observation").cloned().unwrap_or(serde_json::json!({}));
                let sensor_path = req.get("sensor_path").and_then(|v| v.as_str()).unwrap_or("unknown").to_string();
                let receipt = crate::action_intent::ActionReceipt {
                    intent_id,
                    ok: ok_flag,
                    observation,
                    sensor_path,
                    ts: chrono::Utc::now(),
                };
                match cog.transact(crate::cognitive_state::CognitiveDelta::AcceptReceipt(receipt), &actor) {
                    Ok(_) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true}))),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                }
            })
        })
        .route("/v1/mat", axum::routing::get(|| async {
            axum::Json(serde_json::json!({ "attributions": [], "note": "MAT is per-agent session" }))
        }))
        .route("/v1/mgv/check", axum::routing::post(|Json(req): Json<serde_json::Value>| async move {
            let js = req.get("justification_strength").and_then(|v| v.as_f64()).unwrap_or(0.8);
            let cs = req.get("calibration_score").and_then(|v| v.as_f64()).unwrap_or(0.8);
            let hs = req.get("historical_success_rate").and_then(|v| v.as_f64()).unwrap_or(0.8);
            let result = crate::mgv::MGVOperator::new(js, cs, hs).check();
            axum::Json(serde_json::to_value(&result).unwrap_or_default())
        }))
        // ── v1.1.0 Cognitive Loop Closure routes ──────────────────────────
        .route("/v1/cognitive/report", {
            let cog = cognitive.clone();
            get(move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let cog = cog.clone();
                let health = cog.self_model.get_health().map(|h| h.overall as f32).unwrap_or(1.0);
                // H4/D9: an omitted `actor` must be visible, not guessed. Defaulting
                // to a magic actor returns that actor's beliefs dressed up as a
                // global answer — "worse than empty: it looks like it works".
                // Absent ⇒ an explicitly empty, `actor_scoped: false` report.
                let report = match params.get("actor").filter(|a| !a.trim().is_empty()) {
                    Some(actor) => {
                        let store = cog.memory.lock().unwrap();
                        crate::cognitive_report::build_report(&*store, actor, health)
                    }
                    None => crate::cognitive_report::build_unscoped_report(health),
                };
                axum::Json(serde_json::to_value(report).unwrap_or_default())
            })
        })
        .route("/v1/goals", {
            let cog = cognitive.clone();
            get(move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let cog = cog.clone();
                let actor = params.get("actor").cloned().unwrap_or_else(|| "default".to_string());
                let status = params.get("status").cloned().unwrap_or_else(|| "failed".to_string());
                let store = cog.memory.lock().unwrap();
                let records: Vec<serde_json::Value> = store
                    .search_by_goal_status(&actor, &status)
                    .iter()
                    .map(|r| serde_json::json!({ "id": r.id, "target": r.target, "actor": r.actor }))
                    .collect();
                drop(store);
                axum::Json(serde_json::json!({ "goals": records, "count": records.len() }))
            })
        })
        .route("/v1/actions/authorized", {
            get(|| async {
                let ops: Vec<serde_json::Value> = crate::action_registry::ALL_OPS
                    .iter()
                    .map(|op| serde_json::json!({ "op": op, "confidence": 0.8 }))
                    .collect();
                axum::Json(serde_json::json!({ "authorized": ops }))
            })
        })
        .route("/v1/memory/:id/provenance", {
            let cog = cognitive.clone();
            axum::routing::get(move |axum::extract::Path(id): axum::extract::Path<String>| async move {
                let cog = cog.clone();
                let Ok(uuid) = id.parse::<uuid::Uuid>() else {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid uuid"})));
                };
                let store = cog.memory.lock().unwrap();
                let chain: Vec<serde_json::Value> = store
                    .provenance_chain(uuid, 20)
                    .iter()
                    .map(|r| serde_json::json!({ "id": r.id, "type": format!("{:?}", r.record_type), "action": r.action, "actor": r.actor }))
                    .collect();
                drop(store);
                (axum::http::StatusCode::OK, axum::Json(serde_json::json!({ "chain": chain, "depth": chain.len() })))
            })
        })
        // ── end v1.1.0 routes ─────────────────────────────────────────────
        .route("/v1/cognitive/diff", {
            let cog = cognitive.clone();
            get(move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let cog = cog.clone();
                let from_tx: u64 = params.get("from_tx").and_then(|v| v.parse().ok()).unwrap_or(0);
                let to_tx: u64 = params.get("to_tx").and_then(|v| v.parse().ok()).unwrap_or(0);
                match cog.diff(from_tx, to_tx) {
                    Ok(diff) => (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(diff).unwrap_or_default())),
                    Err(e) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": e.to_string()}))),
                }
            })
        })
        .route("/v1/self/health", {
            let cog = cognitive.clone();
            get(move || async move {
                let cog = cog.clone();
                let h = cog.health();
                (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(h).unwrap_or_default()))
            })
        })
        // ── v0.8.0 Phase 2: DigitalTwin fork routes ──────────────────────────
        .route("/v1/fork", {
            let cog = cognitive.clone();
            let forks = forks.clone();
            post(move || async move {
                let cog = cog.clone();
                let forks = forks.clone();
                match cog.fork() {
                    Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                    Ok(fork) => {
                        let fork_id = fork.id;
                        let base_tx = fork.base_tx;
                        let mut map = forks.lock().unwrap();
                        // purge expired before inserting
                        map.retain(|_, v| !v.lock().unwrap().is_expired());
                        map.insert(fork_id, Arc::new(Mutex::new(fork)));
                        (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"fork_id": fork_id, "base_tx": base_tx, "expires_in_secs": 60})))
                    }
                }
            })
        })
        .route("/v1/fork/:fork_id/step", {
            let forks = forks.clone();
            post(move |Path(fork_id_str): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let forks = forks.clone();
                let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if action.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "action required"})));
                }
                let fork_id = match uuid::Uuid::parse_str(&fork_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "invalid fork_id"}))),
                };
                let map = forks.lock().unwrap();
                match map.get(&fork_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"ok": false, "error": "fork not found"}))),
                    Some(fork_arc) => {
                        let mut fork = fork_arc.lock().unwrap();
                        if fork.is_expired() {
                            return (axum::http::StatusCode::GONE, axum::Json(serde_json::json!({"ok": false, "error": "fork expired"})));
                        }
                        match fork.step(&action) {
                            Err(crate::cognitive_state::CognitiveError::DeltaInvalid(msg)) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": msg}))),
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                            Ok(fork_tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "fork_tx": fork_tx, "steps_taken": fork.steps_taken()}))),
                        }
                    }
                }
            })
        })
        .route("/v1/fork/:fork_id/transact", {
            let forks = forks.clone();
            post(move |Path(fork_id_str): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let forks = forks.clone();
                let fork_id = match uuid::Uuid::parse_str(&fork_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "invalid fork_id"}))),
                };
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("api").to_string();
                let delta_val = match req.get("delta") {
                    Some(v) => v.clone(),
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "missing delta"}))),
                };
                let delta = match serde_json::from_value::<crate::cognitive_state::CognitiveDelta>(delta_val) {
                    Err(e) => return (axum::http::StatusCode::UNPROCESSABLE_ENTITY, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                    Ok(d) => d,
                };
                let map = forks.lock().unwrap();
                match map.get(&fork_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"ok": false, "error": "fork not found"}))),
                    Some(fork_arc) => {
                        let mut fork = fork_arc.lock().unwrap();
                        if fork.is_expired() {
                            return (axum::http::StatusCode::GONE, axum::Json(serde_json::json!({"ok": false, "error": "fork expired"})));
                        }
                        match fork.apply_delta(delta, &actor) {
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                            Ok(fork_tx) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true, "fork_tx": fork_tx}))),
                        }
                    }
                }
            })
        })
        .route("/v1/fork/:fork_id/snapshot", {
            let forks = forks.clone();
            get(move |Path(fork_id_str): Path<String>, axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                let forks = forks.clone();
                let fork_id = match uuid::Uuid::parse_str(&fork_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid fork_id"}))),
                };
                let actor = params.get("actor").cloned().unwrap_or_default();
                let map = forks.lock().unwrap();
                match map.get(&fork_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "fork not found"}))),
                    Some(fork_arc) => {
                        let fork = fork_arc.lock().unwrap();
                        if fork.is_expired() {
                            return (axum::http::StatusCode::GONE, axum::Json(serde_json::json!({"error": "fork expired"})));
                        }
                        match fork.snapshot(&actor) {
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                            Ok(snap) => (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(snap).unwrap_or_default())),
                        }
                    }
                }
            })
        })
        .route("/v1/fork/:fork_id", {
            let forks = forks.clone();
            axum::routing::delete(move |Path(fork_id_str): Path<String>| async move {
                let forks = forks.clone();
                let fork_id = match uuid::Uuid::parse_str(&fork_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "invalid fork_id"}))),
                };
                let mut map = forks.lock().unwrap();
                if map.remove(&fork_id).is_some() {
                    (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"ok": true})))
                } else {
                    (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"ok": false, "error": "fork not found"})))
                }
            })
        })
        .route("/v1/fork/:fork_id/rollout", {
            let forks = forks.clone();
            post(move |Path(fork_id_str): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let forks = forks.clone();
                let fork_id = match uuid::Uuid::parse_str(&fork_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "invalid fork_id"}))),
                };
                let actions: Vec<String> = match req.get("actions").and_then(|v| v.as_array()) {
                    Some(arr) => arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "actions array required"}))),
                };
                if actions.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": "actions must not be empty"})));
                }
                let sigma2_max = req.get("sigma2_max").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(0.25);
                // TTL eviction
                {
                    let mut map = forks.lock().unwrap();
                    map.retain(|_, v| !v.lock().unwrap().is_expired());
                }
                let map = forks.lock().unwrap();
                match map.get(&fork_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"ok": false, "error": "fork not found"}))),
                    Some(fork_arc) => {
                        let mut fork = fork_arc.lock().unwrap();
                        if fork.is_expired() {
                            return (axum::http::StatusCode::GONE, axum::Json(serde_json::json!({"ok": false, "error": "fork expired"})));
                        }
                        match fork.rollout(actions, sigma2_max) {
                            Err(crate::cognitive_state::CognitiveError::DeltaInvalid(msg)) => (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"ok": false, "error": msg}))),
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"ok": false, "error": e.to_string()}))),
                            Ok(result) => (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(result).unwrap_or_default())),
                        }
                    }
                }
            })
        })
        // ── v0.9.0: DigitalTwin routes ───────────────────────────────────────
        .route("/v1/twin", {
            let cog = cognitive.clone();
            let twins = twins.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let twins = twins.clone();
                let dim = req.get("dim").and_then(|v| v.as_u64()).unwrap_or(4) as usize;
                let dt = req.get("dt").and_then(|v| v.as_f64()).unwrap_or(0.1);
                let max_cov = req.get("max_covariance").and_then(|v| v.as_f64()).unwrap_or(100.0);
                match cog.fork_hybrid(dim, dt, max_cov) {
                    Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                    Ok((fork, dynamics)) => {
                        let twin = crate::digital_twin::DigitalTwin::new(fork, dynamics, crate::digital_twin::SyncPolicy::Isolated, 0, std::collections::HashMap::new());
                        let twin_id = twin.id;
                        twins.lock().unwrap().insert(twin_id, std::sync::Arc::new(std::sync::Mutex::new(twin)));
                        (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"twin_id": twin_id, "dim": dim})))
                    }
                }
            })
        })
        .route("/v1/twin/:twin_id/step", {
            let twins = twins.clone();
            post(move |Path(twin_id_str): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let twins = twins.clone();
                let twin_id = match uuid::Uuid::parse_str(&twin_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid twin_id"}))),
                };
                let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let map = twins.lock().unwrap();
                match map.get(&twin_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "twin not found"}))),
                    Some(twin_arc) => {
                        let mut twin = twin_arc.lock().unwrap();
                        match twin.step(&action) {
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                            Ok(state) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"state": state}))),
                        }
                    }
                }
            })
        })
        .route("/v1/twin/:twin_id/rollout", {
            let twins = twins.clone();
            post(move |Path(twin_id_str): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let twins = twins.clone();
                let twin_id = match uuid::Uuid::parse_str(&twin_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid twin_id"}))),
                };
                let actions: Vec<String> = match req.get("actions").and_then(|v| v.as_array()) {
                    Some(arr) => arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
                    None => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "actions array required"}))),
                };
                let map = twins.lock().unwrap();
                match map.get(&twin_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "twin not found"}))),
                    Some(twin_arc) => {
                        let mut twin = twin_arc.lock().unwrap();
                        match twin.rollout(actions) {
                            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()}))),
                            Ok(result) => (axum::http::StatusCode::OK, axum::Json(serde_json::to_value(result).unwrap_or_default())),
                        }
                    }
                }
            })
        })
        .route("/v1/twin/:twin_id", {
            let twins = twins.clone();
            axum::routing::get(move |Path(twin_id_str): Path<String>| async move {
                let twins = twins.clone();
                let twin_id = match uuid::Uuid::parse_str(&twin_id_str) {
                    Ok(id) => id,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid twin_id"}))),
                };
                let map = twins.lock().unwrap();
                match map.get(&twin_id) {
                    None => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "twin not found"}))),
                    Some(twin_arc) => {
                        let twin = twin_arc.lock().unwrap();
                        let traj = twin.trajectory();
                        let recs = twin.records().len();
                        (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                            "twin_id": twin_id,
                            "trajectory_steps": traj.len(),
                            "trajectory": traj,
                            "records_count": recs,
                        })))
                    }
                }
            })
        })
        // ── v0.9.0: ExperienceStore routes ───────────────────────────────────
        .route("/v1/experience/:actor/tiers", {
            let cog = cognitive.clone();
            axum::routing::get(move |Path(actor): Path<String>| async move {
                let cog = cog.clone();
                let exp = cog.experience_tiers(&actor);
                (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                    "raw": exp.raw_count(),
                    "episode": exp.episode_count(),
                    "abstract": exp.abstract_count(),
                    "compression_ratio": exp.compression_ratio(),
                    "raw_pressure": exp.raw_pressure(),
                })))
            })
        })
        .route("/v1/experience/:actor/search", {
            let cog = cognitive.clone();
            post(move |Path(actor): Path<String>, Json(req): Json<serde_json::Value>| async move {
                let cog = cog.clone();
                let query = req.get("query").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if query.is_empty() {
                    return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "query required"})));
                }
                let results = cog.experience_search(&actor, &query);
                (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                    "count": results.len(),
                    "results": results,
                })))
            })
        })
        .route("/goal/:id/react", {
            let store = memory_store.clone();
            post(move |Path(id): Path<String>, body: Option<axum::Json<serde_json::Value>>| async move {
                let goal_id = match uuid::Uuid::parse_str(&id) {
                    Ok(u) => u,
                    Err(_) => {
                        return (
                            axum::http::StatusCode::BAD_REQUEST,
                            axum::Json(serde_json::json!({"error": "invalid uuid"})),
                        )
                    }
                };
                // Schema-mismatch tolerance (AC-G1): a missing, malformed or unexpected
                // body must not panic the handler. We normalise it to the default and let
                // the goal's own stored payload drive the run.
                let _body: serde_json::Value = body.map(|axum::Json(b)| b).unwrap_or_default();
                let mut engine = crate::loop_engine::ReactEngine::new();
                let result = {
                    let mut s = store.lock().unwrap();
                    engine.run(&mut s, goal_id, 0)
                };
                match result {
                    Ok(status) => {
                        // The ReAct engine already ran the clarify ladder, so "this goal
                        // still has no success factor" means the substrate either asked the
                        // user or could not resolve it. Report that as 422 with the /clarify
                        // redirect instead of a 200 that hides a goal which cannot progress.
                        let still_uncheckable = {
                            let s = store.lock().unwrap();
                            s.find_by_id(goal_id)
                                .and_then(|r| serde_json::from_value::<crate::payloads::GoalPayload>(r.metadata.clone()).ok())
                                .map(|g| g.success_factors.is_empty())
                                .unwrap_or(false)
                        };
                        if still_uncheckable {
                            return (
                                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                                axum::Json(serde_json::json!({
                                    "error": "goal must be clarified before react via /clarify: success_factors is empty",
                                    "goal_id": goal_id.to_string(),
                                    "clarify_questions": [
                                        "What specific observable output or state would prove this goal is complete?",
                                        "What should be true in the environment after this goal succeeds?",
                                        "What observation_pattern (substring match) would a sensor confirm?"
                                    ],
                                    "clarify_endpoint": format!("/goal/{}/clarify", goal_id),
                                    "hint": "self-prompt T0\u{2013}T2 first; only escalate if substrate cannot resolve"
                                })),
                            );
                        }
                        (
                            axum::http::StatusCode::OK,
                            axum::Json(serde_json::json!({"goal_id": goal_id.to_string(), "status": format!("{:?}", status)})),
                        )
                    }
                    Err(e) => (
                        axum::http::StatusCode::BAD_REQUEST,
                        axum::Json(serde_json::json!({"error": e})),
                    ),
                }
            })
        })
        .route("/goal/:id/trace", {
            let store = memory_store.clone();
            get(move |Path(id): Path<String>| async move {
                let goal_id = match uuid::Uuid::parse_str(&id) {
                    Ok(u) => u,
                    Err(_) => return axum::Json(serde_json::json!({"error": "invalid uuid"})),
                };
                let records: Vec<_> = {
                    let s = store.lock().unwrap();
                    s.all().iter().filter(|r| r.derived_from == Some(goal_id)).cloned().collect()
                };
                // The ladder is the part of the trace a human most needs and the part least
                // legible as raw records: the rungs are `Reflexion`s set apart only by their
                // `action`, and the *reason* the ladder stopped lives in exit evidence rather
                // than in any one record. Project both explicitly from the same ledger the
                // engine writes — a projection, never a second opinion, so the trace can never
                // disagree with the goal report about which rungs ran.
                let (ladder, exits) = {
                    let s = store.lock().unwrap();
                    (
                        crate::clarify_engine::ClarifyEngine::ladder_rungs(&s, goal_id),
                        crate::clarify_engine::ClarifyEngine::ladder_exit_reasons(&s, goal_id),
                    )
                };
                axum::Json(serde_json::json!({
                    "goal_id": goal_id.to_string(),
                    "records": records,
                    "count": records.len(),
                    "clarify_ladder": ladder,
                    "clarify_exit_reasons": exits,
                }))
            })
        })
        // ── H1a: routes that previously existed ONLY on the unreachable
        // `run_with_both_stores` router, so they 404'd in production. The
        // clarify route in particular is the REST trigger for the
        // self-clarification protocol, and `/goal/:id/verify` is the exit gate
        // for goals-driven acceptance. Registration order matters: these must
        // stay in the same router as every other route or the drift returns.
        .route("/goal/:id/verify", {
            let store = memory_store.clone();
            get(move |Path(id): Path<String>| async move {
                let goal_id = match uuid::Uuid::parse_str(&id) {
                    Ok(u) => u,
                    Err(_) => return axum::Json(serde_json::json!({"error": "invalid uuid"})),
                };
                let report = {
                    let s = store.lock().unwrap();
                    s.all()
                        .iter()
                        .filter(|r| r.derived_from == Some(goal_id) && r.action == "verifier_report")
                        .cloned()
                        .last()
                };
                match report {
                    Some(r) => axum::Json(serde_json::json!({
                        "goal_id": goal_id.to_string(),
                        "verified": r.metadata.get("verified").and_then(|v| v.as_bool()).unwrap_or(false),
                        "final_status": r.metadata.get("final_status").and_then(|v| v.as_str()).unwrap_or("unknown"),
                        "factor_scores": r.metadata.get("factor_scores"),
                        "confidence": r.confidence,
                    })),
                    None => axum::Json(serde_json::json!({
                        "goal_id": goal_id.to_string(),
                        "verified": false,
                        "error": "no verifier report found — goal may still be running",
                    })),
                }
            })
        })
        .route("/goal/:id/clarify", {
            let store = memory_store.clone();
            let clarify_wm = world_model.clone();
            post(move |Path(id): Path<String>, Json(body): Json<serde_json::Value>| async move {
                let goal_id = match uuid::Uuid::parse_str(&id) {
                    Ok(u) => u,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid uuid"}))),
                };
                let mut s = store.lock().unwrap();
                let rec = match s.find_by_id(goal_id) {
                    Some(r) => r.clone(),
                    None => return (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "goal not found"}))),
                };
                let mut payload = serde_json::from_value::<crate::payloads::GoalPayload>(rec.metadata.clone())
                    .unwrap_or_default();
                // Refuse only when clarification cannot help. A `Succeeded` goal is finished and
                // its AC is what the verifier report was judged against, so rewriting it would
                // invalidate an audit. A `Failed` goal is different: the ReAct loop fails a goal
                // that never had a decidable AC, and `/goal/:id/react` answers 422 telling the
                // client to come *here*. Refusing a factor-less failed goal therefore made that
                // advice a dead end and the failure permanent — the redirect was reachable but
                // not actionable. The gate is "no longer repairable": terminal, with nothing
                // left to clarify.
                let terminal = matches!(
                    payload.status,
                    crate::payloads::GoalStatus::Succeeded | crate::payloads::GoalStatus::Failed
                );
                let succeeded = matches!(payload.status, crate::payloads::GoalStatus::Succeeded);
                if terminal && (succeeded || !payload.success_factors.is_empty()) {
                    // The gate covers two terminal states that need different advice, so the body
                    // names the state and the supported exit instead of one blanket string. A
                    // `Failed` goal is not "completed": the ladder settled its factors, so
                    // `/react` is retryable and `/clarify` correctly has nothing left to add.
                    let (error, fix) = if succeeded {
                        (
                            "cannot clarify a completed goal".to_string(),
                            serde_json::Value::Null,
                        )
                    } else {
                        (
                            "cannot clarify a settled goal: success_factors already exist"
                                .to_string(),
                            serde_json::json!(format!(
                                "retry with POST /goal/{}/react",
                                goal_id
                            )),
                        )
                    };
                    return (
                        axum::http::StatusCode::CONFLICT,
                        axum::Json(serde_json::json!({
                            "error": error,
                            "status": format!("{:?}", payload.status),
                            "fix": fix,
                        })),
                    );
                }

                // Two ways to clarify, and they must not be conflated.
                //
                // (a) The caller supplies acceptance criteria. That is a *human answer* to a
                //     T3 question, so it wins outright and is merged exactly as before.
                // (b) The caller supplies nothing. Then the substrate must clarify itself — and
                //     this is the whole point of the route: `POST /goal/:id/react` answers 422
                //     with "POST /goal/{id}/clarify" as the fix, so if this branch did not run
                //     the ladder, following that advice would merge nothing, answer 200, and
                //     send the client straight back to the same 422. The redirect would point
                //     at a no-op and the loop would be closed but never exited.
                let supplied = body.get("success_factors").is_some()
                    || body.get("acceptance_criteria").is_some();

                if let Some(factors) = body.get("success_factors") {
                    if let Ok(sf) = serde_json::from_value::<Vec<crate::payloads::SuccessFactor>>(factors.clone()) {
                        payload.success_factors = sf;
                    }
                }
                if let Some(ac) = body.get("acceptance_criteria") {
                    if let Ok(criteria) = serde_json::from_value::<Vec<String>>(ac.clone()) {
                        payload.acceptance_criteria = criteria;
                    }
                }
                if supplied {
                    let new_meta = serde_json::to_value(&payload).unwrap_or_default();
                    if let Err(e) = s.update_record(goal_id, None, None, None, None, Some(new_meta)) {
                        return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": e.to_string()})));
                    }
                }

                // Self-clarification. The trigger selection mirrors `loop_engine` so the route
                // and the ReAct loop cannot disagree about *why* the ladder was entered.
                let mut outcome: Option<crate::clarify_engine::ClarifyOutcome> = None;
                if !supplied {
                    let trigger = if payload.success_factors.is_empty() && payload.acceptance_criteria.is_empty() {
                        Some(crate::clarify_engine::ClarifyTrigger::EmptyAC)
                    } else if payload.success_factors.is_empty() {
                        Some(crate::clarify_engine::ClarifyTrigger::UntestableAC)
                    } else {
                        // Already decidable — entering the ladder could only spend budget to
                        // re-derive what the goal already states.
                        None
                    };
                    if let Some(trigger) = trigger {
                        // Lock order: memory (held) then world, matching `substrate_daemon`.
                        let wm_guard = clarify_wm.read().ok();
                        outcome = Some(crate::clarify_engine::ClarifyEngine::run(
                            &mut s,
                            goal_id,
                            &rec.actor,
                            trigger,
                            wm_guard.as_deref(),
                        ));
                    }
                }

                // Re-read so the response describes the post-clarification goal rather than the
                // one the request arrived with: the ladder writes AC, and reporting the stale
                // counts would tell a client its goal is still unclarifiable after it was just
                // clarified.
                let mut payload = s
                    .find_by_id(goal_id)
                    .and_then(|r| serde_json::from_value::<crate::payloads::GoalPayload>(r.metadata.clone()).ok())
                    .unwrap_or_default();
                // A goal that just gained an AC is repairable only once its status stops saying
                // "finished" — otherwise the 422 → clarify → react cycle fails on its second pass
                // and the repair is a formality that cannot actually be used. Only goals that
                // ended `Failed` *for want of an AC* reach here.
                if !payload.success_factors.is_empty()
                    && matches!(payload.status, crate::payloads::GoalStatus::Failed)
                {
                    payload.status = crate::payloads::GoalStatus::Pending;
                    if let Err(e) = s.update_record(
                        goal_id,
                        None,
                        None,
                        None,
                        None,
                        Some(serde_json::to_value(&payload).unwrap_or_default()),
                    ) {
                        return (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"error": e.to_string()})),
                        );
                    }
                }
                let ladder = crate::clarify_engine::ClarifyEngine::ladder_rungs(&s, goal_id);
                let exits = crate::clarify_engine::ClarifyEngine::ladder_exit_reasons(&s, goal_id);
                (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                    "goal_id": goal_id.to_string(),
                    "success_factors": payload.success_factors.len(),
                    "acceptance_criteria": payload.acceptance_criteria.len(),
                    "status": format!("{:?}", payload.status),
                    "outcome": outcome.as_ref().map(|o| format!("{o:?}")),
                    "clarify_ladder": ladder,
                    "clarify_exit_reasons": exits,
                })))
            })
        })
        .route("/memory/diff", {
            let store = memory_store.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let from_id = req.get("from_id").and_then(|v| v.as_str()).and_then(|s| uuid::Uuid::parse_str(s).ok());
                let to_id = req.get("to_id").and_then(|v| v.as_str()).and_then(|s| uuid::Uuid::parse_str(s).ok());
                let (from_id, to_id) = match (from_id, to_id) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return axum::Json(serde_json::json!({"error": "from_id and to_id required"})),
                };
                let (from, to) = {
                    let s = store.lock().unwrap();
                    let from = match s.find_by_id(from_id) {
                        Some(r) => r.clone(),
                        None => return axum::Json(serde_json::json!({"error": "from_id not found"})),
                    };
                    let to = match s.find_by_id(to_id) {
                        Some(r) => r.clone(),
                        None => return axum::Json(serde_json::json!({"error": "to_id not found"})),
                    };
                    (from, to)
                };
                let diff = crate::memory_diff::compute_diff(&from, &to);
                axum::Json(serde_json::to_value(diff).unwrap_or(serde_json::json!({"error": "serialization failed"})))
            })
        })
        .route("/v1/actions/authorized-wm", {
            let sm = self_model_arc.clone();
            let wm = world_model.clone();
            get(move || async move {
                let ops = if let Ok(wm_guard) = wm.read() {
                    crate::action_registry::list_authorized_world_model(&sm, &*wm_guard)
                } else {
                    vec![]
                };
                (axum::http::StatusCode::OK, axum::Json(serde_json::json!({ "authorized": ops })))
            })
        })
        .route("/v1/workspace/:id/renew", {
            let registry = workspace_registry.clone();
            post(move |Path(id): Path<String>, body: Option<Json<serde_json::Value>>| async move {
                let ws_uuid = match uuid::Uuid::parse_str(&id) {
                    Ok(u) => u,
                    Err(_) => return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({"error": "invalid workspace id"}))),
                };
                let secs = body.and_then(|Json(v)| v.get("secs").and_then(|s| s.as_u64())).unwrap_or(3600);
                let ws_id = crate::workspace::WorkspaceId(ws_uuid);
                let result = registry.lock().map(|mut r| r.renew(&ws_id, secs));
                match result {
                    Ok(Ok(())) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!({"renewed": true, "secs": secs}))),
                    Ok(Err(e)) => (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": e}))),
                    Err(_) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error": "registry lock poisoned"}))),
                }
            })
        })
        .route("/v1/loop/omega", {
            let tg = topo_arc.clone();
            post(move |Json(_req): Json<serde_json::Value>| async move {
                let topo_clone = match tg.lock() {
                    Ok(t) => t.clone(),
                    Err(_) => return axum::Json(serde_json::json!({"ok": false, "error": "topo lock failed"})),
                };
                let mut engine = crate::loop_engine::LoopEngine::new(topo_clone);
                match engine.run_omega_loop() {
                    Ok(()) => axum::Json(serde_json::json!({"ok": true, "iterations": engine.metrics.iterations})),
                    Err(e) => axum::Json(serde_json::json!({"ok": false, "error": e})),
                }
            })
        })
        .route("/v1/loop/subscribe", {
            let dmn = daemon.clone();
            let cog = cognitive.clone();
            post(move |Json(req): Json<serde_json::Value>| async move {
                let actor = req.get("actor").and_then(|v| v.as_str()).unwrap_or("daemon").to_string();
                let cfg = req.get("config")
                    .and_then(|c| serde_json::from_value::<crate::substrate_daemon::CognitiveLoopConfig>(c.clone()).ok())
                    .unwrap_or_default();
                match dmn.lock() {
                    Ok(mut d) => {
                        let id = d.subscribe_with_config(actor, cog, cfg);
                        axum::Json(serde_json::json!({"ok": true, "handle_id": id}))
                    }
                    Err(_) => axum::Json(serde_json::json!({"ok": false, "error": "daemon lock failed"})),
                }
            })
        })
        .route("/v1/loop/stop/:handle", {
            let dmn = daemon.clone();
            post(move |Path(handle): Path<String>| async move {
                let id = match uuid::Uuid::parse_str(&handle) {
                    Ok(u) => u,
                    Err(_) => return axum::Json(serde_json::json!({"ok": false, "error": "invalid handle UUID"})),
                };
                match dmn.lock() {
                    Ok(d) => {
                        let stopped = d.stop(id);
                        axum::Json(serde_json::json!({"ok": true, "stopped": stopped}))
                    }
                    Err(_) => axum::Json(serde_json::json!({"ok": false, "error": "daemon lock failed"})),
                }
            })
        })
        .route("/v1/loop/status/:handle", {
            let dmn = daemon.clone();
            get(move |Path(handle): Path<String>| async move {
                let id = match uuid::Uuid::parse_str(&handle) {
                    Ok(u) => u,
                    Err(_) => return axum::Json(serde_json::json!({"ok": false, "error": "invalid handle UUID"})),
                };
                match dmn.lock() {
                    Ok(d) => match d.status(id) {
                        Some(info) => axum::Json(serde_json::json!({
                            "ok": true,
                            "handle_id": info.id,
                            "actor": info.actor,
                            "iterations": info.iterations,
                            "status": info.status,
                        })),
                        None => axum::Json(serde_json::json!({"ok": false, "error": "handle not found"})),
                    },
                    Err(_) => axum::Json(serde_json::json!({"ok": false, "error": "daemon lock failed"})),
                }
            })
        })
        .route(
            "/v1/backup",
            post({
                let wm_b = world_model.clone();
                let wp_b = wm_path.clone();
                move || async move {
                    if let Some(ref path) = wp_b {
                        if let Ok(m) = wm_b.read() {
                            let _ = m.save(path.as_str());
                        }
                    }
                    let data_dir = wp_b
                        .as_ref()
                        .map(|p| {
                            std::path::Path::new(p.as_str())
                                .parent()
                                .unwrap_or(std::path::Path::new("."))
                                .to_path_buf()
                        })
                        .unwrap_or_else(|| std::path::PathBuf::from("."));
                    let backup_dir = data_dir
                        .parent()
                        .unwrap_or(&data_dir)
                        .join("backups");
                    match crate::snapshot_manager::SnapshotManager::backup_data_dir(
                        &data_dir,
                        &backup_dir,
                    ) {
                        Ok(p) => axum::Json(serde_json::json!({
                            "ok": true,
                            "path": p.to_string_lossy()
                        })),
                        Err(e) => axum::Json(serde_json::json!({
                            "ok": false,
                            "error": e.to_string()
                        })),
                    }
                }
            }),
        )
        .route(
            "/v1/server/shutdown",
            post({
                let wm = world_model.clone();
                let wp = wm_path.clone();
                move || async move {
                    if let Some(ref path) = wp {
                        if let Ok(m) = wm.read() {
                            let _ = m.save(path.as_str());
                        }
                    }
                    tokio::spawn(async {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        #[cfg(not(test))]
                        std::process::exit(0);
                    });
                    axum::Json(serde_json::json!({"status": "shutting down"}))
                }
            }),
        )
        .route("/laws", {
            let ms = memory_store.clone();
            get(move || {
                let ms2 = ms.clone();
                async move { handle_list_laws(ms2).await }
            })
        })
        .route("/policies/:entity_id", {
            let ms = memory_store.clone();
            get(move |Path(eid): Path<String>| {
                let ms2 = ms.clone();
                async move { handle_list_policies(ms2, Path(eid)).await }
            })
        })
        .route("/snapshot/:actor/transitions", {
            let cog = cognitive.clone();
            axum::routing::get(move |Path(actor): Path<String>, axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| {
                let cog = cog.clone();
                async move {
                    let since_tx: u64 = params.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
                    let page = cog.transitions_page(&actor, since_tx);
                    let count = page.transitions.len();
                    (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                        "transitions": page.transitions,
                        "count": count,
                        "next_cursor": page.next_cursor,
                        "horizon_tx": page.horizon_tx,
                        "truncated": page.truncated
                    })))
                }
            })
        })
        .route("/snapshot/:actor/prediction_error", {
            let cog = cognitive.clone();
            axum::routing::get(move |Path(_actor): Path<String>| {
                let cog = cog.clone();
                async move {
                    let pe = cog.prediction_error();
                    (axum::http::StatusCode::OK, axum::Json(serde_json::json!({
                        "global_ewma": pe.global_ewma,
                        "uncertain": pe.uncertain,
                        "timestamp": pe.timestamp
                    })))
                }
            })
        })
        // The SCM is global; `actor` is accepted for path symmetry, as prediction_error does.
        .route("/snapshot/:actor/scm", {
            let cog = cognitive.clone();
            axum::routing::get(move |Path(_actor): Path<String>| {
                let cog = cog.clone();
                async move {
                    match cog.scm_view() {
                        Ok(view) => (axum::http::StatusCode::OK, axum::Json(serde_json::json!(view))),
                        Err(e) => (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"error": e.to_string()})),
                        ),
                    }
                }
            })
        })
        .layer(middleware::from_fn({
            let store = memory_store.clone();
            let enabled = passive_capture_on;
            move |req, next| {
                let s = store.clone();
                crate::passive_capture::passive_capture_mw(s, enabled, req, next)
            }
        }))
        .layer(middleware::from_fn(api_key_middleware));

    app
}

/// Primary server entry — builds router, spawns background tasks, serves.
#[cfg(feature = "web-server")]
pub async fn run_with_state<B: MemoryBackend + Send + Sync + 'static>(
    addr: SocketAddr,
    state: AppState<B>,
) {
    let eviction_store = state.memory_store.clone();
    let coherence_bg = state.coherence.clone();
    let app = build_app(state);

    // G11: Background TTL eviction — purges expired records every 5 minutes.
    {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(300));
            loop {
                interval.tick().await;
                if let Ok(mut ms) = eviction_store.lock() {
                    let removed = ms.purge_expired();
                    if removed > 0 {
                        eprintln!("[EvictionThread] purged {} expired records", removed);
                    }
                }
            }
        });
    }

    // G10: Background CoherenceChecker — runs check_consistency every 60s
    {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                match coherence_bg.check_consistency() {
                    Ok(reports) => {
                        if !reports.is_empty() {
                            eprintln!(
                                "[CoherenceChecker] {} inconsistencies detected",
                                reports.len()
                            );
                        }
                    }
                    Err(e) => eprintln!("[CoherenceChecker] check_consistency error: {}", e),
                }
            }
        });
    }

    axum::Server::bind(&addr)
        .serve(app.into_make_service())
        .await
        .expect("server failed");
}

#[cfg(feature = "web-server")]
pub async fn run_with_store(addr: SocketAddr, store: Arc<Mutex<SymbolicStore<InMemoryGraph>>>) {
    let graph_route = {
        let store = store.clone();
        get(move || async move {
            let store = store.lock().unwrap();
            let graph = store.export_graph();
            Json(graph)
        })
    };
    let node_route = {
        let store = store.clone();
        get(move |Path(id): Path<String>| async move {
            let node = {
                let store = store.lock().unwrap();
                uuid::Uuid::parse_str(&id)
                    .ok()
                    .and_then(|u| store.get_node(u))
            };
            Json(node)
        })
    };
    let app = Router::new()
        .route(
            "/",
            get(|| async { axum::response::Redirect::permanent("/pricing") }),
        )
        .route(
            "/health",
            get(|| async {
                axum::Json(serde_json::json!({
                    "service": "hipcortex",
                    "version": env!("CARGO_PKG_VERSION"),
                    "status": "ok"
                }))
            }),
        )
        .route("/graph", graph_route)
        .route("/node/:id", node_route);
    axum::Server::bind(&addr)
        .serve(app.into_make_service())
        .await
        .expect("server failed");
}

/// Global per-key write counter for tier metering.
/// Resets on server restart (MVP); production: back with Redis or Postgres.
#[cfg(feature = "web-server")]
lazy_static::lazy_static! {
    static ref GLOBAL_METER: Mutex<HashMap<String, u64>> = Mutex::new(HashMap::new());
    static ref WEBHOOKS: Mutex<Vec<WebhookRegistration>> = Mutex::new(Vec::new());
    static ref REGULATORY_HOLDS: Mutex<Vec<RegulatoryHoldRequest>> = Mutex::new(Vec::new());
}

#[cfg(feature = "web-server")]
#[derive(Clone, Serialize, Deserialize)]
pub struct RegulatoryHoldRequest {
    pub actor: String,
    pub reason: String,
    pub until: Option<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct RegulatoryHoldResponse {
    actor: String,
    held: bool,
    reason: String,
    until: Option<String>,
    message: String,
}

#[cfg(feature = "web-server")]
async fn handle_set_regulatory_hold(
    Json(req): Json<RegulatoryHoldRequest>,
) -> Json<RegulatoryHoldResponse> {
    let actor = req.actor.clone();
    let reason = req.reason.clone();
    let until = req.until.clone();
    if let Ok(mut holds) = REGULATORY_HOLDS.lock() {
        holds.retain(|h| h.actor != actor);
        holds.push(req);
    }
    Json(RegulatoryHoldResponse {
        actor,
        held: true,
        reason,
        until,
        message: "Regulatory hold placed. GDPR forget will be blocked for this actor until hold is lifted.".to_string(),
    })
}

#[cfg(feature = "web-server")]
async fn handle_release_regulatory_hold(Path(actor): Path<String>) -> Json<serde_json::Value> {
    if let Ok(mut holds) = REGULATORY_HOLDS.lock() {
        let before = holds.len();
        holds.retain(|h| h.actor != actor);
        if holds.len() < before {
            return Json(serde_json::json!({"released": true, "actor": actor}));
        }
    }
    Json(serde_json::json!({"released": false, "actor": actor, "error": "no hold found"}))
}

#[cfg(feature = "web-server")]
async fn handle_list_regulatory_holds() -> Json<serde_json::Value> {
    let holds = REGULATORY_HOLDS
        .lock()
        .map(|h| h.clone())
        .unwrap_or_default();
    let total = holds.len();
    Json(serde_json::json!({"holds": holds, "total": total}))
}

#[cfg(feature = "web-server")]
async fn handle_list_namespaces() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "namespaces": ["default"],
        "note": "Full namespace isolation available in Team/Enterprise tier",
        "docs": "https://github.com/farmountain/HipCortex/blob/main/docs/roadmap.md"
    }))
}

#[cfg(feature = "web-server")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookRegistration {
    pub id: String,
    pub url: String,
    pub events: Vec<String>, // ["memory.added", "memory.deleted", "memory.updated"]
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct RegisterWebhookRequest {
    url: String,
    events: Vec<String>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct RegisterWebhookResponse {
    id: String,
    url: String,
    events: Vec<String>,
}

/// Fire webhooks for an event — async, best-effort, does not block the caller.
#[cfg(feature = "web-server")]
fn fire_webhook(event: &str, payload: serde_json::Value) {
    if let Ok(hooks) = WEBHOOKS.lock() {
        let event_str = event.to_string();
        let matching: Vec<String> = hooks
            .iter()
            .filter(|h| h.events.contains(&event_str) || h.events.contains(&"*".to_string()))
            .map(|h| h.url.clone())
            .collect();
        if matching.is_empty() {
            return;
        }
        let body = serde_json::json!({"event": event, "data": payload});
        tokio::spawn(async move {
            let client = reqwest::Client::new();
            for url in matching {
                let _ = client
                    .post(&url)
                    .json(&body)
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await;
            }
        });
    }
}

/// Returns `true` if `key` has exceeded its tier write limit (caller should 429).
/// Increments the counter otherwise.
#[cfg(feature = "web-server")]
fn check_meter_limit(key: &str, tier: &ApiTier) -> bool {
    let limit = match tier {
        ApiTier::Free => Some(10_000u64),
        ApiTier::Pro => Some(1_000_000u64),
        ApiTier::Team => None,
    };
    if let Some(max) = limit {
        if let Ok(mut meter) = GLOBAL_METER.lock() {
            let count = meter.entry(key.to_string()).or_insert(0);
            if *count >= max {
                return true; // over limit
            }
            *count += 1;
        }
    }
    false
}

/// Axum middleware: validates X-Api-Key header (when HIPCORTEX_API_KEYS is set),
/// enforces per-tier write quotas on POST /memory/add and POST /memory/search,
/// and stamps X-HipCortex-Tier on every response for observability.
#[cfg(feature = "web-server")]
async fn api_key_middleware<B>(req: Request<B>, next: Next<B>) -> Result<Response, StatusCode> {
    // These paths are always public — no auth required
    let path = req.uri().path();
    if path == "/"
        || path == "/health"
        || path == "/pricing"
        || path == "/stats"
        || path == "/openapi.json"
        || path == "/memory/search-flat"
        || path == "/memory/latest"
        || path == "/worldmodel/status"
        || path == "/coherence/inconsistencies"
        || path == "/metrics"
        || path == "/ns"
        || path == "/self/health"
        || path == "/self/capabilities"
        || path == "/self/can-execute"
        || path == "/memory/hypotheses"
        || path == "/worldmodel/predict"
        || path == "/worldmodel/rollout"
        || path == "/worldmodel/entities"
        || path == "/worldmodel/causal"
        || path == "/worldmodel/states"
        || path == "/worldmodel/transitions"
        || path == "/worldmodel/uncertainty"
        || path == "/graph/search"
        || path == "/v1/state/export"
        || path == "/v1/server/shutdown"
        || path == "/v1/backup"
    {
        return Ok(next.run(req).await);
    }

    // Namespace prefix: /ns/{namespace}/... routes use same auth
    // This is the foundation for full multi-tenancy (Phase 2 implementation)
    let effective_path = if path.starts_with("/ns/") {
        path.splitn(4, '/')
            .nth(3)
            .map(|p| format!("/{}", p))
            .unwrap_or_else(|| "/".to_string())
    } else {
        path.to_string()
    };
    let _ = effective_path; // used for future routing

    let keys = load_api_keys();
    if keys.is_empty() {
        return Ok(next.run(req).await); // open / self-hosted mode
    }

    // Check X-Api-Key header first, fall back to ?api_key= query param
    // (needed for platforms like Manus that don't support custom headers)
    let header_key = req
        .headers()
        .get("X-Api-Key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let provided = if !header_key.is_empty() {
        header_key
    } else {
        // Parse ?api_key= from query string without external deps
        req.uri()
            .query()
            .and_then(|q| {
                q.split('&').find_map(|pair| {
                    let mut parts = pair.splitn(2, '=');
                    let key = parts.next()?;
                    if key == "api_key" {
                        parts.next().map(|v| v.to_string())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_default()
    };

    let tier = match keys.get(&provided) {
        Some(t) => t,
        None => return Err(StatusCode::UNAUTHORIZED),
    };

    // Enforce write quota on memory write endpoint only
    let is_write = req.method() == Method::POST && req.uri().path() == "/memory/add";
    if is_write && check_meter_limit(&provided, tier) {
        return Err(StatusCode::from_u16(429).unwrap()); // 429 Too Many Requests
    }

    let tier_str = tier.as_str().to_string();
    let mut resp = next.run(req).await;
    if let Ok(v) = tier_str.parse() {
        resp.headers_mut().insert("X-HipCortex-Tier", v);
    }
    Ok(resp)
}

/// GET /tier — returns the caller's tier + limits (based on X-Api-Key header)
#[cfg(feature = "web-server")]
async fn handle_tier(headers: HeaderMap) -> Json<TierResponse> {
    let keys = load_api_keys();
    let tier = if keys.is_empty() {
        ApiTier::Team // open mode = full access
    } else {
        headers
            .get("X-Api-Key")
            .and_then(|v| v.to_str().ok())
            .and_then(|k| keys.get(k))
            .cloned()
            .unwrap_or(ApiTier::Free)
    };
    let limits = match tier {
        ApiTier::Free => TierLimits {
            records_per_month: Some(10_000),
            gdpr_endpoints: false,
            coherence_endpoints: false,
            support: "community".to_string(),
        },
        ApiTier::Pro => TierLimits {
            records_per_month: Some(1_000_000),
            gdpr_endpoints: true,
            coherence_endpoints: true,
            support: "email (48h SLA)".to_string(),
        },
        ApiTier::Team => TierLimits {
            records_per_month: None,
            gdpr_endpoints: true,
            coherence_endpoints: true,
            support: "priority (4h SLA)".to_string(),
        },
    };
    Json(TierResponse {
        tier: tier.as_str().to_string(),
        limits,
    })
}

/// POST /memory/search — cosine similarity or keyword search over all stored records.
///
/// If `embedding` is provided, ranks by cosine similarity against records that carry
/// a `metadata.embedding` float array. Falls back to whitespace-token keyword matching
/// against `actor + action + target` for records without embeddings, or when no
/// query embedding is supplied.
#[cfg(feature = "web-server")]
async fn handle_search_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Json(req): Json<SearchMemoryRequest>,
) -> Result<Json<SearchMemoryResponse>, (StatusCode, Json<SearchMemoryResponse>)> {
    let limit = req.limit.unwrap_or(10).min(100);

    // Resolve query embedding:
    // Priority: explicit embedding > auto-generate from embedding_model > keyword-only
    let resolved_embedding: Option<Vec<f64>> = if req.embedding.is_some() {
        req.embedding.clone()
    } else if let Some(ref model_str) = req.embedding_model {
        match generate_embedding(model_str, &req.query).await {
            Ok(v) if !v.is_empty() => Some(v),
            Ok(_) => None, // empty = fall back to keyword search
            Err(_e) => {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    Json(SearchMemoryResponse {
                        results: vec![],
                        total: 0,
                    }),
                ))
            }
        }
    } else {
        None
    };

    let now_ts = chrono::Utc::now().timestamp();
    match store.lock() {
        Ok(ms) => {
            let results = ms.search_semantic(
                resolved_embedding.as_deref(),
                &req.query,
                limit,
                req.include_quarantined.unwrap_or(false),
            );
            let response_results = results
                .into_iter()
                .filter(|(r, _)| r.expires_at.map_or(true, |exp| exp > now_ts))
                .map(|(r, score)| SearchResult {
                    score,
                    record: MemoryRecordResponse {
                        id: r.id.to_string(),
                        record_type: format!("{:?}", r.record_type),
                        timestamp: r.timestamp.to_rfc3339(),
                        actor: r.actor.clone(),
                        action: r.action.clone(),
                        target: r.target.clone(),
                        metadata: r.metadata.clone(),
                        integrity: r.integrity.clone(),
                        confidence: r.confidence,
                        source: r.source.clone(),
                        priority: r.priority.clone(),
                        tags: r.tags.clone(),
                        version: r.version,
                        status: r.status.clone(),
                        expires_at: r.expires_at,
                    },
                })
                .collect::<Vec<_>>();
            let response_results = if let Some(max_tok) = req.max_tokens {
                let max_chars = max_tok * 4;
                let mut total_chars = 0usize;
                response_results
                    .into_iter()
                    .take_while(|r| {
                        total_chars += r.record.target.len();
                        total_chars <= max_chars
                    })
                    .collect::<Vec<_>>()
            } else {
                response_results
            };
            let total = response_results.len();
            Ok(Json(SearchMemoryResponse {
                results: response_results,
                total,
            }))
        }
        Err(_e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(SearchMemoryResponse {
                results: vec![],
                total: 0,
            }),
        )),
    }
}

/// GET /stats — returns live server statistics (record count, breakdown, metering)
#[cfg(feature = "web-server")]
#[derive(Serialize)]
struct StatsResponse {
    total_records: usize,
    /// Records whose `expires_at` is None or in the future. Always ≤ total_records.
    active_records: usize,
    by_type: HashMap<String, usize>,
    unique_actors: usize,
    metering_enabled: bool,
    tier_counts: HashMap<String, u64>,
}

#[cfg(feature = "web-server")]
#[derive(Serialize, Deserialize)]
pub struct AuditVerifyResponse {
    intact: bool,
    entry_count: usize,
    message: String,
}

/// GET /memory/export — export all (or actor-filtered) records as JSON array.
/// Data portability: migrate between instances, backup, or import into other systems.
#[cfg(feature = "web-server")]
async fn handle_export_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Query(params): Query<QueryMemoryParams>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    match store.lock() {
        Ok(ms) => {
            let records = ms.all();
            let now_ts = chrono::Utc::now().timestamp();
            let include_expired = params.include_expired.as_deref() == Some("true");
            let filtered: Vec<_> = records
                .iter()
                .filter(|r| {
                    params.actor.as_ref().map_or(true, |a| &r.actor == a)
                        && (include_expired || r.expires_at.map_or(true, |exp| exp > now_ts))
                })
                .collect();
            let json_records: Vec<serde_json::Value> = filtered
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id":          r.id.to_string(),
                        "record_type": format!("{:?}", r.record_type),
                        "timestamp":   r.timestamp.to_rfc3339(),
                        "actor":       r.actor,
                        "action":      r.action,
                        "target":      r.target,
                        "metadata":    r.metadata,
                        "integrity":   r.integrity,
                        "confidence":  r.confidence,
                        "source":      r.source.clone(),
                        "priority":    r.priority.clone(),
                        "tags":        r.tags.clone(),
                        "version":     r.version,
                        "status":      r.status.clone(),
                        "expires_at":  r.expires_at,
                    })
                })
                .collect();
            Ok(Json(serde_json::json!({
                "records": json_records,
                "total": json_records.len(),
                "exported_at": chrono::Utc::now().to_rfc3339(),
            })))
        }
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": format!("Lock error: {}", e)})),
        )),
    }
}

#[cfg(feature = "web-server")]
async fn handle_stats<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
) -> Json<StatsResponse> {
    let (total_records, active_records, by_type, unique_actors) = match store.lock() {
        Ok(ms) => {
            let records = ms.all();
            let total = records.len();
            let now_ts = chrono::Utc::now().timestamp();
            let active = records
                .iter()
                .filter(|r| r.expires_at.map_or(true, |exp| exp > now_ts))
                .count();
            let mut by_type: HashMap<String, usize> = HashMap::new();
            let mut actors: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for r in records {
                *by_type.entry(format!("{:?}", r.record_type)).or_insert(0) += 1;
                actors.insert(&r.actor);
            }
            (total, active, by_type, actors.len())
        }
        Err(_) => (0, 0, HashMap::new(), 0),
    };

    let metering_enabled = !load_api_keys().is_empty();
    let tier_counts = GLOBAL_METER.lock().map(|m| m.clone()).unwrap_or_default();

    Json(StatsResponse {
        total_records,
        active_records,
        by_type,
        unique_actors,
        metering_enabled,
        tier_counts,
    })
}

/// GET /pricing — static pricing page (HTML)
#[cfg(feature = "web-server")]
async fn handle_pricing() -> Html<&'static str> {
    Html(PRICING_HTML)
}

#[cfg(feature = "web-server")]
async fn handle_openapi() -> Json<serde_json::Value> {
    // Merged, not raw: `OPENAPI_SPEC` is hand-authored prose and has lagged the
    // router before. `spec_with_route_table` guarantees every route declared in
    // `ROUTE_TABLE` is described, so a client generating from this document
    // never misses a live endpoint. The table itself is checked against the
    // source by `tests/integration/route_parity_sit.rs`.
    Json(spec_with_route_table())
}

#[cfg(feature = "web-server")]
const PRICING_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>HipCortex — Pricing</title>
<style>
  *{box-sizing:border-box;margin:0;padding:0}
  body{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;background:#0d1117;color:#e6edf3;min-height:100vh;display:flex;flex-direction:column;align-items:center;padding:60px 20px}
  h1{font-size:2.4rem;font-weight:700;margin-bottom:.5rem}
  .sub{color:#8b949e;font-size:1.1rem;margin-bottom:3rem;text-align:center}
  .hero-stat{color:#58a6ff;font-weight:600}
  .grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(260px,1fr));gap:1.5rem;width:100%;max-width:960px}
  .card{background:#161b22;border:1px solid #30363d;border-radius:12px;padding:2rem;display:flex;flex-direction:column}
  .card.popular{border-color:#58a6ff}
  .badge{background:#58a6ff;color:#0d1117;font-size:.7rem;font-weight:700;padding:.2rem .6rem;border-radius:99px;width:fit-content;margin-bottom:1rem}
  .plan{font-size:1rem;color:#8b949e;font-weight:600;text-transform:uppercase;letter-spacing:.08em;margin-bottom:.5rem}
  .price{font-size:2.4rem;font-weight:700;margin-bottom:.25rem}
  .price span{font-size:1rem;color:#8b949e;font-weight:400}
  .desc{color:#8b949e;font-size:.9rem;margin-bottom:1.5rem}
  ul{list-style:none;flex:1;margin-bottom:1.5rem}
  li{padding:.4rem 0;font-size:.92rem;display:flex;align-items:flex-start;gap:.5rem}
  li::before{content:"✓";color:#3fb950;font-weight:700;flex-shrink:0}
  li.no::before{content:"—";color:#484f58}
  li.no{color:#484f58}
  .btn{display:block;text-align:center;padding:.85rem 1.5rem;border-radius:8px;font-weight:600;font-size:.95rem;text-decoration:none;transition:.15s}
  .btn-primary{background:#238636;color:#fff}
  .btn-primary:hover{background:#2ea043}
  .btn-outline{background:transparent;border:1px solid #30363d;color:#e6edf3}
  .btn-outline:hover{border-color:#58a6ff;color:#58a6ff}
  .footer{margin-top:3rem;color:#484f58;font-size:.85rem;text-align:center}
  .footer a{color:#58a6ff;text-decoration:none}
  .compare{margin-top:.75rem;font-size:.8rem;color:#3fb950;text-align:center}
</style>
</head>
<body>
<h1>HipCortex Memory Engine</h1>
<p class="sub">
  <span class="hero-stat">0.48ms p50 write latency</span> &nbsp;·&nbsp;
  295× faster than Mem0 cloud &nbsp;·&nbsp;
  Temporal decay · Causal world model · Merkle-chained audit log
</p>
<div class="grid">
  <!-- FREE -->
  <div class="card">
    <div class="plan">Free</div>
    <div class="price">$0 <span>/ month</span></div>
    <div class="desc">Self-hosted or managed. No credit card.</div>
    <ul>
      <li>10,000 records / month</li>
      <li>LangChain + LlamaIndex + AutoGen + CrewAI</li>
      <li>REST API + Python SDK</li>
      <li>Temporal decay &amp; keyword search</li>
      <li class="no">GDPR right-to-forget endpoint</li>
      <li class="no">Cosine similarity search</li>
      <li class="no">Coherence checking</li>
      <li class="no">SLA / support</li>
    </ul>
    <a href="https://github.com/farmountain/HipCortex" class="btn btn-outline">Get started free →</a>
    <div class="compare">pip install hipcortex</div>
  </div>
  <!-- PRO -->
  <div class="card popular">
    <div class="badge">Most popular</div>
    <div class="plan">Pro</div>
    <div class="price">$99 <span>/ month</span></div>
    <div class="desc">For teams building production AI agents.</div>
    <ul>
      <li>1,000,000 records / month</li>
      <li>Everything in Free</li>
      <li>GDPR right-to-forget (DELETE /memory/forget/:actor)</li>
      <li>Cosine similarity search (POST /memory/search)</li>
      <li>Coherence status endpoint</li>
      <li>Live stats dashboard (GET /stats)</li>
      <li>Email support (48h SLA)</li>
      <li class="no">Dedicated deployment</li>
    </ul>
    <a href="mailto:hipcortex@farmountain.dev?subject=Pro%20tier%20access&body=Hi%2C%20I%27d%20like%20Pro%20tier%20access%20for%20HipCortex." class="btn btn-primary">Join waitlist →</a>
    <div class="compare">Early access · reply for instant Pro access</div>
  </div>
  <!-- TEAM -->
  <div class="card">
    <div class="plan">Team</div>
    <div class="price">$499 <span>/ month</span></div>
    <div class="desc">Unlimited records. Priority support. EU hosting.</div>
    <ul>
      <li>Unlimited records</li>
      <li>Everything in Pro</li>
      <li>EU data residency (Frankfurt)</li>
      <li>Priority support (4h SLA)</li>
      <li>Dedicated Slack channel</li>
      <li>SOC 2 compliance docs (Q3 2026)</li>
      <li>Custom retention policies</li>
      <li>Invoice / NET-30 billing</li>
    </ul>
    <a href="mailto:hipcortex@farmountain.dev?subject=Team%20tier%20inquiry" class="btn btn-outline">Contact us →</a>
    <div class="compare">Enterprise ($15K+/yr): custom deployment + SLA</div>
  </div>
</div>
<div class="footer">
  <p>Self-hosting forever free · Apache 2.0 · <a href="/stats">Live stats</a> · <a href="https://github.com/farmountain/HipCortex">GitHub</a></p>
  <p style="margin-top:.5rem">Questions? <a href="mailto:hipcortex@farmountain.dev">hipcortex@farmountain.dev</a></p>
</div>
</body>
</html>"#;

#[cfg(feature = "web-server")]
async fn handle_bulk_add<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Json(req): Json<BulkAddRequest>,
) -> Json<BulkAddResponse> {
    let mut record_ids: Vec<String> = Vec::new();
    let mut errors: Vec<crate::memory_store::BulkAddError> = Vec::new();

    match store.lock() {
        Err(e) => Json(BulkAddResponse {
            success: false,
            inserted: 0,
            failed: req.records.len(),
            record_ids: vec![],
            errors: vec![crate::memory_store::BulkAddError {
                index: 0,
                actor: String::new(),
                reason: format!("Lock error: {}", e),
            }],
        }),
        Ok(mut ms) => {
            for (idx, r) in req.records.into_iter().enumerate() {
                let actor_name = r.actor.clone();
                let record_type = match parse_record_type_alias(r.record_type.as_deref()) {
                    Ok(t) => t,
                    Err(bad) => {
                        errors.push(crate::memory_store::BulkAddError {
                            index: idx,
                            actor: actor_name,
                            reason: format!(
                                "unknown record_type {:?}; valid values: {}",
                                bad,
                                RECORD_TYPE_ALIASES.join(", ")
                            ),
                        });
                        continue;
                    }
                };
                let record = MemoryRecord::new(
                    record_type,
                    r.actor,
                    r.action,
                    r.target,
                    r.metadata.unwrap_or_else(|| serde_json::json!({})),
                );
                let id = record.id.to_string();
                match ms.add(record) {
                    Ok(_) => record_ids.push(id),
                    Err(e) => errors.push(crate::memory_store::BulkAddError {
                        index: idx,
                        actor: actor_name,
                        reason: e.to_string(),
                    }),
                }
            }
            Json(BulkAddResponse {
                success: errors.is_empty(),
                inserted: record_ids.len(),
                failed: errors.len(),
                record_ids,
                errors,
            })
        }
    }
}

/// Generate an embedding vector by calling Ollama or OpenAI.
/// model_str format: "ollama/<model>" or "openai/<model>"
/// Returns empty Vec on empty response (caller should fall back to keyword search).
#[cfg(feature = "web-server")]
async fn generate_embedding(model_str: &str, text: &str) -> Result<Vec<f64>, String> {
    if model_str.starts_with("ollama/") {
        let model = &model_str["ollama/".len()..];
        let ollama_url =
            std::env::var("OLLAMA_URL").unwrap_or_else(|_| "http://localhost:11434".to_string());
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        let body = serde_json::json!({ "model": model, "prompt": text });
        let resp = client
            .post(format!("{}/api/embeddings", ollama_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Ollama request failed: {}", e))?;
        let data: serde_json::Value = resp.json().await.unwrap_or_default();
        Ok(data["embedding"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_f64()).collect())
            .unwrap_or_default())
    } else if model_str.starts_with("openai/") {
        let model = &model_str["openai/".len()..];
        let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        let body = serde_json::json!({ "model": model, "input": text });
        let resp = client
            .post("https://api.openai.com/v1/embeddings")
            .bearer_auth(&api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("OpenAI request failed: {}", e))?;
        let data: serde_json::Value = resp.json().await.unwrap_or_default();
        Ok(data["data"][0]["embedding"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_f64()).collect())
            .unwrap_or_default())
    } else {
        Err(format!(
            "embedding_model must start with 'ollama/' or 'openai/', got: {}",
            model_str
        ))
    }
}

#[cfg(feature = "web-server")]
async fn handle_embed_and_add<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Json(req): Json<EmbedAndAddRequest>,
) -> Result<Json<AddMemoryResponse>, (StatusCode, Json<AddMemoryResponse>)> {
    // Order matters, and this is deliberately the write path's order: classify the
    // content, then resolve the record type, then spend a network call embedding.
    // Previously this handler embedded first and resolved the type with a
    // case-sensitive ladder that fell through to `MemoryType::Temporal`, so
    // `{"record_type":"belief"}` returned 200 and wrote a decaying temporal trace,
    // and an injection attempt in the target text was embedded and stored without
    // ever reaching the guardrail its sibling /memory/add runs.
    // Safety: classify free-text target/action before mutation
    {
        let ctx = format!("{} {} {}", req.actor, req.action, req.target);
        if let Ok(mut guard) = crate::safety_guardrail::SAFETY_GUARDRAIL.lock() {
            if let Err(reason) = guard.check_precondition(&ctx) {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(AddMemoryResponse {
                        success: false,
                        record_id: None,
                        error: Some(reason),
                        warning: None,
                    }),
                ));
            }
        }
    }

    let record_type = match parse_record_type_alias(req.record_type.as_deref()) {
        Ok(t) => t,
        Err(bad) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(AddMemoryResponse {
                    success: false,
                    record_id: None,
                    error: Some(format!(
                        "unknown record_type {:?}; valid values: {}",
                        bad,
                        RECORD_TYPE_ALIASES.join(", ")
                    )),
                    warning: Some(serde_json::json!({
                        "valid_record_types": RECORD_TYPE_ALIASES,
                        "reason": "record_type was previously coerced to Temporal on unrecognised input"
                    })),
                }),
            ));
        }
    };

    let embedding = match generate_embedding(&req.embedding_model, &req.target).await {
        Ok(v) => v,
        Err(e) => {
            return Err((
                StatusCode::BAD_GATEWAY,
                Json(AddMemoryResponse {
                    success: false,
                    record_id: None,
                    error: Some(e),
                    warning: None,
                }),
            ))
        }
    };

    let mut metadata = req.metadata.unwrap_or_else(|| serde_json::json!({}));
    if let serde_json::Value::Object(ref mut map) = metadata {
        map.insert("embedding".to_string(), serde_json::json!(embedding));
    }
    let record = MemoryRecord::new(record_type, req.actor, req.action, req.target, metadata);

    match store.lock() {
        Ok(mut ms) => match ms.add(record.clone()) {
            Ok(_) => Ok(Json(AddMemoryResponse {
                success: true,
                record_id: Some(record.id.to_string()),
                error: None,
                warning: None,
            })),
            Err(e) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(AddMemoryResponse {
                    success: false,
                    record_id: None,
                    error: Some(e.to_string()),
                    warning: None,
                }),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(AddMemoryResponse {
                success: false,
                record_id: None,
                error: Some(format!("Lock error: {}", e)),
                warning: None,
            }),
        )),
    }
}

/// GET /memory/search-flat?query=&actor=&limit=
/// Returns plain string array — for no-code tools (Flowise, Dify, n8n, Make.com)
#[cfg(feature = "web-server")]
async fn handle_search_flat<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Query(params): Query<SearchFlatParams>,
) -> Json<SearchFlatResponse> {
    let query = params.query.unwrap_or_default();
    let limit = params.limit.unwrap_or(10).min(50);
    let now_ts = chrono::Utc::now().timestamp();

    match store.lock() {
        Ok(ms) => {
            // HC-KV-001 fix: same actor-before-limit scoping as
            // /memory/context (was global search + actor retain).
            let results = ms.search_semantic_for_actor(
                params.actor.as_deref(),
                None,
                &query,
                limit,
                false,
            );
            let memories: Vec<String> = results
                .into_iter()
                .filter(|(r, _)| r.expires_at.map_or(true, |exp| exp > now_ts))
                .map(|(r, _)| format!("[{}] {}", r.action, r.target))
                .collect();
            let total = memories.len();
            Json(SearchFlatResponse { memories, total })
        }
        Err(_) => Json(SearchFlatResponse {
            memories: vec![],
            total: 0,
        }),
    }
}

#[cfg(feature = "web-server")]
async fn handle_update_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    id_str: String,
    Json(req): Json<UpdateMemoryRequest>,
) -> Result<Json<UpdateMemoryResponse>, (StatusCode, Json<UpdateMemoryResponse>)> {
    let id = match uuid::Uuid::parse_str(&id_str) {
        Ok(u) => u,
        Err(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(UpdateMemoryResponse {
                    success: false,
                    record_id: id_str,
                    version: 0,
                    error: Some("invalid UUID".to_string()),
                }),
            ))
        }
    };

    match store.lock() {
        Ok(mut ms) => match ms.update_record(
            id,
            req.target.as_deref(),
            req.action.as_deref(),
            req.confidence,
            req.source.as_deref(),
            req.metadata,
        ) {
            Ok(_) => {
                let version = ms.find_by_id(id).map(|r| r.version).unwrap_or(0);
                Ok(Json(UpdateMemoryResponse {
                    success: true,
                    record_id: id.to_string(),
                    version,
                    error: None,
                }))
            }
            Err(e) => Err((
                StatusCode::NOT_FOUND,
                Json(UpdateMemoryResponse {
                    success: false,
                    record_id: id.to_string(),
                    version: 0,
                    error: Some(e.to_string()),
                }),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(UpdateMemoryResponse {
                success: false,
                record_id: id_str,
                version: 0,
                error: Some(format!("Lock error: {}", e)),
            }),
        )),
    }
}

/// GET /memory/latest?actor=&action=&limit=
/// Returns the most recent unique fact per (actor, action) pair.
/// Solves: "what is the current value of X?" query pattern.
#[cfg(feature = "web-server")]
async fn handle_latest_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Query(params): Query<LatestMemoryParams>,
) -> Result<Json<QueryMemoryResponse>, (StatusCode, Json<QueryMemoryResponse>)> {
    let limit = params.limit.unwrap_or(20).min(100);
    match store.lock() {
        Ok(ms) => {
            let records = ms.find_latest(params.actor.as_deref(), params.action.as_deref(), limit);
            let response_records = records
                .into_iter()
                .map(|r| MemoryRecordResponse {
                    id: r.id.to_string(),
                    record_type: format!("{:?}", r.record_type),
                    timestamp: r.timestamp.to_rfc3339(),
                    actor: r.actor.clone(),
                    action: r.action.clone(),
                    target: r.target.clone(),
                    metadata: r.metadata.clone(),
                    integrity: r.integrity.clone(),
                    confidence: r.confidence,
                    source: r.source.clone(),
                    priority: r.priority.clone(),
                    tags: r.tags.clone(),
                    version: r.version,
                    status: r.status.clone(),
                    expires_at: r.expires_at,
                })
                .collect::<Vec<_>>();
            let total = response_records.len();
            Ok(Json(QueryMemoryResponse {
                records: response_records,
                total,
            }))
        }
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(QueryMemoryResponse {
                records: vec![],
                total: 0,
            }),
        )),
    }
}

/// GET /audit/verify — check Merkle chain integrity
#[cfg(feature = "web-server")]
async fn handle_audit_verify<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
) -> Json<AuditVerifyResponse> {
    match store.lock() {
        Ok(ms) => match ms.audit_verify() {
            Ok((intact, count)) => Json(AuditVerifyResponse {
                intact,
                entry_count: count,
                message: if intact {
                    format!("Audit log intact — {} entries verified", count)
                } else {
                    "TAMPER DETECTED — Merkle chain broken".to_string()
                },
            }),
            Err(e) => Json(AuditVerifyResponse {
                intact: false,
                entry_count: 0,
                message: format!("Verification error: {}", e),
            }),
        },
        Err(e) => Json(AuditVerifyResponse {
            intact: false,
            entry_count: 0,
            message: format!("Lock error: {}", e),
        }),
    }
}

/// GET /audit/export — download full audit log as JSON array
#[cfg(feature = "web-server")]
async fn handle_audit_export<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    match store.lock() {
        Ok(ms) => match ms.audit_export() {
            Ok(entries) => {
                let total = entries.len();
                Ok(Json(serde_json::json!({
                    "entries": entries,
                    "total": total,
                    "exported_at": chrono::Utc::now().to_rfc3339(),
                })))
            }
            Err(e) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": format!("Lock error: {}", e)})),
        )),
    }
}

#[cfg(feature = "web-server")]
async fn handle_create_node(
    store: Arc<Mutex<crate::symbolic_store::SymbolicStore<crate::symbolic_store::InMemoryGraph>>>,
    Json(req): Json<CreateNodeRequest>,
) -> Json<GraphWriteResponse> {
    match store.lock() {
        Ok(mut ss) => {
            let props = req.properties.unwrap_or_default();
            let id = ss.add_node(&req.label, props);
            Json(GraphWriteResponse {
                success: true,
                id: Some(id.to_string()),
                error: None,
            })
        }
        Err(e) => Json(GraphWriteResponse {
            success: false,
            id: None,
            error: Some(format!("Lock error: {}", e)),
        }),
    }
}

#[cfg(feature = "web-server")]
async fn handle_create_edge(
    store: Arc<Mutex<crate::symbolic_store::SymbolicStore<crate::symbolic_store::InMemoryGraph>>>,
    Json(req): Json<CreateEdgeRequest>,
) -> Json<GraphWriteResponse> {
    let from = match uuid::Uuid::parse_str(&req.from_id) {
        Ok(u) => u,
        Err(_) => {
            return Json(GraphWriteResponse {
                success: false,
                id: None,
                error: Some("invalid from_id UUID".to_string()),
            })
        }
    };
    let to = match uuid::Uuid::parse_str(&req.to_id) {
        Ok(u) => u,
        Err(_) => {
            return Json(GraphWriteResponse {
                success: false,
                id: None,
                error: Some("invalid to_id UUID".to_string()),
            })
        }
    };
    match store.lock() {
        Ok(mut ss) => {
            ss.add_edge(from, to, &req.relation);
            Json(GraphWriteResponse {
                success: true,
                id: None,
                error: None,
            })
        }
        Err(e) => Json(GraphWriteResponse {
            success: false,
            id: None,
            error: Some(format!("Lock error: {}", e)),
        }),
    }
}

#[cfg(feature = "web-server")]
async fn handle_delete_node(
    store: Arc<Mutex<crate::symbolic_store::SymbolicStore<crate::symbolic_store::InMemoryGraph>>>,
    id: String,
) -> Json<GraphWriteResponse> {
    let node_id = match uuid::Uuid::parse_str(&id) {
        Ok(u) => u,
        Err(_) => {
            return Json(GraphWriteResponse {
                success: false,
                id: None,
                error: Some("invalid UUID".to_string()),
            })
        }
    };
    match store.lock() {
        Ok(mut ss) => {
            let removed = ss.remove_node(node_id);
            Json(GraphWriteResponse {
                success: removed,
                id: if removed { Some(id) } else { None },
                error: if removed {
                    None
                } else {
                    Some("node not found".to_string())
                },
            })
        }
        Err(e) => Json(GraphWriteResponse {
            success: false,
            id: None,
            error: Some(format!("Lock error: {}", e)),
        }),
    }
}

/// POST /memory/link — link two MemoryRecords with a typed directed edge.
/// Uses "mem-{uuid}" convention in CausalTopoGraph.
/// Rejects cycles (causal DAG invariant preserved by CausalTopoGraph::add_edge).
/// Returns 404 if either record UUID does not exist in the memory store.
#[cfg(feature = "web-server")]
async fn handle_memory_link<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    req: MemoryLinkRequest,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    {
        // Safety: classify what the operation says, not the identifiers it says it about. A UUID
        // is an opaque record handle — the caller does not choose it and cannot re-roll it — so
        // handing one to a PII detector can only ever produce a false positive: the US-phone
        // pattern reads the `NNNNNN-NNNN` straddle of a UUID hyphen as a number, scoring 0.90 and
        // refusing roughly one link in twenty at random. `relation` is the only caller-supplied
        // text this operation carries, so it is the only part worth classifying.
        let ctx = format!("link memory records --[{}]-->", req.relation);
        if let Ok(mut guard) = crate::safety_guardrail::SAFETY_GUARDRAIL.lock() {
            if let Err(reason) = guard.check_precondition(&ctx) {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({"success": false, "error": reason})),
                ));
            }
        }
    }

    let from_uuid = uuid::Uuid::parse_str(&req.from_id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"success": false, "error": "invalid from_id UUID"})),
        )
    })?;
    let to_uuid = uuid::Uuid::parse_str(&req.to_id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"success": false, "error": "invalid to_id UUID"})),
        )
    })?;

    // Validate both records exist
    {
        let ms = memory_store.lock().map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
            )
        })?;
        if ms.find_by_id(from_uuid).is_none() {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": "from_id not found"})),
            ));
        }
        if ms.find_by_id(to_uuid).is_none() {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": "to_id not found"})),
            ));
        }
    }

    let from_sym = format!("mem-{}", req.from_id);
    let to_sym = format!("mem-{}", req.to_id);

    let edge_type = match req.relation.as_str() {
        "caused_by" | "causal" => crate::topological_memory::EdgeType::Causal,
        "follows" | "temporal" => crate::topological_memory::EdgeType::Temporal,
        "contradicts" | "taxonomic" => crate::topological_memory::EdgeType::Taxonomic,
        _ => crate::topological_memory::EdgeType::Supports,
    };

    let mut tg = topo.lock().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
        )
    })?;

    // add_node is idempotent — returns Err("exists") which we ignore
    let _ = tg.add_node(
        from_sym.clone(),
        [0.0f32; 128],
        std::collections::HashMap::new(),
    );
    let _ = tg.add_node(
        to_sym.clone(),
        [0.0f32; 128],
        std::collections::HashMap::new(),
    );

    match tg.add_edge(from_sym, to_sym, edge_type, 1.0, 1.0) {
        Ok(_) => Ok(Json(serde_json::json!({"success": true}))),
        Err(e) => Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"success": false, "error": e})),
        )),
    }
}

/// GET /memory/neighbors/:id — return outgoing and incoming linked records for a MemoryRecord.
#[cfg(feature = "web-server")]
async fn handle_memory_neighbors<B: MemoryBackend + Send + Sync + 'static>(
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    id: String,
) -> Json<MemoryNeighborsResponse> {
    let sym_id = format!("mem-{}", id);
    let (neighbors, incoming) = match topo.lock() {
        Err(_) => (vec![], vec![]),
        Ok(tg) => {
            let neighbors: Vec<String> = tg
                .get_neighbors(&sym_id)
                .into_iter()
                .map(|s| s.trim_start_matches("mem-").to_string())
                .collect();
            let incoming: Vec<String> = tg
                .get_incoming(&sym_id)
                .into_iter()
                .map(|s| s.trim_start_matches("mem-").to_string())
                .collect();
            (neighbors, incoming)
        }
    };

    let mut records = Vec::new();
    if let Ok(ms) = memory_store.lock() {
        for n_id in neighbors.iter().chain(incoming.iter()) {
            if let Ok(u) = uuid::Uuid::parse_str(n_id) {
                if let Some(rec) = ms.find_by_id(u) {
                    records.push(rec.clone());
                }
            }
        }
    }
    let total = records.len();

    Json(MemoryNeighborsResponse {
        id,
        neighbors,
        incoming,
        records,
        total,
    })
}

/// GET /memory/search/related handler.
///
/// Runs PPR (α=0.85 fixed, 20 iterations) over the CausalTopoGraph rooted at
/// "mem-{seed_id}". Strips the "mem-" prefix from results before returning.
/// Returns `results` (extension-compatible: [{score, record}]) and `related`
/// (backward-compat: [{id, score}]). If a record UUID is not found in the store,
/// the result entry still has `score` but `record` contains only `{id}`.
///
/// α=0.85 is standard PageRank damping (15% restart probability). This value
/// works well for graphs up to ~10K nodes. Expose as a query param in a future
/// change if empirical evidence calls for a different default.
///
/// # Scoring Model (PPR vs search_semantic)
///
/// PPR scores reflect **graph centrality from the seed node** (topological proximity).
/// The `pinned=2.0` score override used by `search_semantic` does NOT apply here.
/// Priority labels (pinned/high/normal/low) have no effect on PPR scores.
/// If a pinned record is unreachable from the seed via CausalTopoGraph edges,
/// it will not appear in results. A pinned record's PPR prominence is determined
/// entirely by its in-degree in the link graph, not its priority label.
#[cfg(feature = "web-server")]
async fn handle_memory_search_related<B: MemoryBackend + Send + Sync + 'static>(
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    Query(params): Query<MemoryRelatedParams>,
) -> Json<serde_json::Value> {
    let limit = params.limit.unwrap_or(10).min(50);
    let seed_sym = format!("mem-{}", params.seed_id);

    match topo.lock() {
        Err(e) => Json(serde_json::json!({
            "seed_id": params.seed_id,
            "results": [],
            "related": [],
            "error":   format!("lock: {}", e),
        })),
        Ok(tg) => {
            let raw = tg.ppr(&seed_sym, limit, 0.85, 20);

            if raw.is_empty() {
                // Distinguish "seed not in graph" from "seed has no reachable nodes"
                // by checking whether the node exists at all (via neighbors probe).
                let has_any_edge = !tg.get_neighbors(&seed_sym).is_empty()
                    || !tg.get_incoming(&seed_sym).is_empty();
                if !has_any_edge {
                    return Json(serde_json::json!({
                        "seed_id": params.seed_id,
                        "results": [],
                        "related": [],
                        "note":    "seed_id has no graph edges — link it first via POST /memory/link",
                    }));
                }
            }

            // Build lightweight related vec (backward compat)
            let related: Vec<serde_json::Value> = raw
                .iter()
                .map(|(sym_id, score)| {
                    let id = sym_id.trim_start_matches("mem-").to_string();
                    serde_json::json!({
                        "id":    id,
                        "score": (score * 1000.0).round() / 1000.0,
                    })
                })
                .collect();

            // Build enriched results vec — look up full MemoryRecord for each result.
            // LOCK ORDER: topo (already held above) → memory_store. All write paths
            // (handle_memory_link) acquire memory_store first, then topo — but never hold
            // both simultaneously. This read-only path nests them; preserve non-overlapping
            // order in future write paths to avoid circular wait.
            let results: Vec<serde_json::Value> = match memory_store.lock() {
                Ok(ms) => raw
                    .iter()
                    .map(|(sym_id, score)| {
                        let id_str = sym_id.trim_start_matches("mem-");
                        let score_rounded = (score * 1000.0).round() / 1000.0;
                        let record = id_str
                            .parse::<uuid::Uuid>()
                            .ok()
                            .and_then(|uid| ms.find_by_id(uid))
                            .map(|rec| {
                                serde_json::json!({
                                    "id":         rec.id.to_string(),
                                    "actor":      rec.actor,
                                    "action":     rec.action,
                                    "target":     rec.target,
                                    "confidence": rec.confidence,
                                })
                            })
                            .unwrap_or_else(|| serde_json::json!({"id": id_str}));
                        serde_json::json!({ "score": score_rounded, "record": record })
                    })
                    .collect(),
                Err(_) => vec![],
            };

            Json(serde_json::json!({
                "seed_id":   params.seed_id,
                "results":   results,
                "related":   related,
                "limit":     limit,
                "algorithm": "ppr",
                "alpha":     0.85,
            }))
        }
    }
}

/// Normalise a record into a lowercased token set for duplicate detection.
///
/// Covers `target`, `action`, and every string/number/bool value in `metadata`, so
/// records that differ only in their metadata are not treated as duplicates.
/// (`target` alone was the previous behaviour, and was the source of false merges.)
#[cfg(feature = "web-server")]
fn consolidate_tokens(r: &crate::memory_record::MemoryRecord) -> std::collections::HashSet<String> {
    let mut buf = String::new();
    buf.push_str(&r.target);
    buf.push(' ');
    buf.push_str(&r.action);
    if let Some(obj) = r.metadata.as_object() {
        for (k, v) in obj {
            buf.push(' ');
            buf.push_str(k);
            match v {
                serde_json::Value::String(s) => {
                    buf.push(' ');
                    buf.push_str(s);
                }
                serde_json::Value::Number(nu) => {
                    buf.push(' ');
                    buf.push_str(&nu.to_string());
                }
                serde_json::Value::Bool(b) => {
                    buf.push(' ');
                    buf.push_str(if *b { "true" } else { "false" });
                }
                _ => {}
            }
        }
    }
    buf.to_lowercase()
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// True Jaccard similarity: `|A ∩ B| / |A ∪ B|`.
///
/// The previous implementation used `|A ∩ B| / max(|A|,|B|)` — a containment ratio
/// that lets short targets clear any threshold.
#[cfg(feature = "web-server")]
fn jaccard_similarity(
    a: &std::collections::HashSet<String>,
    b: &std::collections::HashSet<String>,
) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// Disjoint-set (union-find) with path compression.
///
/// Consolidation requires a *partition*: every record belongs to exactly one
/// cluster. The previous pairwise loop consulted its `drop_set` only for the
/// second member, so a record already marked for dropping could later be elected
/// as a survivor, and one record could appear in many pairs.
#[cfg(feature = "web-server")]
struct UnionFind {
    parent: Vec<usize>,
}

#[cfg(feature = "web-server")]
impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// POST /memory/consolidate — merge near-duplicate records **for one actor**.
///
/// # Safety contract
///
/// 1. `actor` is **required**; cross-actor consolidation is not expressible.
/// 2. `dry_run` defaults to **true** — this endpoint previews unless the caller
///    passes `dry_run=false` **and** `confirm=true` (body or query).
/// 3. Only records of the same `MemoryType` may share a cluster, and a `pinned`
///    record is never clustered with a non-pinned one.
/// 4. Similarity is true Jaccard over `target + action + metadata`.
/// 5. Clusters are disjoint (union-find), and each yields exactly one survivor:
///    highest confidence, then newest, then most existing evidence.
/// 6. Non-survivors are appended to the Cold Store **before** removal, so
///    consolidation is recoverable. Survivors absorb their ids into `evidence`.
/// 7. Every mutation appends a `Reflexion` journal record naming all affected ids.
#[cfg(feature = "web-server")]
async fn handle_consolidate<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    archive: Arc<Mutex<ArchiveStore>>,
    Query(qp): Query<ConsolidateParams>,
    body: Option<Json<ConsolidateBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let body = body.map(|Json(b)| b).unwrap_or_default();

    let threshold = body
        .threshold
        .or(qp.threshold)
        .unwrap_or(0.80)
        .clamp(0.0, 1.0);
    // Safe by default: preview unless mutation is explicitly acknowledged twice.
    let dry_run = body.dry_run.or(qp.dry_run).unwrap_or(true);
    let confirm = body.confirm.or(qp.confirm).unwrap_or(false);
    let actor = body.actor.clone().unwrap_or_else(|| qp.actor.clone());
    let will_mutate = !dry_run && confirm;

    let mut ms = store.lock().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": format!("Lock error: {}", e)})),
        )
    })?;

    let records = ms.all().to_vec(); // clone to release the borrow before mutations
    let now_ts = chrono::Utc::now().timestamp();

    // Actor is mandatory: never scan records belonging to another actor.
    let candidates: Vec<_> = records
        .iter()
        .filter(|r| r.actor == actor)
        .filter(|r| r.expires_at.map_or(true, |exp| exp > now_ts))
        .collect();

    let tokens: Vec<_> = candidates.iter().map(|r| consolidate_tokens(r)).collect();

    // Build similarity edges under the type/priority guards, then close them
    // transitively so the result is a true partition.
    let n = candidates.len();
    let mut uf = UnionFind::new(n);
    for i in 0..n {
        for j in (i + 1)..n {
            if candidates[i].record_type != candidates[j].record_type {
                continue;
            }
            if (candidates[i].priority == "pinned") != (candidates[j].priority == "pinned") {
                continue;
            }
            if jaccard_similarity(&tokens[i], &tokens[j]) >= threshold {
                uf.union(i, j);
            }
        }
    }

    let mut clusters: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let root = uf.find(i);
        clusters.entry(root).or_default().push(i);
    }

    let mut roots: Vec<usize> = clusters.keys().copied().collect();
    roots.sort_unstable();
    let mut plan: Vec<(usize, Vec<usize>)> = Vec::new();
    for root in roots {
        let members = clusters.remove(&root).unwrap_or_default();
        if members.len() < 2 {
            continue;
        }
        let keep = *members
            .iter()
            .max_by(|&&a, &&b| {
                candidates[a]
                    .confidence
                    .partial_cmp(&candidates[b].confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| candidates[a].timestamp.cmp(&candidates[b].timestamp))
                    .then_with(|| {
                        candidates[a]
                            .evidence
                            .len()
                            .cmp(&candidates[b].evidence.len())
                    })
            })
            .unwrap();
        let drops: Vec<usize> = members.into_iter().filter(|&m| m != keep).collect();
        plan.push((keep, drops));
    }

    let mut archived = 0usize;
    let mut archived_ids: Vec<String> = Vec::new();
    let mut survivors: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    if will_mutate {
        for (keep, drops) in &plan {
            let keep_rec = candidates[*keep].clone();
            let drop_recs: Vec<crate::memory_record::MemoryRecord> =
                drops.iter().map(|&d| candidates[d].clone()).collect();

            // (1) Archive every non-survivor to the Cold Store BEFORE removing it.
            match archive.lock() {
                Ok(mut arc) => {
                    for rec in &drop_recs {
                        match arc.append(rec.clone()) {
                            Ok(()) => {
                                archived += 1;
                                archived_ids.push(rec.id.to_string());
                            }
                            Err(e) => errors.push(format!("archive {}: {}", rec.id, e)),
                        }
                    }
                }
                Err(e) => errors.push(format!("archive lock failed: {}", e)),
            }

            // (2) Survivor absorbs the cluster's provenance, then duplicates go.
            let mut survivor = keep_rec.clone();
            survivor.evidence.extend(drop_recs.iter().map(|r| r.id));
            if let Some(obj) = survivor.metadata.as_object_mut() {
                obj.insert(
                    "consolidated_from".to_string(),
                    serde_json::json!(
                        drop_recs
                            .iter()
                            .map(|r| r.id.to_string())
                            .collect::<Vec<_>>()
                    ),
                );
                obj.insert(
                    "consolidated_at".to_string(),
                    serde_json::json!(chrono::Utc::now().to_rfc3339()),
                );
            }
            // Re-seal the record: `MemoryStore::add` stores verbatim, so mutating
            // `evidence`/`metadata` in place would leave a stale SHA-256 integrity
            // hash on disk. Mirrors `MemoryStore::update_record`.
            survivor.integrity = Some(survivor.compute_hash());
            // `upsert` replaces in place and rewrites the backend, so the survivor lands as one
            // record on disk. The previous `delete_by_id` + `add` pair rebuilt every index twice
            // and left a second copy of the same id in the append-only file.
            if let Err(e) = ms.upsert(survivor) {
                errors.push(format!("reinsert survivor {}: {}", keep_rec.id, e));
            }
            survivors.push(keep_rec.id.to_string());

            // One bulk removal rather than a per-record loop: `delete_by_ids` purges the pending
            // write buffer and rewrites the backend, so a dropped duplicate cannot be read back
            // on the next restart while the Cold Store keeps its copy.
            let dropped: Vec<uuid::Uuid> = drop_recs.iter().map(|r| r.id).collect();
            if let Err(e) = ms.delete_by_ids(&dropped) {
                errors.push(format!("drop duplicates: {}", e));
            }
        }

        // (3) Journal the whole operation so the ids are attributable later.
        if !plan.is_empty() {
            let journal = crate::memory_record::MemoryRecord::new(
                crate::memory_record::MemoryType::Reflexion,
                actor.clone(),
                "consolidate".to_string(),
                format!("consolidated {} cluster(s)", plan.len()),
                serde_json::json!({
                    "kept": survivors.clone(),
                    "archived": archived_ids.clone(),
                    "threshold": threshold,
                    "errors": errors.clone(),
                }),
            );
            if let Err(e) = ms.add(journal) {
                eprintln!("[Consolidate] journal write failed: {}", e);
            }
        }
    }

    let duplicates_found: usize = plan.iter().map(|(_, d)| d.len()).sum();

    Ok(Json(serde_json::json!({
        "actor": actor,
        "threshold": threshold,
        "dry_run": dry_run,
        "confirm": confirm,
        "mutated": will_mutate,
        "candidate_records": n,
        "clusters_found": plan.len(),
        "duplicates_found": duplicates_found,
        "survivors": survivors,
        "archived": archived,
        "archived_ids": archived_ids,
        "errors": errors,
        "clusters": plan.iter().map(|(keep, drops)| serde_json::json!({
            "keep": candidates[*keep].id.to_string(),
            "record_type": format!("{:?}", candidates[*keep].record_type),
            "drop": drops.iter().map(|&d| candidates[d].id.to_string()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "note": if will_mutate {
            "Duplicates archived to the Cold Store and removed from the Hot Store. \
             Each survivor absorbed its cluster's ids into `evidence`."
        } else if !confirm {
            "Preview only. Pass {\"dry_run\": false, \"confirm\": true} in the body to execute."
        } else {
            "dry_run is still true — pass dry_run=false AND confirm=true to mutate."
        }
    })))
}

#[cfg(feature = "web-server")]
async fn handle_prometheus_metrics<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
) -> axum::response::Response<String> {
    let (total, by_type, actors, metered) = match store.lock() {
        Ok(ms) => {
            let records = ms.all();
            let total = records.len();
            let mut by_type: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            let mut actors: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for r in records {
                *by_type.entry(format!("{:?}", r.record_type)).or_insert(0) += 1;
                actors.insert(&r.actor);
            }
            (total, by_type, actors.len(), !load_api_keys().is_empty())
        }
        Err(_) => (0, std::collections::HashMap::new(), 0, false),
    };

    let mut lines = vec![
        "# HELP hipcortex_records_total Total memory records".to_string(),
        "# TYPE hipcortex_records_total gauge".to_string(),
        format!("hipcortex_records_total {}", total),
        "# HELP hipcortex_actors_total Unique actors".to_string(),
        "# TYPE hipcortex_actors_total gauge".to_string(),
        format!("hipcortex_actors_total {}", actors),
        "# HELP hipcortex_metering_enabled API key metering active".to_string(),
        "# TYPE hipcortex_metering_enabled gauge".to_string(),
        format!("hipcortex_metering_enabled {}", if metered { 1 } else { 0 }),
    ];
    for (t, count) in &by_type {
        lines.push(format!(
            "hipcortex_records_by_type{{type=\"{}\"}} {}",
            t, count
        ));
    }
    lines.push(String::new());

    axum::response::Response::builder()
        .header("Content-Type", "text/plain; version=0.0.4; charset=utf-8")
        .body(lines.join("\n"))
        .unwrap()
}

/// GET /graph/search?q=<text>&limit=<n>
/// Search symbolic graph nodes by label or property value (case-insensitive substring).
/// Returns matching nodes + their 1-hop neighbors for context.
/// Used by agents to query code structure without reading source files.
#[cfg(feature = "web-server")]
async fn handle_graph_search(
    store: Arc<Mutex<crate::symbolic_store::SymbolicStore<crate::symbolic_store::InMemoryGraph>>>,
    Query(params): Query<GraphSearchParams>,
) -> Json<serde_json::Value> {
    let q = params.q.unwrap_or_default().to_lowercase();
    let limit = params.limit.unwrap_or(10).min(50);

    if q.is_empty() {
        return Json(serde_json::json!({ "nodes": [], "total": 0, "query": "" }));
    }

    match store.lock() {
        Ok(ss) => {
            let (nodes, all_edges) = ss.export_graph();

            // Score nodes: label match scores 2, property value match scores 1
            let mut scored: Vec<(usize, crate::symbolic_store::SymbolicNode)> = nodes
                .iter()
                .filter_map(|n| {
                    let label_score = if n.label.to_lowercase().contains(&q) {
                        2usize
                    } else {
                        0
                    };
                    let prop_score =
                        n.properties.values().any(|v| v.to_lowercase().contains(&q)) as usize;
                    let score = label_score + prop_score;
                    if score > 0 {
                        Some((score, n.clone()))
                    } else {
                        None
                    }
                })
                .collect();

            scored.sort_by(|a, b| b.0.cmp(&a.0));
            scored.truncate(limit);

            let matching_ids: std::collections::HashSet<uuid::Uuid> =
                scored.iter().map(|(_, n)| n.id).collect();

            // Gather 1-hop neighbors of matching nodes
            let neighbor_ids: std::collections::HashSet<uuid::Uuid> = all_edges
                .iter()
                .filter_map(|e| {
                    if matching_ids.contains(&e.from) {
                        Some(e.to)
                    } else if matching_ids.contains(&e.to) {
                        Some(e.from)
                    } else {
                        None
                    }
                })
                .filter(|id| !matching_ids.contains(id))
                .take(limit * 2)
                .collect();

            let neighbor_nodes: Vec<serde_json::Value> = nodes
                .iter()
                .filter(|n| neighbor_ids.contains(&n.id))
                .map(|n| {
                    serde_json::json!({
                        "id": n.id.to_string(),
                        "label": n.label,
                        "properties": n.properties,
                        "match": false,
                    })
                })
                .collect();

            let matched: Vec<serde_json::Value> = scored
                .iter()
                .map(|(score, n)| {
                    serde_json::json!({
                        "id": n.id.to_string(),
                        "label": n.label,
                        "properties": n.properties,
                        "score": score,
                        "match": true,
                    })
                })
                .collect();

            let total = matched.len();
            let mut result_nodes = matched;
            result_nodes.extend(neighbor_nodes);

            Json(serde_json::json!({
                "nodes": result_nodes,
                "total": total,
                "query": q,
            }))
        }
        Err(e) => Json(serde_json::json!({
            "nodes": [],
            "total": 0,
            "query": q,
            "error": format!("Lock error: {}", e),
        })),
    }
}


/// Heuristic memory classification — no ML required.
/// Returns (record_type, priority, ttl_seconds, confidence, actor, action, tags)
#[cfg(feature = "web-server")]
fn classify_ingest(
    text: &str,
    actor_hint: Option<&str>,
    context_hint: Option<&str>,
) -> (
    String,
    String,
    Option<u64>,
    f32,
    String,
    String,
    Vec<String>,
) {
    let lower = text.to_lowercase();

    // ── record_type detection ─────────────────────────────────────────
    let record_type = if context_hint == Some("code") || contains_code_pattern(text) {
        "Procedural"
    } else if contains_any(
        &lower,
        &[
            "said",
            "told me",
            "asked me",
            "replied",
            "mentioned",
            "responded",
            "user:",
            "assistant:",
            "human:",
        ],
    ) {
        "Reflexion"
    } else if contains_any(
        &lower,
        &[
            "decided",
            "chose",
            "choosing",
            "selected",
            "going with",
            "will use",
            "adopted",
            "switched to",
            "we use",
            "use ",
            "using ",
        ],
    ) {
        "Symbolic"
    } else {
        "Temporal"
    };

    // ── priority detection ────────────────────────────────────────────
    let priority = if contains_any(
        &lower,
        &[
            "never ",
            "always ",
            "must ",
            "must not",
            "required",
            "constraint",
            "rule:",
            "policy:",
            "forbidden",
            "critical",
            "allerg",
        ],
    ) {
        "pinned"
    } else if contains_any(
        &lower,
        &[
            "decided",
            "chose",
            "selected",
            "confirmed",
            "approved",
            "deployed",
            "released",
            "launch",
        ],
    ) {
        "high"
    } else if contains_any(
        &lower,
        &[
            "maybe",
            "might ",
            "could ",
            "possibly",
            "not sure",
            "uncertain",
            "think ",
            "believe ",
        ],
    ) {
        "low"
    } else {
        "normal"
    };

    // ── TTL detection (working vs long-term memory) ───────────────────
    let ttl = if context_hint == Some("sensor") {
        Some(3600u64) // sensor data: 1 hour
    } else if priority == "pinned" || record_type == "Symbolic" {
        None // decisions + constraints: permanent
    } else if contains_any(
        &lower,
        &[
            "today",
            "tomorrow",
            "this morning",
            "tonight",
            "right now",
            "currently",
            "at the moment",
        ],
    ) {
        Some(86400u64) // today-specific: 24 hours
    } else if contains_any(
        &lower,
        &[
            "this week",
            "by friday",
            "by monday",
            "by wednesday",
            "by thursday",
            "by tuesday",
            "next week",
        ],
    ) {
        Some(604800u64) // week-specific: 7 days
    } else if record_type == "Reflexion" {
        Some(86400u64) // conversation: 24 hours
    } else if record_type == "Temporal" {
        Some(86400u64) // temporal default: 24 hours
    } else {
        None
    };

    // ── confidence detection ──────────────────────────────────────────
    let confidence = if contains_any(
        &lower,
        &[
            "maybe",
            "might",
            "possibly",
            "not sure",
            "uncertain",
            "think",
            "believe",
        ],
    ) {
        0.6f32
    } else if contains_any(
        &lower,
        &[
            "confirmed",
            "verified",
            "deployed",
            "released",
            "decided",
            "chose",
        ],
    ) {
        0.95f32
    } else {
        0.85f32
    };

    // ── actor extraction ──────────────────────────────────────────────
    let actor = if let Some(a) = actor_hint {
        a.to_string()
    } else {
        extract_actor(text)
    };

    // ── action extraction ─────────────────────────────────────────────
    let action = extract_action(&lower);

    // ── tag extraction ────────────────────────────────────────────────
    let tags = extract_tags(&lower, context_hint);

    (
        record_type.to_string(),
        priority.to_string(),
        ttl,
        confidence,
        actor,
        action,
        tags,
    )
}

#[cfg(feature = "web-server")]
fn contains_any(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| text.contains(p))
}

#[cfg(feature = "web-server")]
fn contains_code_pattern(text: &str) -> bool {
    text.contains("def ")
        || text.contains("fn ")
        || text.contains("class ")
        || text.contains("function ")
        || text.contains("import ")
        || text.contains("return ")
        || text.contains("```")
        || text.contains("//")
        || (text.contains("{") && text.contains("}"))
}

#[cfg(feature = "web-server")]
fn extract_actor(text: &str) -> String {
    // Pattern: First capitalized word followed by action verb = actor
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() >= 2 {
        let first = words[0];
        if first.len() > 1
            && first
                .chars()
                .next()
                .map(|c| c.is_uppercase())
                .unwrap_or(false)
        {
            let action_verbs = [
                "decided",
                "chose",
                "said",
                "told",
                "asked",
                "replied",
                "found",
                "created",
                "built",
                "deployed",
                "fixed",
                "updated",
                "switched",
                "selected",
                "approved",
                "confirmed",
                "mentioned",
            ];
            let second_lower = words[1].to_lowercase();
            if action_verbs.iter().any(|v| second_lower.starts_with(v)) {
                return first
                    .trim_matches(|c: char| !c.is_alphabetic())
                    .to_lowercase();
            }
        }
    }
    "default".to_string()
}

#[cfg(feature = "web-server")]
fn extract_action(lower: &str) -> String {
    let action_map = [
        ("decided", "decided"),
        ("chose", "decided"),
        ("selected", "decided"),
        ("said", "said"),
        ("told", "said"),
        ("mentioned", "said"),
        ("replied", "said"),
        ("fixed", "fixed"),
        ("resolved", "fixed"),
        ("deployed", "deployed"),
        ("created", "created"),
        ("built", "created"),
        ("implemented", "created"),
        ("found", "observed"),
        ("noticed", "observed"),
        ("detected", "observed"),
        ("constraint", "constraint"),
        ("must ", "constraint"),
        ("never ", "constraint"),
        ("updated", "updated"),
        ("changed", "updated"),
        ("switched", "updated"),
    ];
    for (pattern, action) in &action_map {
        if lower.contains(pattern) {
            return action.to_string();
        }
    }
    "noted".to_string()
}

#[cfg(feature = "web-server")]
fn extract_tags(lower: &str, context: Option<&str>) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(ctx) = context {
        tags.push(ctx.to_string());
    }

    let tag_map: &[(&[&str], &str)] = &[
        (
            &[
                "postgresql",
                "mysql",
                "sqlite",
                "mongodb",
                "redis",
                "database",
                "db ",
            ],
            "database",
        ),
        (
            &[
                "react", "vue", "angular", "svelte", "frontend", "css", "html",
            ],
            "frontend",
        ),
        (
            &[
                "fastapi", "django", "flask", "express", "backend", "api", "endpoint",
            ],
            "backend",
        ),
        (
            &[
                "auth", "jwt", "oauth", "login", "password", "token", "session",
            ],
            "auth",
        ),
        (
            &[
                "bug",
                "error",
                "crash",
                "exception",
                "fix",
                "broken",
                "failed",
            ],
            "bug",
        ),
        (
            &[
                "deploy",
                "deployment",
                "kubernetes",
                "docker",
                "k8s",
                "ci/cd",
            ],
            "infrastructure",
        ),
        (
            &["test", "testing", "pytest", "jest", "spec", "coverage"],
            "testing",
        ),
        (
            &["security", "vulnerability", "cve", "xss", "injection"],
            "security",
        ),
        (
            &["performance", "latency", "slow", "optimize", "cache"],
            "performance",
        ),
        (
            &["architecture", "design", "structure", "pattern"],
            "architecture",
        ),
        (&["meeting", "standup", "sprint", "planning"], "meeting"),
    ];

    for (patterns, tag) in tag_map {
        if patterns.iter().any(|p| lower.contains(p)) {
            tags.push(tag.to_string());
        }
    }
    tags.dedup();
    tags
}

/// POST /memory/ingest — zero-config smart memory ingest.
/// Classifies plain text automatically: record_type, priority, TTL, tags, actor.
/// Target UX: client.remember("text") with no memory architecture required.
#[cfg(feature = "web-server")]
async fn handle_ingest<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<IngestRequest>,
) -> Result<Json<IngestResponse>, (StatusCode, Json<IngestResponse>)> {
    let (record_type_str, priority, ttl, confidence, actor, action, tags) =
        classify_ingest(&req.text, req.actor.as_deref(), req.context.as_deref());

    let record_type = match record_type_str.as_str() {
        "Symbolic" => MemoryType::Symbolic,
        "Procedural" => MemoryType::Procedural,
        "Reflexion" => MemoryType::Reflexion,
        _ => MemoryType::Temporal,
    };

    let mut metadata = serde_json::json!({});
    if let Some(sid) = &req.session_id {
        if let serde_json::Value::Object(ref mut m) = metadata {
            m.insert("session_id".to_string(), serde_json::json!(sid));
        }
    }

    let mut record = MemoryRecord::new(
        record_type,
        actor.clone(),
        action.clone(),
        req.text.clone(),
        metadata,
    );
    record.confidence = confidence;
    record.source = Some("auto-ingest".to_string());
    record.priority = priority.clone();
    record.tags = tags.clone();
    if let Some(ttl_secs) = ttl {
        record.expires_at = Some((chrono::Utc::now().timestamp()) + ttl_secs as i64);
    }

    // Check contradiction
    let warning = store.try_lock().ok().and_then(|ms| {
        let existing = ms.find_by_actor(&actor);
        let new_words: std::collections::HashSet<&str> = req.text.split_whitespace().collect();
        let conflicts: Vec<serde_json::Value> = existing.iter().take(30)
            .filter_map(|r| {
                let old_words: std::collections::HashSet<&str> = r.target.split_whitespace().collect();
                if new_words.is_empty() || old_words.is_empty() || r.target == req.text { return None; }
                let overlap = new_words.intersection(&old_words).count();
                let ratio = overlap as f64 / new_words.len().max(old_words.len()) as f64;
                if ratio > 0.5 {
                    Some(serde_json::json!({"id": r.id.to_string(), "target": r.target, "overlap": (ratio*100.0) as u32}))
                } else { None }
            })
            .take(2)
            .collect();
        if conflicts.is_empty() { None } else { Some(serde_json::json!(conflicts)) }
    });

    let working_memory = ttl.is_some() && ttl.unwrap_or(0) <= 86400;
    let record_id = record.id.to_string();
    let rtype = format!("{:?}", record.record_type);

    match store.lock() {
        Ok(mut ms) => match ms.add(record.clone()) {
            Ok(_) => {
                // Auto-feed WorldModelEnhanced — non-blocking, best-effort
                if let Ok(mut wm) = world_model.try_write() {
                    let _ = wm.observe_transition(
                        record.actor.clone(),
                        record.action.clone(),
                        record.target.clone(),
                    );
                    if record.priority == "pinned" && record.record_type == MemoryType::Symbolic {
                        let _ = wm.add_causal_edge(record.actor.clone(), record.target.clone());
                    }
                }
                Ok(Json(IngestResponse {
                    record_id,
                    record_type: rtype,
                    priority,
                    tags,
                    ttl_seconds: ttl,
                    confidence,
                    actor,
                    action,
                    target: req.text,
                    working_memory,
                    warning,
                }))
            }
            Err(e) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(IngestResponse {
                    record_id: String::new(),
                    record_type: String::new(),
                    priority: String::new(),
                    tags: vec![],
                    ttl_seconds: None,
                    confidence: 0.0,
                    actor: String::new(),
                    action: String::new(),
                    target: req.text,
                    working_memory: false,
                    warning: Some(serde_json::json!({"error": e.to_string()})),
                }),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(IngestResponse {
                record_id: String::new(),
                record_type: String::new(),
                priority: String::new(),
                tags: vec![],
                ttl_seconds: None,
                confidence: 0.0,
                actor: String::new(),
                action: String::new(),
                target: req.text,
                working_memory: false,
                warning: Some(serde_json::json!({"error": format!("Lock error: {}", e)})),
            }),
        )),
    }
}

/// Every alias accepted by [`parse_record_type_alias`], used to build error messages.
#[cfg(feature = "web-server")]
const RECORD_TYPE_ALIASES: &[&str] = &[
    "Temporal", "Episodic", "ShortTerm", "Working", "Symbolic", "Semantic", "LongTerm",
    "Procedural", "Reflexion", "Reflexive", "Perception", "Perceptual", "Goal", "Skill",
    "Belief", "Decision", "Intent", "Receipt", "Law", "Policy",
];

/// Map a caller-supplied record-type alias onto a [`crate::memory_record::MemoryType`].
///
/// Returns `Err(offending_value)` for unrecognised input. The previous version
/// ended with `_ => MemoryType::Temporal`, so a typo such as `"Symbolik"` was
/// silently accepted as a 24-hour decaying Temporal record — the caller saw a
/// success response for a record that was not the type they asked for and would
/// not survive the day.
///
/// Matching is case-insensitive and trims surrounding whitespace, so this is
/// strictly more permissive than before for every valid alias.
#[cfg(feature = "web-server")]
fn parse_record_type_alias(s: Option<&str>) -> Result<crate::memory_record::MemoryType, String> {
    use crate::memory_record::MemoryType;
    let raw = s.map(|v| v.trim()).unwrap_or("Temporal");
    let normalized = raw.to_lowercase();
    let t = match normalized.as_str() {
        // An omitted (or empty) field legitimately defaults to Temporal.
        "" | "temporal" | "episodic" | "shortterm" | "short_term" | "working" => MemoryType::Temporal,
        "symbolic" | "semantic" | "longterm" | "long_term" => MemoryType::Symbolic,
        "procedural" => MemoryType::Procedural,
        "reflexion" | "reflexive" | "reflection" => MemoryType::Reflexion,
        "perception" | "perceptual" => MemoryType::Perception,
        "goal" => MemoryType::Goal,
        "skill" => MemoryType::Skill,
        "belief" => MemoryType::Belief,
        "decision" => MemoryType::Decision,
        "intent" => MemoryType::Intent,
        "receipt" => MemoryType::Receipt,
        "law" => MemoryType::Law,
        "policy" => MemoryType::Policy,
        _ => return Err(raw.to_string()),
    };
    Ok(t)
}

#[cfg(feature = "web-server")]
async fn handle_add_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    archive_store: Arc<Mutex<ArchiveStore>>,
    symbolic_store: Arc<Mutex<SymbolicStore<InMemoryGraph>>>,
    tx_log: Option<Arc<TxLog>>,
    calibration: Arc<CalibrationTracker>,
    req: AddMemoryRequest,
) -> Result<Json<AddMemoryResponse>, (StatusCode, Json<AddMemoryResponse>)> {
    // Safety: classify free-text target/action before mutation
    {
        let ctx = format!("{} {} {}", req.actor, req.action, req.target);
        if let Ok(mut guard) = crate::safety_guardrail::SAFETY_GUARDRAIL.lock() {
            if let Err(reason) = guard.check_precondition(&ctx) {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(AddMemoryResponse {
                        success: false,
                        record_id: None,
                        error: Some(reason),
                        warning: None,
                    }),
                ));
            }
        }
    }

    let record_type = match parse_record_type_alias(req.record_type.as_deref()) {
        Ok(t) => t,
        Err(bad) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(AddMemoryResponse {
                    success: false,
                    record_id: None,
                    error: Some(format!(
                        "unknown record_type {:?}; valid values: {}",
                        bad,
                        RECORD_TYPE_ALIASES.join(", ")
                    )),
                    warning: Some(serde_json::json!({
                        "valid_record_types": RECORD_TYPE_ALIASES,
                        "reason": "record_type was previously coerced to Temporal on unrecognised input"
                    })),
                }),
            ));
        }
    };

    // AcceptReceipt adapter: env Temporal observations must use POST /intent/receipt.
    // Returning 400 with redirect advice enforces the seam at the API boundary.
    if matches!(record_type, crate::memory_record::MemoryType::Temporal) {
        if let Some(ref iid) = req.intent_id {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(AddMemoryResponse {
                    success: false,
                    record_id: None,
                    error: Some(format!(
                        "Env observations must use POST /intent/receipt (intent_id={iid} detected). \
                         See docs/harness.md#grounding-seam."
                    )),
                    warning: Some(serde_json::json!({
                        "redirect": "/intent/receipt",
                        "intent_id": iid,
                        "reason": "AcceptReceipt is the only valid path for env Temporal records"
                    })),
                }),
            ));
        }
    }

    let actor_name = req.actor.clone();
    let mut record = MemoryRecord::new(
        record_type,
        req.actor,
        req.action,
        req.target,
        req.metadata.unwrap_or_else(|| serde_json::json!({})),
    );
    if let Some(ttl) = req.ttl_seconds {
        record.expires_at = Some((chrono::Utc::now().timestamp()) + ttl as i64);
    }
    // Set confidence and source if provided
    if let Some(conf) = req.confidence {
        record.confidence = conf.clamp(0.0, 1.0);
    }
    if let Some(src) = req.source {
        record.source = Some(src);
    }
    if !req.tags.is_empty() {
        record.tags = req.tags;
    }
    if req.priority != "normal" {
        record.priority = req.priority;
    }

    // P0.3 — Store decay config in metadata for TemporalIndexer pickup
    if req.decay_factor.is_some() || req.decay_half_life_secs.is_some() {
        if let serde_json::Value::Object(ref mut map) = record.metadata {
            if let Some(df) = req.decay_factor {
                map.insert(
                    "decay_factor".to_string(),
                    serde_json::json!(df.clamp(0.0, 2.0)),
                );
            }
            if let Some(hl) = req.decay_half_life_secs {
                map.insert("decay_half_life_secs".to_string(), serde_json::json!(hl));
            }
        }
    }

    match store.lock() {
        Ok(mut ms) => {
            // Actor memory quota check (env var HIPCORTEX_ACTOR_MAX_RECORDS, default: unlimited)
            // Done inside the same lock to avoid TOCTOU and double-lock issues.
            if let Ok(max_str) = std::env::var("HIPCORTEX_ACTOR_MAX_RECORDS") {
                if let Ok(max) = max_str.parse::<usize>() {
                    let actor_count = ms.find_by_actor(&actor_name).len();
                    if actor_count >= max {
                        return Err((
                            StatusCode::from_u16(429).unwrap(),
                            Json(AddMemoryResponse {
                                success: false,
                                record_id: None,
                                error: Some(format!(
                                    "Actor '{}' has reached max {} records. Use GDPR forget to clear.",
                                    actor_name, max
                                )),
                                warning: None,
                            }),
                        ));
                    }
                }
            }

            // P0.2 — Sync contradiction check: keyword overlap with existing same-actor records
            let contradiction_warning: Option<serde_json::Value> = {
                let existing = ms.find_by_actor(&record.actor);
                let new_words: std::collections::HashSet<&str> =
                    record.target.split_whitespace().collect();
                let mut conflicts: Vec<serde_json::Value> = Vec::new();
                for existing_rec in existing.iter().take(50) {
                    if existing_rec.id == record.id {
                        continue;
                    }
                    let old_words: std::collections::HashSet<&str> =
                        existing_rec.target.split_whitespace().collect();
                    if new_words.is_empty() || old_words.is_empty() {
                        continue;
                    }
                    let overlap = new_words.intersection(&old_words).count();
                    let overlap_ratio =
                        overlap as f64 / new_words.len().max(old_words.len()) as f64;
                    // High overlap + different content = possible contradiction
                    if overlap_ratio > 0.5 && existing_rec.target != record.target {
                        conflicts.push(serde_json::json!({
                            "id": existing_rec.id.to_string(),
                            "action": existing_rec.action,
                            "target": existing_rec.target,
                            "overlap_ratio": (overlap_ratio * 100.0) as u32
                        }));
                        if conflicts.len() >= 3 {
                            break;
                        }
                    }
                }
                if conflicts.is_empty() {
                    None
                } else {
                    Some(serde_json::json!(conflicts))
                }
            };

            match ms.add(record.clone()) {
                Ok(_) => {
                    // TxLog append + auto-consolidation trigger (non-blocking, best-effort)
                    if let Some(ref log) = tx_log {
                        log.append(
                            crate::tx_log::TxKind::MemoryAdd,
                            vec![record.id],
                            &record.actor,
                        );
                        // HC-KV-001 fix: operator-configured capacity /
                        // threshold / auto-toggle (env), defaults unchanged.
                        let config = ConsolidationConfig::from_env();
                        let should_consolidate =
                            config.should_auto_consolidate(ms.record_count());
                        if should_consolidate {
                            let store2 = store.clone();
                            let arc2 = archive_store.clone();
                            let sym2 = symbolic_store.clone();
                            let log2 = log.clone();
                            let cfg = config.clone();
                            tokio::task::spawn_blocking(move || {
                                if let (Ok(mut ms), Ok(mut arc), Ok(mut sym)) =
                                    (store2.lock(), arc2.lock(), sym2.lock())
                                {
                                    let _ = consolidate(&mut ms, &mut arc, &mut sym, &log2, &cfg);
                                }
                            });
                        }
                    }
                    // Auto-feed WorldModelEnhanced — non-blocking (try_write), best-effort
                    // A failed lock acquisition simply skips the feed without blocking the request
                    if let Ok(mut wm) = world_model.try_write() {
                        let _ = wm.observe_transition(
                            record.actor.clone(),
                            record.action.clone(),
                            record.target.clone(),
                        );
                        // Register causal edge for any Symbolic record OR any pinned record.
                        // Symbolic = intentional decision (feeds causal reasoning regardless of priority).
                        // Pinned = explicitly important (feeds causal reasoning regardless of type).
                        if record.record_type == MemoryType::Symbolic || record.priority == "pinned"
                        {
                            let _ = wm.add_causal_edge(record.actor.clone(), record.target.clone());
                        }
                    }
                    // P0.4 — fire webhook (best-effort, non-blocking)
                    fire_webhook(
                        "memory.added",
                        serde_json::json!({
                            "id": record.id.to_string(),
                            "actor": record.actor,
                            "action": record.action,
                            "target": record.target,
                        }),
                    );
                    {
                        let pressure =
                            compute_pressure(&ms, &ConsolidationConfig::from_env());
                        calibration.update_from_store(&ms, pressure, 0);
                    }
                    Ok(Json(AddMemoryResponse {
                        success: true,
                        record_id: Some(record.id.to_string()),
                        error: None,
                        warning: contradiction_warning,
                    }))
                }
                Err(e) => Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(AddMemoryResponse {
                        success: false,
                        record_id: None,
                        error: Some(e.to_string()),
                        warning: None,
                    }),
                )),
            }
        }
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(AddMemoryResponse {
                success: false,
                record_id: None,
                error: Some(format!("Lock error: {}", e)),
                warning: None,
            }),
        )),
    }
}

#[cfg(feature = "web-server")]
async fn handle_query_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    params: QueryMemoryParams,
) -> Result<Json<QueryMemoryResponse>, (StatusCode, Json<QueryMemoryResponse>)> {
    match store.lock() {
        Ok(store) => {
            let all_records = store.all();
            let mut filtered_records = all_records.iter().collect::<Vec<_>>();

            // Apply filters
            // Multi-actor filter takes precedence over single actor
            if let Some(actors_str) = &params.actors {
                let actor_list: Vec<&str> = actors_str.split(',').map(|a| a.trim()).collect();
                filtered_records.retain(|r| actor_list.contains(&r.actor.as_str()));
            } else if let Some(actor) = &params.actor {
                filtered_records.retain(|r| r.actor == *actor);
            }
            // Exclude quarantined unless explicitly requested
            let include_quarantined = params.include_quarantined.as_deref() == Some("true");
            if !include_quarantined {
                filtered_records.retain(|r| r.status != "quarantine");
            }
            if let Some(action) = &params.action {
                filtered_records.retain(|r| r.action == *action);
            }
            if let Some(record_type) = &params.record_type {
                // Same authority as the write path (`POST /memory/add`, `POST /memory/bulk`).
                // This block used to hold its own five-name, case-sensitive list, which made
                // `GET /memory/query?record_type=Goal` a 400 for a record that
                // `POST /memory/add` had just accepted with `record_type: "Goal"`, and even
                // rejected `Semantic` — a documented alias. One vocabulary, one parser;
                // no third hand-maintained record-type list.
                let target_type = match parse_record_type_alias(Some(record_type.as_str())) {
                    Ok(t) => t,
                    Err(_bad) => {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            Json(QueryMemoryResponse {
                                records: vec![],
                                total: 0,
                            }),
                        ))
                    }
                };
                filtered_records.retain(|r| r.record_type == target_type);
            }

            // Exclude records past their TTL (unless ?include_expired=true for debugging)
            let now_ts = chrono::Utc::now().timestamp();
            let include_expired = params.include_expired.as_deref() == Some("true");
            if !include_expired {
                filtered_records.retain(|r| r.expires_at.map_or(true, |exp| exp > now_ts));
            }

            // Filter by tags (any match)
            if let Some(tags_str) = &params.tags {
                let tag_list: Vec<&str> = tags_str.split(',').map(|t| t.trim()).collect();
                filtered_records
                    .retain(|r| tag_list.iter().any(|t| r.tags.contains(&t.to_string())));
            }
            // Filter by priority
            if let Some(priority) = &params.priority {
                filtered_records.retain(|r| &r.priority == priority);
            }
            // Filter by as_of timestamp (time-travel query)
            if let Some(as_of_str) = &params.as_of {
                if let Ok(as_of_ts) = chrono::DateTime::parse_from_rfc3339(as_of_str) {
                    let as_of_utc = as_of_ts.with_timezone(&chrono::Utc);
                    filtered_records.retain(|r| r.timestamp <= as_of_utc);
                }
            }

            // Sort by timestamp descending (newest first) before applying limit
            filtered_records.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));

            // Apply limit
            let limit = params.limit.unwrap_or(100);
            filtered_records.truncate(limit);

            let response_records = filtered_records
                .into_iter()
                .map(|r| MemoryRecordResponse {
                    id: r.id.to_string(),
                    record_type: format!("{:?}", r.record_type),
                    timestamp: r.timestamp.to_rfc3339(),
                    actor: r.actor.clone(),
                    action: r.action.clone(),
                    target: r.target.clone(),
                    metadata: r.metadata.clone(),
                    integrity: r.integrity.clone(),
                    confidence: r.confidence,
                    source: r.source.clone(),
                    priority: r.priority.clone(),
                    tags: r.tags.clone(),
                    version: r.version,
                    status: r.status.clone(),
                    expires_at: r.expires_at,
                })
                .collect::<Vec<_>>();

            Ok(Json(QueryMemoryResponse {
                total: response_records.len(),
                records: response_records,
            }))
        }
        Err(_e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(QueryMemoryResponse {
                records: vec![],
                total: 0,
            }),
        )),
    }
}

#[cfg(feature = "web-server")]
async fn handle_forget_actor<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    symbolic_store: Arc<
        Mutex<crate::symbolic_store::SymbolicStore<crate::symbolic_store::InMemoryGraph>>,
    >,
    actor: String,
) -> Result<Json<ForgetActorResponse>, (StatusCode, Json<ForgetActorResponse>)> {
    // Check regulatory hold — GDPR forget blocked if hold is active
    if let Ok(holds) = REGULATORY_HOLDS.lock() {
        if holds.iter().any(|h| h.actor == actor) {
            return Err((
                StatusCode::FORBIDDEN,
                Json(ForgetActorResponse {
                    success: false,
                    actor,
                    records_deleted: 0,
                    symbolic_nodes_deleted: 0,
                    error: Some("Regulatory hold active — GDPR forget blocked. Release hold first via DELETE /regulatory/hold/:actor".to_string()),
                    deleted_ids: vec![],
                }),
            ));
        }
    }

    // Erase from temporal/procedural/reflexion memory store.
    //
    // Ordering matters: snapshot the victim ids and journal the erasure *before*
    // the delete, so the operation is attributable even if the process dies
    // mid-erasure. The journal record is written under the actor "gdpr-erasure"
    // (never the erased actor) so it survives the erasure it describes.
    let (records_deleted, deleted_ids) = match memory_store.lock() {
        Ok(mut ms) => {
            let victims: Vec<String> = ms
                .find_by_actor(&actor)
                .iter()
                .map(|r| r.id.to_string())
                .collect();

            let journal = crate::memory_record::MemoryRecord::new(
                crate::memory_record::MemoryType::Reflexion,
                "gdpr-erasure".to_string(),
                "forget_actor".to_string(),
                format!("erased {} record(s) for actor {}", victims.len(), actor),
                serde_json::json!({
                    "erased_actor": actor,
                    "deleted_ids": victims,
                }),
            );
            if let Err(e) = ms.add(journal) {
                eprintln!("[GDPR] erasure journal write failed for actor {}: {}", actor, e);
            }

            match ms.delete_by_actor(&actor) {
                Ok(ids) => (ids.len(), victims),
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ForgetActorResponse {
                            success: false,
                            actor,
                            records_deleted: 0,
                            symbolic_nodes_deleted: 0,
                            error: Some(e.to_string()),
                            deleted_ids: vec![],
                        }),
                    ))
                }
            }
        }
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ForgetActorResponse {
                    success: false,
                    actor,
                    records_deleted: 0,
                    symbolic_nodes_deleted: 0,
                    error: Some(format!("Lock error: {}", e)),
                    deleted_ids: vec![],
                }),
            ))
        }
    };

    // Delete matching symbolic graph nodes (nodes whose "actor" property equals the actor)
    let symbolic_nodes_deleted = match symbolic_store.lock() {
        Ok(mut ss) => {
            let nodes = ss.find_by_property("actor", &actor);
            let count = nodes.len();
            for node in nodes {
                ss.remove_node(node.id);
            }
            count
        }
        Err(_) => 0, // Best-effort: don't fail the request if symbolic lock fails
    };

    // P0.4 — fire webhook for bulk delete event
    fire_webhook(
        "memory.deleted",
        serde_json::json!({
            "actor": actor,
            "records_deleted": records_deleted,
            "symbolic_nodes_deleted": symbolic_nodes_deleted,
            "deleted_ids": deleted_ids,
        }),
    );

    Ok(Json(ForgetActorResponse {
        success: true,
        actor,
        records_deleted,
        symbolic_nodes_deleted,
        error: None,
        deleted_ids,
    }))
}

/// POST /v1/actor/merge — move all records from source actor to target actor (MOVE semantics).
#[cfg(feature = "web-server")]
async fn handle_actor_merge<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    Json(req): Json<ActorMergeRequest>,
) -> Json<ActorMergeResponse> {
    let source = req.source.trim().to_string();
    let target = req.target.trim().to_string();

    if source.is_empty() || target.is_empty() {
        return Json(ActorMergeResponse {
            ok: false,
            source,
            target,
            moved: 0,
            error: Some("source and target must be non-empty".to_string()),
        });
    }
    if source == target {
        return Json(ActorMergeResponse {
            ok: true,
            source,
            target,
            moved: 0,
            error: None,
        });
    }

    match memory_store.lock() {
        Ok(mut ms) => {
            let to_move: Vec<crate::memory_record::MemoryRecord> = ms
                .find_by_actor(&source)
                .iter()
                .map(|r| {
                    let mut rec = (*r).clone();
                    rec.actor = target.clone();
                    rec
                })
                .collect();
            let moved = to_move.len();
            for rec in to_move {
                if let Err(e) = ms.add(rec) {
                    return Json(ActorMergeResponse {
                        ok: false,
                        source,
                        target,
                        moved: 0,
                        error: Some(e.to_string()),
                    });
                }
            }
            let _ = ms.delete_by_actor(&source);
            Json(ActorMergeResponse {
                ok: true,
                source,
                target,
                moved,
                error: None,
            })
        }
        Err(e) => Json(ActorMergeResponse {
            ok: false,
            source,
            target,
            moved: 0,
            error: Some(format!("lock error: {}", e)),
        }),
    }
}

/// POST /webhooks — register a new webhook URL
#[cfg(feature = "web-server")]
async fn handle_register_webhook(
    Json(req): Json<RegisterWebhookRequest>,
) -> Json<RegisterWebhookResponse> {
    let id = uuid::Uuid::new_v4().to_string();
    let reg = WebhookRegistration {
        id: id.clone(),
        url: req.url.clone(),
        events: req.events.clone(),
    };
    if let Ok(mut hooks) = WEBHOOKS.lock() {
        hooks.push(reg);
    }
    Json(RegisterWebhookResponse {
        id,
        url: req.url,
        events: req.events,
    })
}

/// DELETE /webhooks/:id — remove a webhook registration
#[cfg(feature = "web-server")]
async fn handle_delete_webhook(Path(id): Path<String>) -> StatusCode {
    if let Ok(mut hooks) = WEBHOOKS.lock() {
        let before = hooks.len();
        hooks.retain(|h| h.id != id);
        if hooks.len() < before {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::NOT_FOUND
        }
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

/// DELETE /memory/:id — delete a single memory record by UUID
#[cfg(feature = "web-server")]
async fn handle_delete_memory<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let uuid = uuid::Uuid::parse_str(&id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"success": false, "error": "invalid UUID"})),
        )
    })?;

    let mut ms = memory_store.lock().map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
        )
    })?;

    if ms.delete_by_id(uuid) {
        Ok(Json(serde_json::json!({"success": true})))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"success": false, "error": "not found"})),
        ))
    }
}

/// GET /webhooks — list all registered webhooks
#[cfg(feature = "web-server")]
async fn handle_list_webhooks() -> Json<serde_json::Value> {
    let hooks = WEBHOOKS.lock().map(|h| h.clone()).unwrap_or_default();
    let total = hooks.len();
    Json(serde_json::json!({"webhooks": hooks, "total": total}))
}

// ── G5: quarantine / restore ──────────────────────────────────────────────────

/// POST /memory/quarantine/:id — move a record to quarantine status.
/// Quarantined records are excluded from search/query by default.
#[cfg(feature = "web-server")]
async fn handle_quarantine_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    id_str: String,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = match uuid::Uuid::parse_str(&id_str) {
        Ok(u) => u,
        Err(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"success": false, "error": "invalid UUID"})),
            ))
        }
    };
    match store.lock() {
        Ok(mut ms) => match ms.set_status(id, "quarantine") {
            Ok(_) => Ok(Json(
                serde_json::json!({"success": true, "id": id_str, "status": "quarantine"}),
            )),
            Err(e) => Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": e.to_string()})),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("Lock error: {}", e)})),
        )),
    }
}

/// POST /memory/restore/:id — restore a quarantined record to active status.
#[cfg(feature = "web-server")]
async fn handle_restore_memory<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    id_str: String,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = match uuid::Uuid::parse_str(&id_str) {
        Ok(u) => u,
        Err(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"success": false, "error": "invalid UUID"})),
            ))
        }
    };
    match store.lock() {
        Ok(mut ms) => match ms.set_status(id, "active") {
            Ok(_) => Ok(Json(
                serde_json::json!({"success": true, "id": id_str, "status": "active"}),
            )),
            Err(e) => Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": e.to_string()})),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("Lock error: {}", e)})),
        )),
    }
}

// ── G8: corroborate / contradict ─────────────────────────────────────────────

/// POST /memory/corroborate/:id — increase confidence by 0.10 (max 1.0).
#[cfg(feature = "web-server")]
async fn handle_corroborate<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    id_str: String,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = match uuid::Uuid::parse_str(&id_str) {
        Ok(u) => u,
        Err(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"success": false, "error": "invalid UUID"})),
            ))
        }
    };
    match store.lock() {
        Ok(mut ms) => match ms.corroborate(id) {
            Ok((before, after)) => Ok(Json(serde_json::json!({
                "success": true, "id": id_str,
                "confidence_before": before, "confidence_after": after
            }))),
            Err(e) => Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": e.to_string()})),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("Lock error: {}", e)})),
        )),
    }
}

/// POST /memory/contradict/:id — decrease confidence by 0.15. Auto-quarantines if < 0.30.
#[cfg(feature = "web-server")]
async fn handle_contradict<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    id_str: String,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = match uuid::Uuid::parse_str(&id_str) {
        Ok(u) => u,
        Err(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"success": false, "error": "invalid UUID"})),
            ))
        }
    };
    match store.lock() {
        Ok(mut ms) => match ms.contradict(id) {
            Ok((before, after, quarantined)) => Ok(Json(serde_json::json!({
                "success": true, "id": id_str,
                "confidence_before": before, "confidence_after": after,
                "quarantined": quarantined
            }))),
            Err(e) => Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"success": false, "error": e.to_string()})),
            )),
        },
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"success": false, "error": format!("Lock error: {}", e)})),
        )),
    }
}

// ── G13: /memory/context — formatted LLM prompt context ──────────────────────

#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
struct ContextRequest {
    query: String,
    actor: Option<String>,
    limit: Option<usize>,
    max_tokens: Option<usize>,
    /// hckv.2: secret-class records excluded unless explicitly true.
    include_secret: Option<bool>,
    /// hckv.3-status: superseded records excluded unless explicitly true.
    include_superseded: Option<bool>,
    format: Option<String>, // "markdown" (default) | "plain" | "xml"
}

/// GET /memory/live_beliefs?actor=&limit= — unified beliefs surface per unified-beliefs-surface spec.
/// Merges symbolic facts (incl. graph search / code KG) + current hypotheses (from Aureus/HypGraph) +
/// world state/preds + intel (self health, coherence, pinned) using existing queries/stores. Simple impl.
#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
struct LiveBeliefsParams {
    actor: Option<String>,
    limit: Option<usize>,
}

#[cfg(feature = "web-server")]
#[derive(serde::Serialize)]
struct ContextResponse {
    context: String,
    record_count: usize,
    estimated_tokens: usize,
}

/// POST /memory/context — search memory and return a formatted context block
/// ready to inject into an LLM prompt. Zero LLM calls — pure formatting.
#[cfg(feature = "web-server")]
async fn handle_memory_context<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    Json(req): Json<ContextRequest>,
) -> Result<Json<ContextResponse>, (StatusCode, Json<ContextResponse>)> {
    let limit = req.limit.unwrap_or(10).min(50);
    let now_ts = chrono::Utc::now().timestamp();
    match store.lock() {
        Ok(ms) => {
            // HC-KV-001 fix: actor filter inside the search, before the
            // limit truncates. Global search + retain afterwards let other
            // actors' pinned records consume the whole limit.
            let mut results = ms.search_semantic_for_actor_with_options(
                req.actor.as_deref(),
                None,
                &req.query,
                limit,
                false,
                req.include_secret.unwrap_or(false),
                req.include_superseded.unwrap_or(false),
            );
            // Exclude expired
            results.retain(|(r, _)| r.expires_at.map_or(true, |exp| exp > now_ts));
            let record_count = results.len();
            let fmt = req.format.as_deref().unwrap_or("markdown");
            let lines: Vec<String> = results.iter().map(|(r, score)| {
                // hckv.3-status: absent-slot records render as an explicit
                // marker generated from metadata; governing rules and
                // explicitly-included superseded records carry a status
                // label. Assembly-side semantics, not caller prompt text.
                let text = match crate::memory_store::absent_slot_marker(r) {
                    Some(marker) => marker,
                    None => match crate::memory_store::status_label(r) {
                        Some(label) => format!("{}{}", label, r.target),
                        None => r.target.clone(),
                    },
                };
                match fmt {
                    "xml" => format!("  <memory score=\"{:.2}\" confidence=\"{:.2}\" source=\"{}\">[{}] {}</memory>",
                        score, r.confidence, r.source.as_deref().unwrap_or("unknown"), r.action, text),
                    "plain" => format!("- [{}] {} (confidence: {:.0}%)",
                        r.action, text, r.confidence * 100.0),
                    _ => format!("- **[{}]** {} *(confidence: {:.0}%, source: {})*",
                        r.action, text, r.confidence * 100.0,
                        r.source.as_deref().unwrap_or("unknown")),
                }
            }).collect();
            let context = if lines.is_empty() {
                "No relevant memories found.".to_string()
            } else {
                match fmt {
                    "xml" => format!("<memories>\n{}\n</memories>", lines.join("\n")),
                    _ => format!("Relevant memories:\n{}", lines.join("\n")),
                }
            };
            // Truncate by max_tokens if requested (1 token ≈ 4 chars)
            let context = if let Some(max_tok) = req.max_tokens {
                let max_chars = max_tok * 4;
                if context.len() > max_chars {
                    context[..max_chars].to_string()
                } else {
                    context
                }
            } else {
                context
            };
            let estimated_tokens = context.len() / 4;
            Ok(Json(ContextResponse {
                context,
                record_count,
                estimated_tokens,
            }))
        }
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ContextResponse {
                context: format!("Error: {}", e),
                record_count: 0,
                estimated_tokens: 0,
            }),
        )),
    }
}

/// GET /memory/live_beliefs — unified live beliefs surface (surgical, simple queries on existing stores).
/// Merges: symbolic_facts (from export + graph search style for code KG), current_hypotheses (Aureus top_hypotheses),
/// world_state (states/entities/transitions), intel (self health + coherence + pinned memories).
/// Actor scoped, limited. Used as default first call in proactive harness (see benchmarks + spec).
#[cfg(feature = "web-server")]
async fn handle_memory_live_beliefs<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    symbolic_store: Arc<Mutex<SymbolicStore<InMemoryGraph>>>,
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    aureus: Arc<Mutex<AureusBridge>>,
    self_model: Arc<SelfModel>,
    coherence: Arc<CoherenceChecker>,
    Query(params): Query<LiveBeliefsParams>,
) -> Json<serde_json::Value> {
    let limit = params.limit.unwrap_or(5).min(20);
    let actor = params.actor.clone();

    // 1. Symbolic facts (reuse export_graph logic from handle_graph_search / graph routes)
    let symbolic_facts = match symbolic_store.lock() {
        Ok(ss) => {
            let (all_nodes, all_edges) = ss.export_graph();
            let node_count = all_nodes.len();
            let edge_count = all_edges.len();
            let limited_nodes: Vec<_> = all_nodes
                .into_iter()
                .take(limit)
                .map(|n| {
                    serde_json::json!({
                        "id": n.id.to_string(),
                        "label": n.label,
                        "properties": n.properties,
                    })
                })
                .collect();
            let limited_edges: Vec<_> = all_edges
                .into_iter()
                .take(limit)
                .map(|e| {
                    serde_json::json!({
                        "from": e.from.to_string(),
                        "to": e.to.to_string(),
                        "relation": e.relation,
                    })
                })
                .collect();
            serde_json::json!({ "nodes": limited_nodes, "edges": limited_edges, "total_nodes": node_count, "total_edges": edge_count })
        }
        Err(_) => serde_json::json!({ "nodes": [], "edges": [], "error": "lock" }),
    };
    // code KG enhancement (per unified-beliefs-surface spec + tasks 2.3): include search_code style facts for symbols/files
    let code_facts: Vec<_> = match symbolic_store.lock() {
        Ok(ss) => {
            let (all_nodes, _) = ss.export_graph();
            all_nodes.into_iter().filter(|n| n.label.contains("::") || n.label.ends_with(".rs") || n.properties.get("kind").map(|k| k.as_str()).map_or(false, |k| matches!(k, "function" | "struct" | "module"))).take(5).map(|n| serde_json::json!({"id": n.id.to_string(), "label": n.label, "props": n.properties})).collect()
        }
        _ => vec![],
    };

    // 2. Current hypotheses (direct from AureusBridge existing query)
    let current_hypotheses = match aureus.lock() {
        Ok(au) => {
            let hyps = au.top_hypotheses(limit);
            let items: Vec<_> = hyps
                .into_iter()
                .map(|h| {
                    serde_json::json!({
                        "text": h.text,
                        "confidence": h.confidence,
                        "evidence": h.evidence,
                    })
                })
                .collect();
            serde_json::json!({ "top": items, "count": au.hypothesis_count(), "loops": au.loops_run() })
        }
        Err(e) => serde_json::json!({ "top": [], "error": format!("lock: {}", e) }),
    };

    // 3. World state/preds (using existing WorldModelEnhanced queries like handle_*)
    let world_state = match world_model.read() {
        Ok(wm) => {
            let states = wm.get_states();
            let ents = wm.list_entities().unwrap_or_default();
            let trans = wm.transition_count();
            serde_json::json!({
                "states": states,
                "tracked_entities": ents.len(),
                "total_transitions": trans,
                "sample_entities": ents.into_iter().take(3).collect::<Vec<_>>(),
            })
        }
        Err(e) => serde_json::json!({ "error": format!("lock: {}", e) }),
    };

    // 4. Intel: self + coherence + pinned (pinned from memory like other queries)
    let intel_self = match self_model.is_healthy() {
        Ok(h) => serde_json::json!({ "healthy": h }),
        Err(e) => serde_json::json!({ "healthy": false, "error": e }),
    };
    let intel_coherence = match coherence.check_consistency() {
        Ok(reps) => serde_json::json!({ "inconsistencies": reps.len() }),
        Err(e) => serde_json::json!({ "inconsistencies": 0, "error": e }),
    };
    let pinned = match memory_store.lock() {
        Ok(ms) => {
            let all = ms.all();
            let mut filtered: Vec<_> = all
                .into_iter()
                .filter(|r| {
                    r.priority == "pinned" && actor.as_ref().map_or(true, |a| &r.actor == a)
                })
                .collect();
            filtered.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
            filtered.truncate(limit);
            filtered
                .into_iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id.to_string(),
                        "action": r.action,
                        "target": r.target,
                        "confidence": r.confidence,
                    })
                })
                .collect()
        }
        Err(_) => vec![],
    };

    let summary = format!(
        "Live beliefs: {} symbolic nodes/edges, {} hyps ({} loops), {} world states, self={}, coherence_incons={}, pinned={}",
        // simplistic counts
        symbolic_facts.get("nodes").and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0),
        current_hypotheses.get("top").and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0),
        current_hypotheses.get("loops").and_then(|v| v.as_u64()).unwrap_or(0),
        world_state.get("states").and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0),
        intel_self.get("healthy").and_then(|v| v.as_bool()).unwrap_or(false),
        intel_coherence.get("inconsistencies").and_then(|v| v.as_u64()).unwrap_or(0),
        pinned.len()
    );

    Json(serde_json::json!({
        "symbolic_facts": symbolic_facts,
        "code_facts": code_facts,
        "current_hypotheses": current_hypotheses,
        "world_state": world_state,
        "intel": {
            "self": intel_self,
            "coherence": intel_coherence,
            "pinned_memories": pinned,
        },
        "summary": summary,
        "loops_run": current_hypotheses.get("loops").and_then(|v| v.as_u64()).unwrap_or(0),
        "actor": actor,
        "limit": limit,
        "source": "unified /memory/live_beliefs (existing stores, no new persistence)",
    }))
}

/// GET /v1/beliefs?min_conf= — Belief records from MemoryStore filtered by confidence threshold.
#[cfg(feature = "web-server")]
async fn handle_v1_beliefs<B: MemoryBackend + Send + Sync + 'static>(
    store: Arc<Mutex<MemoryStore<B>>>,
    min_conf: f32,
) -> Json<serde_json::Value> {
    match store.lock() {
        Ok(ms) => {
            let beliefs: Vec<serde_json::Value> = ms
                .all()
                .iter()
                .filter(|r| r.record_type == MemoryType::Belief && r.confidence >= min_conf)
                .map(|r| {
                    serde_json::json!({
                        "id": r.id,
                        "actor": r.actor,
                        "action": r.action,
                        "target": r.target,
                        "confidence": r.confidence,
                        "metadata": r.metadata,
                    })
                })
                .collect();
            let count = beliefs.len();
            Json(serde_json::json!({
                "beliefs": beliefs,
                "count": count,
                "min_conf": min_conf,
            }))
        }
        Err(e) => Json(serde_json::json!({"error": e.to_string(), "beliefs": []})),
    }
}

// ── G5/G6: WorldModel state introspection REST ────────────────────────────────

/// GET /worldmodel/states — all observed states + actions in Dirichlet model
#[cfg(feature = "web-server")]
async fn handle_wm_states(world_model: Arc<RwLock<WorldModelEnhanced>>) -> Json<serde_json::Value> {
    match world_model.read() {
        Ok(wm) => Json(serde_json::json!({
            "states":            wm.get_states(),
            "actions":           wm.get_actions(),
            "observation_count": wm.transition_count(),
        })),
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

/// GET /worldmodel/transitions?state=S1 — all predictions from a given state
#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
struct WmTransitionsParams {
    state: Option<String>,
}

#[cfg(feature = "web-server")]
async fn handle_wm_transitions(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Query(params): Query<WmTransitionsParams>,
) -> Json<serde_json::Value> {
    let (states, actions) = match world_model.read() {
        Ok(wm) => (wm.get_states(), wm.get_actions()),
        Err(e) => return Json(serde_json::json!({"error": format!("lock: {}", e)})),
    };
    let target_states: Vec<String> = match &params.state {
        Some(s) => vec![s.clone()],
        None => states,
    };
    let mut all_predictions = Vec::new();
    if let Ok(wm) = world_model.read() {
        for state in &target_states {
            let mut predictions = Vec::new();
            for action in &actions {
                if let Ok(pred) = wm.predict_next_state(state, action) {
                    predictions.push(serde_json::json!({
                        "action":            action,
                        "probabilities":     pred.probabilities,
                        "entropy":           pred.entropy,
                        "observation_count": pred.observation_count,
                    }));
                }
            }
            all_predictions.push(serde_json::json!({
                "state":       state,
                "transitions": predictions,
            }));
        }
    }
    Json(serde_json::json!({
        "filtered_state": params.state,
        "states":         all_predictions,
        "total_actions":  actions.len(),
    }))
}

/// GET /worldmodel/uncertainty — entropy for all (state, action) pairs, sorted desc
#[cfg(feature = "web-server")]
async fn handle_wm_uncertainty(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
) -> Json<serde_json::Value> {
    match world_model.read() {
        Ok(wm) => {
            let pairs: Vec<serde_json::Value> = wm
                .get_all_entropy()
                .iter()
                .map(|(s, a, e)| serde_json::json!({"state": s, "action": a, "entropy": e}))
                .collect();
            let total = pairs.len();
            Json(serde_json::json!({"pairs": pairs, "total": total, "sorted_by": "entropy_desc"}))
        }
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

// ── G6: WorldModel REST handlers ─────────────────────────────────────────────

/// POST /worldmodel/observe — feed transition into Dirichlet model.
/// Accepts canonical `{from, action, to}` and aliases `{state, action, next_state}`.
#[cfg(feature = "web-server")]
async fn handle_wm_observe(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let from = req["from"]
        .as_str()
        .or_else(|| req["state"].as_str())
        .unwrap_or("")
        .to_string();
    let action = req["action"].as_str().unwrap_or("").to_string();
    let to = req["to"]
        .as_str()
        .or_else(|| req["next_state"].as_str())
        .unwrap_or("")
        .to_string();
    if from.is_empty() || action.is_empty() || to.is_empty() {
        return Json(serde_json::json!({
            "success": false,
            "error": "from|state, action, to|next_state required"
        }));
    }
    match world_model.write() {
        Ok(mut wm) => match wm.observe_transition(from, action, to) {
            Ok(_) => Json(
                serde_json::json!({"success": true, "total_transitions": wm.transition_count()}),
            ),
            Err(e) => Json(serde_json::json!({"success": false, "error": e})),
        },
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

/// GET /worldmodel/predict?state=S1&action=A1 — P(s'|s,a) probability distribution
#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
struct WmPredictParams {
    state: String,
    action: String,
}

#[cfg(feature = "web-server")]
async fn handle_wm_predict_inner(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    params: WmPredictParams,
) -> Json<serde_json::Value> {
    match world_model.read() {
        Ok(wm) => match wm.predict_next_state(&params.state, &params.action) {
            Ok(pred) => Json(serde_json::json!({
                "from_state": pred.from_state,
                "action": pred.action,
                "probabilities": pred.probabilities,
                "entropy": pred.entropy,
                "observation_count": pred.observation_count,
            })),
            Err(e) => Json(serde_json::json!({"error": e})),
        },
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

#[cfg(feature = "web-server")]
async fn handle_wm_predict(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Query(params): Query<WmPredictParams>,
) -> Json<serde_json::Value> {
    handle_wm_predict_inner(world_model, params).await
}

#[cfg(feature = "web-server")]
async fn handle_wm_predict_post(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(params): Json<WmPredictParams>,
) -> Json<serde_json::Value> {
    handle_wm_predict_inner(world_model, params).await
}

/// Validate that the rollout depth does not exceed k≤5.
/// Returns Err with "max_depth" in message when violated.
#[cfg(feature = "web-server")]
pub fn check_rollout_depth(actions: &[String], max_depth: Option<usize>) -> Result<(), String> {
    let depth = max_depth.unwrap_or(3);
    let k = actions.len();
    if k > 5 || depth > 5 {
        return Err(format!(
            "max_depth exceeded: rollout capped at k≤5 (got actions={k}, max_depth={depth})"
        ));
    }
    Ok(())
}

#[cfg(feature = "web-server")]
#[derive(Deserialize)]
struct WmRolloutRequest {
    initial_state: String,
    /// Fixed action sequence (Dirichlet MAP multi-step). Optional when mode=mcts.
    #[serde(default)]
    actions: Vec<String>,
    /// "dirichlet" (default) | "mcts" | "ensemble"
    #[serde(default)]
    mode: Option<String>,
    /// MCTS iterations (default 50)
    #[serde(default)]
    iterations: Option<usize>,
    /// MCTS / rollout depth (default 3)
    #[serde(default)]
    max_depth: Option<usize>,
    /// Goal state for goal-shaped MCTS reward
    #[serde(default)]
    goal_state: Option<String>,
}

#[cfg(feature = "web-server")]
async fn handle_wm_rollout(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<WmRolloutRequest>,
) -> Json<serde_json::Value> {
    // `WmRolloutRequest::mode` documents "dirichlet" as the default and `actions` as "Optional
    // when mode=mcts": MCTS is opt-in, never inferred. Inferring it from an empty action list
    // made the "actions must be non-empty" guard below unreachable for the very request it was
    // written for, and answered a malformed dirichlet call with an MCTS notice instead.
    let mode = req.mode.as_deref().unwrap_or("dirichlet").to_lowercase();
    let iterations = req.iterations.unwrap_or(50).min(200);
    let max_depth = req.max_depth.unwrap_or(3).min(5);

    if let Err(e) = check_rollout_depth(&req.actions, req.max_depth) {
        return Json(serde_json::json!({"error": e}));
    }

    match world_model.read() {
        Ok(wm) => {
            if mode == "mcts" {
                match wm.rollout_mcts_goal(
                    req.initial_state.clone(),
                    req.actions.clone(),
                    iterations,
                    max_depth,
                    req.goal_state.clone(),
                ) {
                    Ok((best_action, pred)) => {
                        return Json(serde_json::json!({
                            "mode": "mcts",
                            "initial_state": req.initial_state,
                            "goal_state": req.goal_state,
                            "best_action": best_action,
                            "predicted_state": pred.predicted_state,
                            "distribution": pred.distribution,
                            "confidence": pred.confidence,
                            "steps": pred.steps,
                            "iterations": iterations,
                            "max_depth": max_depth,
                        }));
                    }
                    Err(e) => return Json(serde_json::json!({"error": e, "mode": "mcts"})),
                }
            }

            // Contract per the archived rollout-endpoint design (D2 + verification item 4): empty
            // `actions` is a 200-with-error and the message is exactly this string. The
            // "(or set mode=mcts)" suffix landed with the mode inference in bc5d6f7 and drifted
            // from that spec; MCTS is opted into through `mode`, not advertised by a validation
            // error. Matches `WorldModelEnhanced::rollout_dirichlet`'s own wording — that is the
            // primitive this guard fronts; `predict_multi_step` reports its own, unrelated error.
            if req.actions.is_empty() {
                return Json(serde_json::json!({
                    "error": "actions must be non-empty"
                }));
            }

            // Prefer Dirichlet transition multi-step (works after observe; no 100-obs train).
            if mode != "ensemble" {
                if let Ok(pred) =
                    wm.rollout_dirichlet(req.initial_state.clone(), req.actions.clone())
                {
                    let uncertainty = (1.0 - pred.confidence).clamp(0.0, 1.0);
                    return Json(serde_json::json!({
                        "mode": "dirichlet",
                        "initial_state": req.initial_state,
                        "actions": req.actions,
                        "predicted_state": pred.predicted_state,
                        "distribution": pred.distribution,
                        "confidence": pred.confidence,
                        "uncertainty": uncertainty,
                        "steps": pred.steps,
                    }));
                }
            }

            // Ensemble fallback (trained predictors)
            match wm.predict_multi_step(req.initial_state.clone(), req.actions.clone()) {
                Ok(pred) => Json(serde_json::json!({
                    "mode": "ensemble",
                    "initial_state": req.initial_state,
                    "actions": req.actions,
                    "predicted_state": pred.predicted_state,
                    "distribution": pred.distribution,
                    "confidence": pred.confidence,
                    "steps": pred.steps,
                })),
                Err(e) => Json(serde_json::json!({"error": e})),
            }
        }
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

// ── Topological substrate HTTP handlers ─────────────────────────────────────

#[cfg(feature = "web-server")]
#[derive(Deserialize)]
struct TopoPprParams {
    seed: Option<String>,
    limit: Option<usize>,
    damping: Option<f32>,
}

#[cfg(feature = "web-server")]
async fn handle_topo_ppr(
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    Query(params): Query<TopoPprParams>,
) -> Json<serde_json::Value> {
    let limit = params.limit.unwrap_or(10).min(50);
    let damping = params.damping.unwrap_or(0.85);
    match topo.lock() {
        Ok(g) => {
            let results: Vec<(String, f64)> = match params.seed.as_deref() {
                Some(seed) if !seed.is_empty() => {
                    let weighted = crate::topological_memory::ppr_weighted(&g, seed, limit);
                    if weighted.is_empty() {
                        crate::topological_memory::ppr_search(
                            &g,
                            &[seed.to_string()],
                            limit,
                            damping,
                            15,
                        )
                        .into_iter()
                        .map(|(id, s)| (id, s as f64))
                        .collect()
                    } else {
                        weighted
                    }
                }
                _ => crate::topological_memory::ppr_search(&g, &[], limit, damping, 15)
                    .into_iter()
                    .map(|(id, s)| (id, s as f64))
                    .collect(),
            };
            let arr: Vec<serde_json::Value> = results
                .into_iter()
                .map(|(id, score)| serde_json::json!({"id": id, "score": score}))
                .collect();
            Json(serde_json::json!({"results": arr, "total": arr.len()}))
        }
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e), "results": []})),
    }
}

#[cfg(feature = "web-server")]
async fn handle_topo_check_edge(
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let from = req["from"].as_str().unwrap_or("").to_string();
    let to = req["to"].as_str().unwrap_or("").to_string();
    if from.is_empty() || to.is_empty() {
        return Json(serde_json::json!({"success": false, "error": "from and to required"}));
    }
    use crate::topological_memory::{analyze_proposed_edge, would_contradict, EdgeType};
    match topo.lock() {
        Ok(g) => {
            let contradicts = would_contradict(&g, &from, &to, EdgeType::Causal);
            let report = analyze_proposed_edge(&g, &from, &to, EdgeType::Causal);
            Json(serde_json::json!({
                "success": true,
                "would_contradict": contradicts,
                "report": report,
            }))
        }
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

#[cfg(feature = "web-server")]
async fn handle_topo_deconstruct(Json(req): Json<serde_json::Value>) -> Json<serde_json::Value> {
    let text = req["text"].as_str().unwrap_or("").to_string();
    if text.trim().is_empty() {
        return Json(serde_json::json!({"success": false, "error": "text required"}));
    }
    let llm_hint = req["llm_json"].as_str();
    let hyp = crate::topological_memory::deconstruct_with_llm_hint(&text, llm_hint);
    Json(serde_json::json!({
        "success": true,
        "nodes": hyp.nodes,
        "edges": hyp.edges,
        "raw": hyp.raw,
    }))
}

/// Deconstruct text and apply edges onto the live CausalTopoGraph (best-effort).
#[cfg(feature = "web-server")]
async fn handle_topo_apply_hyp(
    topo: Arc<Mutex<crate::topological_memory::CausalTopoGraph>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let text = req["text"].as_str().unwrap_or("").to_string();
    if text.trim().is_empty() {
        return Json(serde_json::json!({"success": false, "error": "text required"}));
    }
    {
        if let Ok(mut guard) = crate::safety_guardrail::SAFETY_GUARDRAIL.lock() {
            if let Err(reason) = guard.check_precondition(&text) {
                return Json(serde_json::json!({"success": false, "error": reason}));
            }
        }
    }
    let hyp = crate::topological_memory::deconstruct_with_llm_hint(&text, req["llm_json"].as_str());
    match topo.lock() {
        Ok(mut g) => {
            let mut added_nodes = 0usize;
            let mut added_edges = 0usize;
            let mut skipped = Vec::new();
            for n in &hyp.nodes {
                let props = crate::topological_memory::hyp_to_props(&hyp);
                match g.add_node(n.clone(), [0.05; 128], props) {
                    Ok(_) => added_nodes += 1,
                    Err(_) => {} // exists
                }
            }
            for e in &hyp.edges {
                match g.add_edge(
                    e.from.clone(),
                    e.to.clone(),
                    crate::topological_memory::EdgeType::Causal,
                    e.confidence,
                    e.confidence,
                ) {
                    Ok(_) => added_edges += 1,
                    Err(err) => skipped.push(format!("{}->{}: {}", e.from, e.to, err)),
                }
            }
            Json(serde_json::json!({
                "success": true,
                "added_nodes": added_nodes,
                "added_edges": added_edges,
                "skipped": skipped,
                "hypothesis": hyp,
            }))
        }
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

/// GET /worldmodel/entities — list Kalman-tracked entity IDs
#[cfg(feature = "web-server")]
async fn handle_wm_entities(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
) -> Json<serde_json::Value> {
    match world_model.read() {
        Ok(wm) => match wm.list_entities() {
            Ok(ids) => {
                let total = ids.len();
                Json(serde_json::json!({"entities": ids, "total": total}))
            }
            Err(e) => Json(serde_json::json!({"entities": [], "error": e})),
        },
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

/// POST /worldmodel/entity — register entity with initial Kalman state
#[cfg(feature = "web-server")]
async fn handle_wm_register_entity(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    use crate::world_model_enhanced::EntityState;
    let id = req["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Json(serde_json::json!({"success": false, "error": "id required"}));
    }
    let dims = req["dimensions"].as_u64().unwrap_or(3) as usize;

    // Use provided initial_values if supplied, otherwise zero-initialise
    let properties: Vec<f64> = req["initial_values"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_f64()).collect::<Vec<f64>>())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![0.0; dims]);

    // Use provided initial_covariance if supplied, otherwise identity matrix
    let d = properties.len();
    let covariance: Vec<Vec<f64>> = req["initial_covariance"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    row.as_array()
                        .map(|r| r.iter().filter_map(|v| v.as_f64()).collect::<Vec<f64>>())
                })
                .collect::<Vec<Vec<f64>>>()
        })
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| {
            (0..d)
                .map(|i| (0..d).map(|j| if i == j { 1.0f64 } else { 0.0 }).collect())
                .collect()
        });

    let initial = EntityState {
        properties,
        covariance,
    };
    match world_model.write() {
        Ok(mut wm) => match wm.register_entity(id.clone(), initial) {
            Ok(_) => Json(serde_json::json!({"success": true, "id": id})),
            Err(e) => Json(serde_json::json!({"success": false, "error": e})),
        },
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

/// GET /predict/entity/:id — predict entity state N steps ahead (default: 1)
#[cfg(feature = "web-server")]
async fn handle_predict_entity(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Path(id): Path<String>,
    Query(params): Query<PredictEntityParams>,
) -> Json<serde_json::Value> {
    let steps = params.steps.unwrap_or(1).max(1).min(100);
    match world_model.read() {
        Ok(wm) => match wm.predict_entity(&id, steps) {
            Ok(state) => Json(serde_json::json!({
                "entity_id": id,
                "steps": steps,
                "predicted_properties": state.properties,
                "covariance": state.covariance,
            })),
            Err(e) => Json(serde_json::json!({"error": e})),
        },
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

/// GET /worldmodel/causal — dump causal DAG edges
#[cfg(feature = "web-server")]
async fn handle_wm_causal(world_model: Arc<RwLock<WorldModelEnhanced>>) -> Json<serde_json::Value> {
    match world_model.read() {
        Ok(wm) => {
            let edges: Vec<serde_json::Value> = wm
                .get_causal_edges()
                .iter()
                .map(|e| serde_json::json!({"from": e.from, "to": e.to, "strength": e.strength}))
                .collect();
            let total = edges.len();
            Json(serde_json::json!({"edges": edges, "total": total}))
        }
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

/// POST /worldmodel/causal/edge — add a causal edge to WorldModelEnhanced CausalGraph
/// Body: {"from": "X", "to": "Y"} — adds directed edge X → Y (cycle prevention enforced)
#[cfg(feature = "web-server")]
async fn handle_wm_causal_add_edge(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let from = req["from"].as_str().unwrap_or("").to_string();
    let to = req["to"].as_str().unwrap_or("").to_string();
    if from.is_empty() || to.is_empty() {
        return Json(serde_json::json!({"success": false, "error": "from and to required"}));
    }
    match world_model.write() {
        Ok(mut wm) => match wm.add_causal_edge(from.clone(), to.clone()) {
            Ok(_) => Json(serde_json::json!({"success": true, "from": from, "to": to})),
            Err(e) => Json(serde_json::json!({"success": false, "error": e})),
        },
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

/// POST /worldmodel/causal/intervention — P(Y|do(X=x)) do-calculus query
/// Body: {"outcome": "Y", "intervention_var": "X", "intervention_value": 1.0, "conditioned_on": {}}
#[cfg(feature = "web-server")]
async fn handle_wm_causal_intervention(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let outcome = req["outcome"].as_str().unwrap_or("").to_string();
    let intervention_var = req["intervention_var"].as_str().unwrap_or("").to_string();
    let intervention_value = req["intervention_value"].as_f64().unwrap_or(0.0);
    if outcome.is_empty() || intervention_var.is_empty() {
        return Json(
            serde_json::json!({"success": false, "error": "outcome and intervention_var required"}),
        );
    }
    let conditioned_on: std::collections::HashMap<String, f64> = req["conditioned_on"]
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                .collect()
        })
        .unwrap_or_default();

    use crate::world_model_enhanced::InterventionQuery;
    let query = InterventionQuery {
        outcome,
        intervention_var,
        intervention_value,
        conditioned_on,
        intervention_label: None,
        intervention_vector: None,
    };

    match world_model.read() {
        Ok(wm) => match wm.causal_intervention(query) {
            Ok(result) => {
                Json(serde_json::json!({"success": true, "outcome_probabilities": result}))
            }
            Err(e) => Json(serde_json::json!({"success": false, "error": e})),
        },
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

/// POST /worldmodel/causal/counterfactual — "what if X had been x instead?"
/// Body: {"actual_state": {"X": 0.5, "Y": 0.3}, "intervention_var": "X", "intervention_value": 1.0}
#[cfg(feature = "web-server")]
async fn handle_wm_causal_counterfactual(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let intervention_var = req["intervention_var"].as_str().unwrap_or("").to_string();
    let intervention_value = req["intervention_value"].as_f64().unwrap_or(0.0);
    if intervention_var.is_empty() {
        return Json(serde_json::json!({"success": false, "error": "intervention_var required"}));
    }
    let actual_state: std::collections::HashMap<String, f64> = req["actual_state"]
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                .collect()
        })
        .unwrap_or_default();

    match world_model.read() {
        Ok(wm) => match wm.counterfactual(actual_state, intervention_var, intervention_value) {
            Ok(result) => {
                Json(serde_json::json!({"success": true, "counterfactual_outcome": result}))
            }
            Err(e) => Json(serde_json::json!({"success": false, "error": e})),
        },
        Err(e) => Json(serde_json::json!({"success": false, "error": format!("lock: {}", e)})),
    }
}

// ── G7: AureusBridge REST handlers ───────────────────────────────────────────

/// POST /memory/reflect — run AureusBridge reflexion over memory context
#[cfg(feature = "web-server")]
async fn handle_memory_reflect<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    aureus: Arc<Mutex<AureusBridge>>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let query = req["query"]
        .as_str()
        .unwrap_or("recent decisions")
        .to_string();
    // Lock store first, then bridge (consistent lock ordering to avoid deadlock)
    let mut store = match memory_store.lock() {
        Ok(s) => s,
        Err(e) => return Json(serde_json::json!({"error": format!("store lock: {}", e)})),
    };
    let mut bridge = match aureus.lock() {
        Ok(b) => b,
        Err(e) => return Json(serde_json::json!({"error": format!("bridge lock: {}", e)})),
    };
    let llm_available = bridge.llm_configured();
    let loops_before = bridge.loops_run();
    let hyp = bridge.reflect_on_memory(&query, &mut *store);
    let is_fallback = bridge.loops_run() == loops_before; // no new loop ran → fallback
    Json(serde_json::json!({
        "hypothesis":    hyp.text,
        "confidence":    hyp.confidence,
        "evidence":      hyp.evidence,
        "loops_run":     bridge.loops_run(),
        "llm_available": llm_available,
        "is_fallback":   is_fallback,
    }))
}

/// GET /memory/hypotheses — AureusBridge reflexion metadata
#[cfg(feature = "web-server")]
async fn handle_memory_hypotheses(aureus: Arc<Mutex<AureusBridge>>) -> Json<serde_json::Value> {
    match aureus.lock() {
        Ok(bridge) => {
            let hyps: Vec<serde_json::Value> = bridge
                .top_hypotheses(10)
                .iter()
                .map(|h| {
                    serde_json::json!({
                        "text":       h.text,
                        "confidence": h.confidence,
                        "evidence":   h.evidence,
                    })
                })
                .collect();
            Json(serde_json::json!({
                "loops_run":        bridge.loops_run(),
                "hypothesis_count": bridge.hypothesis_count(),
                "llm_available":    bridge.llm_configured(),
                "top_hypotheses":   hyps,
            }))
        }
        Err(e) => Json(serde_json::json!({"error": format!("lock: {}", e)})),
    }
}

/// GET /worldmodel/status — world model availability and real state summary.
#[cfg(feature = "web-server")]
async fn handle_worldmodel_status(
    world_model: Arc<RwLock<WorldModelEnhanced>>,
) -> Json<serde_json::Value> {
    let (total_transitions, entity_count) = match world_model.read() {
        Ok(wm) => (
            wm.transition_count(),
            wm.list_entities().unwrap_or_default().len(),
        ),
        Err(_) => (0, 0),
    };
    Json(serde_json::json!({
        "status": "available",
        "mode": "full",
        "total_transitions_observed": total_transitions,
        "tracked_entities": entity_count,
        "endpoints": {
            "observe": "POST /worldmodel/observe",
            "predict": "POST /worldmodel/predict {state,action} (also GET ?state=&action=)",
            "rollout": "POST /worldmodel/rollout {initial_state,actions}",
            "entities": "GET /worldmodel/entities",
            "entity": "POST /worldmodel/entity",
            "causal": "GET /worldmodel/causal",
            "self_health": "GET /self/health",
            "can_execute": "GET /self/can-execute?operation="
        }
    }))
}

/// GET /coherence/inconsistencies — list currently detected inconsistencies.
///
/// Always served against the shared `CoherenceChecker` from `AppState`; the
/// former per-request `_fresh` wrapper existed only for the deleted
/// `run_with_both_stores` router and was removed with it so no handler is
/// reachable from nowhere.
async fn handle_coherence_inconsistencies(
    coherence: Arc<CoherenceChecker>,
) -> Json<serde_json::Value> {
    match coherence.check_consistency() {
        Ok(reports) => {
            let items: Vec<serde_json::Value> = reports
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id,
                        "type": format!("{:?}", r.inconsistency_type),
                        "affected": r.affected_entities,
                        "description": r.description,
                        "severity": r.severity,
                        "detected_at": r.detected_at,
                    })
                })
                .collect();
            let total = items.len();
            Json(serde_json::json!({
                "inconsistencies": items,
                "total": total,
                "checked_at": chrono::Utc::now().to_rfc3339()
            }))
        }
        Err(e) => Json(serde_json::json!({
            "inconsistencies": [],
            "total": 0,
            "error": e
        })),
    }
}

// ── G15/G16: SelfModel can-execute + capability registration ─────────────────

/// GET /self/can-execute?operation=add_memory — SelfModel decision engine query
#[cfg(feature = "web-server")]
#[derive(serde::Deserialize)]
struct SelfCanExecuteParams {
    operation: String,
}
#[derive(serde::Deserialize)]
struct PredictEntityParams {
    steps: Option<usize>,
}

#[cfg(feature = "web-server")]
async fn handle_self_can_execute(
    self_model: Arc<SelfModel>,
    Query(params): Query<SelfCanExecuteParams>,
) -> Json<serde_json::Value> {
    use crate::self_model::DecisionContext;
    let context = DecisionContext::default_context();
    match self_model.can_execute(&params.operation, context) {
        Ok(decision) => Json(serde_json::json!({
            "operation":        params.operation,
            "should_execute":   decision.should_execute,
            "confidence":       decision.confidence,
            "rationale":        decision.rationale,
            "expected_utility": decision.expected_utility,
            "predicted_resources": decision.predicted_resources.as_ref().map(|r| serde_json::json!({
                "cpu_percent":  r.cpu_percent,
                "memory_mb":    r.memory_mb,
            })),
        })),
        Err(e) => Json(serde_json::json!({"error": e})),
    }
}

/// POST /self/capabilities — register a new capability at runtime
#[cfg(feature = "web-server")]
async fn handle_self_register_capability(
    self_model: Arc<SelfModel>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    use crate::self_model::CapabilityDescriptor;
    let name = req["name"].as_str().unwrap_or("").to_string();
    if name.is_empty() {
        return Json(serde_json::json!({"success": false, "error": "name required"}));
    }
    let cap = CapabilityDescriptor {
        name: name.clone(),
        description: req["description"].as_str().unwrap_or("").to_string(),
        required_cpu_percent: req["required_cpu_percent"].as_f64().unwrap_or(5.0),
        required_memory_mb: req["required_memory_mb"].as_f64().unwrap_or(50.0),
        limitations: vec![],
    };
    match self_model.register_capability(cap) {
        Ok(_) => Json(serde_json::json!({"success": true, "name": name})),
        Err(e) => Json(serde_json::json!({"success": false, "error": e})),
    }
}

// ── G8: SelfModel REST handlers ──────────────────────────────────────────────

/// GET /self/health — SelfModel overall health score + calibration metrics
#[cfg(feature = "web-server")]
async fn handle_self_health(
    self_model: Arc<SelfModel>,
    calibration: Arc<CalibrationTracker>,
) -> Json<serde_json::Value> {
    let cal = calibration.snapshot();
    match self_model.get_health() {
        Ok(score) => Json(serde_json::json!({
            "healthy": score.overall >= 0.7 && cal.healthy,
            "overall": score.overall,
            "calibration_score": cal.calibration_score,
            "prediction_error_ewma": cal.prediction_error_ewma,
            "consolidation_pressure": cal.consolidation_pressure,
            "epistemic_entropy": cal.epistemic_entropy,
            "calibration_healthy": cal.healthy,
        })),
        Err(e) => Json(serde_json::json!({"healthy": false, "error": e})),
    }
}

/// GET /self/capabilities — list registered capability descriptors
///
/// H8: this used to iterate an 8-name literal, so an endpoint whose name is
/// "list capabilities" reported a fixed subset and could disagree with what was
/// actually registered. It now enumerates the registry itself, so the response
/// is the registry's truth and not a second copy of it.
#[cfg(feature = "web-server")]
async fn handle_self_capabilities(self_model: Arc<SelfModel>) -> Json<serde_json::Value> {
    let registered = self_model.list_capabilities();
    let capabilities: Vec<serde_json::Value> = registered
        .iter()
        .map(|op| match self_model.get_capability(op) {
            Ok(cap) => serde_json::json!({
                "name": cap.name,
                "description": cap.description,
                "required_cpu_percent": cap.required_cpu_percent,
                "required_memory_mb": cap.required_memory_mb,
                "origin": crate::capability_catalog::origin_of(&cap.name),
                "registered": true,
            }),
            Err(_) => serde_json::json!({"name": op, "registered": false}),
        })
        .collect();
    let total = capabilities.len();
    Json(serde_json::json!({"capabilities": capabilities, "total": total}))
}

#[cfg(feature = "web-server")]
async fn handle_coherence_status(
    coherence: Arc<CoherenceChecker>,
) -> Json<CoherenceStatusResponse> {
    let metrics = match coherence.get_metrics() {
        Ok(m) => m,
        Err(_) => crate::coherence::CoherenceMetrics::new(),
    };
    Json(CoherenceStatusResponse {
        coherence_score: metrics.coherence_score,
        total_checks: metrics.total_checks,
        inconsistencies_found: metrics.inconsistencies_found,
        auto_resolutions_succeeded: metrics.auto_resolutions_succeeded,
        auto_resolutions_failed: metrics.auto_resolutions_failed,
        invariants_validated: metrics.invariants_validated,
        invariants_violated: metrics.invariants_violated,
        healthy: metrics.coherence_score >= 0.8,
    })
}

// ── 12.8: POST /decide/batch ──────────────────────────────────────────────

#[cfg(feature = "web-server")]
async fn handle_decide_batch(
    self_model: Arc<SelfModel>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let operations: Vec<String> = req
        .get("operations")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let context = crate::self_model::DecisionContext::default_context();
    let results: Vec<serde_json::Value> = operations
        .iter()
        .map(|op| match self_model.can_execute(op, context.clone()) {
            Ok(decision) => serde_json::json!({
                "operation": op,
                "should_execute": decision.should_execute,
                "confidence": decision.confidence,
                "rationale": decision.rationale,
            }),
            Err(e) => serde_json::json!({"operation": op, "error": e}),
        })
        .collect();

    Json(serde_json::json!({
        "decisions": results,
        "total": results.len(),
    }))
}

// ── 12.9: POST /coherence/check ───────────────────────────────────────────

#[cfg(feature = "web-server")]
async fn handle_coherence_check(coherence: Arc<CoherenceChecker>) -> Json<serde_json::Value> {
    let inconsistencies = match coherence.check_consistency() {
        Ok(reports) => reports
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.id,
                    "type": format!("{:?}", r.inconsistency_type),
                    "affected": r.affected_entities,
                    "description": r.description,
                    "detected_at": r.detected_at,
                })
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            return Json(serde_json::json!({
                "inconsistencies": [],
                "total": 0,
                "error": e,
                "checked_at": chrono::Utc::now().to_rfc3339()
            }));
        }
    };

    let invariant_violations = match coherence.enforce_invariants() {
        Ok(violations) => violations
            .iter()
            .map(|v| {
                serde_json::json!({
                    "type": format!("{:?}", v.invariant_type),
                    "description": v.description,
                    "affected": v.affected,
                })
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            return Json(serde_json::json!({
                "inconsistencies": [],
                "invariant_violations": [],
                "error": e,
                "checked_at": chrono::Utc::now().to_rfc3339()
            }));
        }
    };

    let metrics = coherence
        .get_metrics()
        .unwrap_or_else(|_| crate::coherence::CoherenceMetrics::new());
    Json(serde_json::json!({
        "inconsistencies": inconsistencies,
        "total_inconsistencies": inconsistencies.len(),
        "invariant_violations": invariant_violations,
        "total_violations": invariant_violations.len(),
        "coherence_score": metrics.coherence_score,
        "healthy": metrics.coherence_score >= 0.8,
        "checked_at": chrono::Utc::now().to_rfc3339()
    }))
}

// ── 12.11: POST /coherence/resolve/:id ────────────────────────────────────

#[cfg(feature = "web-server")]
async fn handle_coherence_resolve(
    coherence: Arc<CoherenceChecker>,
    Path(id): Path<String>,
    Json(req): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    use crate::coherence::ResolutionStrategy;

    let strategy_str = req
        .get("strategy")
        .and_then(|v| v.as_str())
        .unwrap_or("recency");
    let strategy = match strategy_str.to_lowercase().as_str() {
        "consensus" => ResolutionStrategy::Consensus,
        "confidence" => ResolutionStrategy::Confidence,
        _ => ResolutionStrategy::Recency,
    };

    // Resolve all active inconsistencies with chosen strategy
    match coherence.resolve_all(strategy) {
        Ok(results) => {
            let attempts: Vec<serde_json::Value> = results
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.inconsistency_id,
                        "success": r.success,
                        "rationale": r.rationale,
                    })
                })
                .collect();
            Json(serde_json::json!({
                "strategy": strategy_str,
                "total_attempted": results.len(),
                "results": attempts,
            }))
        }
        Err(e) => Json(serde_json::json!({"error": e})),
    }
}

// ── 12.12: GET /health/summary ────────────────────────────────────────────

#[cfg(feature = "web-server")]
async fn handle_health_summary(
    self_model: Arc<SelfModel>,
    world_model: Arc<std::sync::RwLock<WorldModelEnhanced>>,
    coherence: Arc<CoherenceChecker>,
) -> Json<serde_json::Value> {
    // Self-model health
    let self_health = self_model.get_health().ok();
    let self_healthy = self_model.is_healthy().unwrap_or(false);

    // Coherence metrics
    let coherence_metrics = coherence
        .get_metrics()
        .unwrap_or_else(|_| crate::coherence::CoherenceMetrics::new());
    let coherence_healthy = coherence_metrics.coherence_score >= 0.8;

    // World-model metrics (need lock)
    let wm = world_model.read().ok();
    let wm_entity_count = wm
        .as_ref()
        .and_then(|w| w.list_entities().ok())
        .map(|e| e.len())
        .unwrap_or(0);
    let wm_transition_count = wm.as_ref().map(|w| w.transition_count()).unwrap_or(0);
    let wm_calibration = wm.as_ref().and_then(|w| w.get_calibration_metrics().ok());
    let wm_healthy = wm_calibration.as_ref().map(|c| c.ece < 0.2).unwrap_or(true);

    let overall_healthy = self_healthy && coherence_healthy && wm_healthy;

    Json(serde_json::json!({
        "overall_healthy": overall_healthy,
        "checked_at": chrono::Utc::now().to_rfc3339(),
        "self_model": {
            "healthy": self_healthy,
            "score": self_health.as_ref().map(|s| s.overall).unwrap_or(0.0),
            "degraded_modules": self_health.map(|s| s.degraded_modules).unwrap_or_default(),
        },
        "coherence": {
            "healthy": coherence_healthy,
            "coherence_score": coherence_metrics.coherence_score,
            "total_checks": coherence_metrics.total_checks,
            "inconsistencies_found": coherence_metrics.inconsistencies_found,
            "invariants_violated": coherence_metrics.invariants_violated,
        },
        "world_model": {
            "healthy": wm_healthy,
            "calibration_error": wm_calibration.map(|c| c.ece).unwrap_or(0.0),
            "entities_tracked": wm_entity_count,
            "transitions_observed": wm_transition_count,
        },
    }))
}

async fn handle_agent_recommend_tools(
    Json(req): Json<serde_json::Value>,
    world_model: Arc<std::sync::RwLock<WorldModelEnhanced>>,
) -> Json<serde_json::Value> {
    let task = req.get("task").and_then(|v| v.as_str()).unwrap_or("");
    let mut rec = crate::task_discovery::recommend(task);
    // G8b: filter vetoed/stale tools using WM entity_contact heartbeats
    if let Ok(wm) = world_model.read() {
        crate::task_discovery::filter_liveness(&mut rec, &wm);
    }
    Json(serde_json::to_value(rec).unwrap_or(serde_json::json!({"error": "serialization failed"})))
}

async fn handle_agent_clarify_goal(Json(req): Json<serde_json::Value>) -> Json<serde_json::Value> {
    let task = req.get("task").and_then(|v| v.as_str()).unwrap_or("");
    let g = crate::agent_guidance::clarify_goal(task);
    Json(serde_json::to_value(g).unwrap_or(serde_json::json!({"error": "serialization failed"})))
}

async fn handle_agent_plan_validation(Json(req): Json<serde_json::Value>) -> Json<serde_json::Value> {
    let factors: Vec<String> = req.get("success_factors")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let tiers_spent = req.get("tiers_spent").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let refs: Vec<&str> = factors.iter().map(|s| s.as_str()).collect();
    let plan = crate::agent_guidance::plan_validation(&refs, tiers_spent);
    Json(serde_json::to_value(plan).unwrap_or(serde_json::json!({"error": "serialization failed"})))
}

async fn handle_agent_check_progress(Json(req): Json<serde_json::Value>) -> Json<serde_json::Value> {
    let factors: Vec<String> = req.get("success_factors")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let obs: Vec<String> = req.get("observations")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let iteration = req.get("iteration").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let max = req.get("max_iterations").and_then(|v| v.as_u64()).unwrap_or(20) as u32;
    let f_refs: Vec<&str> = factors.iter().map(|s| s.as_str()).collect();
    let o_refs: Vec<&str> = obs.iter().map(|s| s.as_str()).collect();
    let tiers_spent = req.get("tiers_spent").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let cost_of_wrong_execution = req.get("cost_of_wrong_execution").and_then(|v| v.as_f64()).unwrap_or(1.0);
    let check = crate::agent_guidance::check_progress(&f_refs, &o_refs, iteration, max, tiers_spent, cost_of_wrong_execution);
    Json(serde_json::to_value(check).unwrap_or(serde_json::json!({"error": "serialization failed"})))
}

async fn handle_agent_should_exit(Json(req): Json<serde_json::Value>) -> Json<serde_json::Value> {
    let iteration = req.get("iteration").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let max = req.get("max_iterations").and_then(|v| v.as_u64()).unwrap_or(20) as u32;
    let progress = req.get("progress_ratio").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let surprise = req.get("surprise_signal").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let tiers_spent = req.get("tiers_spent").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let decision = crate::agent_guidance::should_exit(iteration, max, progress, surprise, tiers_spent);
    Json(serde_json::to_value(decision).unwrap_or(serde_json::json!({"error": "serialization failed"})))
}

async fn handle_list_laws<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
) -> Json<serde_json::Value> {
    match memory_store.lock() {
        Ok(store) => {
            let laws: Vec<serde_json::Value> = store
                .all_by_type(crate::memory_record::MemoryType::Law)
                .iter()
                .map(|r| serde_json::to_value(*r).unwrap_or_default())
                .collect();
            let count = laws.len();
            Json(serde_json::json!({ "laws": laws, "count": count }))
        }
        Err(_) => Json(serde_json::json!({ "error": "store lock failed", "laws": [] })),
    }
}

async fn handle_list_policies<B: MemoryBackend + Send + Sync + 'static>(
    memory_store: Arc<Mutex<MemoryStore<B>>>,
    Path(entity_id_str): Path<String>,
) -> Json<serde_json::Value> {
    let entity_uuid = match uuid::Uuid::parse_str(&entity_id_str) {
        Ok(u) => u,
        Err(_) => {
            return Json(serde_json::json!({ "error": "invalid entity_id", "policies": [] }))
        }
    };
    match memory_store.lock() {
        Ok(store) => {
            let policies: Vec<serde_json::Value> = store
                .all_by_type(crate::memory_record::MemoryType::Policy)
                .iter()
                .filter(|r| {
                    r.metadata
                        .get("entity_id")
                        .and_then(|v| v.as_str())
                        .and_then(|s| uuid::Uuid::parse_str(s).ok())
                        .map_or(false, |id| id == entity_uuid)
                        && r.metadata.get("active").and_then(|v| v.as_bool()).unwrap_or(true)
                })
                .map(|r| serde_json::to_value(*r).unwrap_or_default())
                .collect();
            let count = policies.len();
            Json(serde_json::json!({ "policies": policies, "count": count }))
        }
        Err(_) => Json(serde_json::json!({ "error": "store lock failed", "policies": [] })),
    }
}
