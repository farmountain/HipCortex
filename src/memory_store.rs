use indexmap::IndexMap;
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::Path;

use crate::audit_log::AuditLog;
use crate::embedding_provider::EmbeddingProvider;
use crate::memory_record::{IntegrityVerdict, MemoryRecord};
use crate::persistence::{FileBackend, InMemoryBackend, MemoryBackend};
#[cfg(feature = "rocksdb-backend")]
use crate::rocksdb_backend::RocksDbBackend;
use crate::source_trust::SourceTrustRegistry;
use anyhow::Result;

pub struct MemoryStore<B: MemoryBackend> {
    backend: B,
    records: Vec<MemoryRecord>,
    audit: AuditLog,
    buffer: VecDeque<MemoryRecord>,
    batch_size: usize,
    index_actor: IndexMap<String, Vec<usize>>,

    index_action: IndexMap<String, Vec<usize>>,
    index_target: IndexMap<String, Vec<usize>>,
    /// Source trust registry for credibility-weighted memory operations.
    pub source_trust: SourceTrustRegistry,
    /// Optional embedding provider for zero-config auto-embedding on ingest.
    pub embedding_provider: Option<std::sync::Arc<dyn EmbeddingProvider>>,
    /// Active namespace for multi-tenant isolation. When set, all operations
    /// are scoped to this namespace. Records are tagged with `ns:<namespace>`.
    pub namespace: Option<String>,
}

impl MemoryStore<FileBackend> {
    pub fn new<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::new_with_options(path, 1, false)
    }

    pub fn new_with_options<P: AsRef<Path>>(path: P, batch: usize, compress: bool) -> Result<Self> {
        let backend = if compress {
            FileBackend::new_compressed(&path)?
        } else {
            FileBackend::new(&path)?
        };
        let audit_path = path.as_ref().with_extension("audit.log");
        let mut store = Self {
            backend,
            records: Vec::new(),
            audit: AuditLog::new(&audit_path)?,
            buffer: VecDeque::new(),
            batch_size: batch,
            index_actor: IndexMap::new(),

            index_action: IndexMap::new(),
            index_target: IndexMap::new(),
            source_trust: SourceTrustRegistry::new(),
            embedding_provider: None,
            namespace: None,
        };
        store.load()?;
        Ok(store)
    }

    pub fn new_encrypted<P: AsRef<Path>>(path: P, key: [u8; 32]) -> Result<Self> {
        let backend = FileBackend::new_encrypted(&path, key)?;
        let audit_path = path.as_ref().with_extension("audit.log");
        let mut store = Self {
            backend,
            records: Vec::new(),
            audit: AuditLog::new(&audit_path)?,
            buffer: VecDeque::new(),
            batch_size: 8,
            index_actor: IndexMap::new(),

            index_action: IndexMap::new(),
            index_target: IndexMap::new(),
            source_trust: SourceTrustRegistry::new(),
            embedding_provider: None,
            namespace: None,
        };
        store.load()?;
        Ok(store)
    }

    pub fn new_encrypted_envelope<P: AsRef<Path>>(path: P, master_key: [u8; 32]) -> Result<Self> {
        let backend = if path.as_ref().exists() {
            FileBackend::open_encrypted_envelope(&path, master_key)?
        } else {
            FileBackend::new_encrypted_envelope(&path, master_key)?
        };
        let audit_path = path.as_ref().with_extension("audit.log");
        let mut store = Self {
            backend,
            records: Vec::new(),
            audit: AuditLog::new(&audit_path)?,
            buffer: VecDeque::new(),
            batch_size: 8,
            index_actor: IndexMap::new(),

            index_action: IndexMap::new(),
            index_target: IndexMap::new(),
            source_trust: SourceTrustRegistry::new(),
            embedding_provider: None,
            namespace: None,
        };
        store.load()?;
        Ok(store)
    }
}

/// Per-record error detail returned by bulk add operations.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BulkAddError {
    pub index: usize,
    pub actor: String,
    pub reason: String,
}

impl MemoryStore<InMemoryBackend> {
    /// Create a zero-file-I/O store for testing and ephemeral use.
    pub fn new_in_memory() -> Self {
        let backend = InMemoryBackend::new();
        Self {
            backend,
            records: Vec::new(),
            audit: AuditLog::new_sink(),
            buffer: VecDeque::new(),
            batch_size: 1,
            index_actor: IndexMap::new(),
            index_action: IndexMap::new(),
            index_target: IndexMap::new(),
            source_trust: SourceTrustRegistry::new(),
            embedding_provider: None,
            namespace: None,
        }
    }
}

#[cfg(feature = "rocksdb-backend")]
impl MemoryStore<RocksDbBackend> {
    pub fn new_rocksdb<P: AsRef<Path>>(path: P, batch: usize) -> Result<Self> {
        let backend = RocksDbBackend::new(&path)?;
        let audit_path = path.as_ref().with_extension("audit.log");
        let mut store = Self {
            backend,
            records: Vec::new(),
            audit: AuditLog::new(&audit_path)?,
            buffer: VecDeque::new(),
            batch_size: batch,
            index_actor: IndexMap::new(),
            index_action: IndexMap::new(),
            index_target: IndexMap::new(),
            source_trust: SourceTrustRegistry::new(),
            embedding_provider: None,
            namespace: None,
        };
        store.load()?;
        Ok(store)
    }
}

impl<B: MemoryBackend> MemoryStore<B> {
    fn load(&mut self) -> Result<()> {
        self.records = self.backend.load()?;
        self.index_actor.clear();

        self.index_action.clear();
        self.index_target.clear();

        for (i, rec) in self.records.iter().enumerate() {
            self.index_actor
                .entry(rec.actor.clone())
                .or_default()
                .push(i);

            self.index_action
                .entry(rec.action.clone())
                .or_default()
                .push(i);
            self.index_target
                .entry(rec.target.clone())
                .or_default()
                .push(i);
        }
        Ok(())
    }

    /// Rebuild all positional indices from scratch after structural Vec changes.
    /// Called after any retain/remove operation to keep index_actor / index_action /
    /// index_target consistent with the current Vec positions.
    fn rebuild_indices(&mut self) {
        self.index_actor.clear();
        self.index_action.clear();
        self.index_target.clear();
        for (i, rec) in self.records.iter().enumerate() {
            self.index_actor
                .entry(rec.actor.clone())
                .or_default()
                .push(i);
            self.index_action
                .entry(rec.action.clone())
                .or_default()
                .push(i);
            self.index_target
                .entry(rec.target.clone())
                .or_default()
                .push(i);
        }
    }

    /// Remove all records whose `expires_at` is in the past.
    /// Rebuilds indices if any records were removed.
    /// Returns the number of records removed.
    pub fn purge_expired(&mut self) -> usize {
        let now = chrono::Utc::now().timestamp();
        let before = self.records.len();
        self.records
            .retain(|r| r.expires_at.map_or(true, |exp| exp > now));
        let removed = before - self.records.len();
        if removed > 0 {
            self.rebuild_indices();
        }
        removed
    }

    /// Remove the single record with the given `id`.
    /// Rebuilds indices if a record was deleted.
    /// Returns `true` if a record was found and removed, `false` if not found.
    ///
    /// NOTE: this removes the record from memory only. It does not purge the pending write
    /// buffer and it does not rewrite the backend, so the removal is not durable -- a record
    /// already flushed to disk comes back on the next `load()`. For a durable removal use
    /// [`MemoryStore::delete_by_ids`], which is the documented contract.
    pub fn delete_by_id(&mut self, id: uuid::Uuid) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.id != id);
        let removed = before - self.records.len();
        if removed > 0 {
            self.rebuild_indices();
            true
        } else {
            false
        }
    }

    /// Persist exactly the records currently held, then empty the pending write buffer.
    ///
    /// `MemoryBackend` exposes `load`/`append`/`flush`/`clear` and no `delete`, so rewriting
    /// the backend is the only way to make a removal or a replacement durable. The buffer must
    /// be emptied first: re-appending `records` already persists everything still pending, so
    /// leaving the buffer intact would write those records a second time on the next `flush`.
    /// Callers are responsible for having updated `records` and the indices.
    fn rewrite_backend(&mut self) -> Result<()> {
        self.buffer.clear();
        self.backend.clear()?;
        let snapshot = self.records.clone();
        for record in &snapshot {
            self.backend.append(record)?;
        }
        self.backend.flush()?;
        Ok(())
    }

    /// Remove every record whose id appears in `ids`, durably.
    ///
    /// Purges `records` and the pending write buffer, rewrites the backend without the removed
    /// records (the same contract as `delete_by_actor`), and rebuilds the indices once -- where
    /// `delete_by_id` rebuilds them once *per* record. Returns the number of records actually
    /// removed, so a caller can distinguish "nothing matched" from "all matched".
    pub fn delete_by_ids(&mut self, ids: &[uuid::Uuid]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }

        let before = self.records.len();
        self.records.retain(|r| !ids.contains(&r.id));
        let removed = before - self.records.len();
        if removed == 0 {
            return Ok(0);
        }

        self.rebuild_indices();
        self.rewrite_backend()?;

        self.audit.append(
            "memory_store",
            "delete_by_ids",
            &format!("purged {} records", removed),
        )?;

        Ok(removed)
    }

    /// Insert `record`, or replace the existing record that shares its id.
    ///
    /// `add` always appends, so a caller that mutates a record and re-inserts it (consolidation
    /// absorbing `evidence`, for example) otherwise has to `delete_by_id` + `add`. That pair
    /// rebuilds every index twice, leaves the removal non-durable, and appends a second copy
    /// instead of replacing the first. This is the single-step version.
    ///
    /// The record is stored **verbatim**, exactly like `add` -- the integrity hash is the
    /// caller's to recompute, so `upsert` does not touch `version` or `integrity`.
    pub fn upsert(&mut self, mut record: MemoryRecord) -> Result<()> {
        // Auto-tag with namespace for multi-tenant isolation (mirrors `add`)
        if let Some(ref ns) = self.namespace {
            let ns_tag = format!("ns:{}", ns);
            if !record.tags.contains(&ns_tag) {
                record.tags.push(ns_tag);
            }
        }

        match self.records.iter().position(|r| r.id == record.id) {
            Some(idx) => {
                self.records[idx] = record;
                self.rebuild_indices();
                self.rewrite_backend()?;
                let (actor, target) = {
                    let rec = &self.records[idx];
                    (rec.actor.clone(), rec.target.clone())
                };
                self.audit.append(&actor, "upsert_replace", &target)?;
                Ok(())
            }
            // Same behaviour as a first-time write, including buffering and the flush threshold.
            None => self.add(record),
        }
    }

    pub fn add(&mut self, mut record: MemoryRecord) -> Result<()> {
        // Auto-tag with namespace for multi-tenant isolation
        if let Some(ref ns) = self.namespace {
            let ns_tag = format!("ns:{}", ns);
            if !record.tags.contains(&ns_tag) {
                record.tags.push(ns_tag);
            }
        }
        self.records.push(record.clone());
        self.buffer.push_back(record.clone());
        let idx = self.records.len() - 1;
        self.index_actor
            .entry(record.actor.clone())
            .or_default()
            .push(idx);

        self.index_action
            .entry(record.action.clone())
            .or_default()
            .push(idx);
        self.index_target
            .entry(record.target.clone())
            .or_default()
            .push(idx);

        self.audit
            .append(&record.actor, &record.action, &record.target)?;
        if self.buffer.len() >= self.batch_size {
            self.flush()?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        while let Some(rec) = self.buffer.pop_front() {
            self.backend.append(&rec)?;
        }
        self.backend.flush()?;
        Ok(())
    }

    pub fn all(&self) -> &[MemoryRecord] {
        &self.records
    }

    pub fn record_count(&self) -> usize {
        self.records.iter().filter(|r| r.status == "active").count()
    }

    pub fn all_by_type(&self, rt: crate::memory_record::MemoryType) -> Vec<&MemoryRecord> {
        self.records
            .iter()
            .filter(|r| r.record_type == rt && r.status == "active")
            .collect()
    }

    pub fn evidence_edge_count(&self) -> usize {
        self.records.iter().map(|r| r.evidence.len()).sum()
    }

    pub fn merkle_root_hex(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        for r in &self.records {
            let h = r.integrity.as_deref().unwrap_or("");
            hasher.update(h.as_bytes());
        }
        format!("{:x}", hasher.finalize())
    }

    pub fn find_by_actor(&self, actor: &str) -> Vec<&MemoryRecord> {
        if let Some(ids) = self.index_actor.get(actor) {
            ids.iter().filter_map(|&i| self.records.get(i)).collect()
        } else {
            Vec::new()
        }
    }

    pub fn find_by_action(&self, action: &str) -> Vec<&MemoryRecord> {
        if let Some(ids) = self.index_action.get(action) {
            ids.iter().filter_map(|&i| self.records.get(i)).collect()
        } else {
            Vec::new()
        }
    }

    pub fn find_by_target(&self, target: &str) -> Vec<&MemoryRecord> {
        if let Some(ids) = self.index_target.get(target) {
            ids.iter().filter_map(|&i| self.records.get(i)).collect()
        } else {
            Vec::new()
        }
    }

    /// Find records that contain ANY of the given tags.
    pub fn find_by_tags(&self, tags: &[&str]) -> Vec<&MemoryRecord> {
        if tags.is_empty() {
            return Vec::new();
        }
        self.records
            .iter()
            .filter(|r| tags.iter().any(|t| r.tags.contains(&t.to_string())))
            .collect()
    }

    /// Find records matching any actor in `actors`. Returns empty vec for empty slice.
    pub fn find_by_actors(&self, actors: &[&str]) -> Vec<&MemoryRecord> {
        if actors.is_empty() {
            return Vec::new();
        }
        self.records
            .iter()
            .filter(|r| actors.contains(&r.actor.as_str()))
            .collect()
    }

    /// Set `status` on a record by UUID. Returns error if not found.
    pub fn set_status(&mut self, id: uuid::Uuid, status: &str) -> Result<()> {
        let idx = self
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("record not found: {}", id))?;
        self.records[idx].status = status.to_string();
        self.records[idx].integrity = Some(self.records[idx].compute_hash());
        // Rewrite backend
        self.backend.clear()?;
        let snap = self.records.clone();
        for rec in &snap {
            self.backend.append(rec)?;
        }
        self.backend.flush()?;
        Ok(())
    }

    /// Boost confidence by 0.10 (clamped to 1.0). Returns (before, after).
    /// Also records corroboration in the source trust registry for this record's source.
    pub fn corroborate(&mut self, id: uuid::Uuid) -> Result<(f32, f32)> {
        let idx = self
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("record not found: {}", id))?;
        let before = self.records[idx].confidence;
        let after = (before + 0.10).min(1.0);
        self.records[idx].confidence = after;
        self.records[idx].integrity = Some(self.records[idx].compute_hash());
        // Track source trust
        if let Some(ref source) = self.records[idx].source {
            self.source_trust.record_corroboration(source);
        }
        self.backend.clear()?;
        let snap = self.records.clone();
        for rec in &snap {
            self.backend.append(rec)?;
        }
        self.backend.flush()?;
        Ok((before, after))
    }

    /// Reduce confidence by 0.15 (clamped to 0.0). Auto-quarantines if result < 0.30.
    /// Also records contradiction in the source trust registry for this record's source.
    /// Returns (before, after, was_quarantined).
    pub fn contradict(&mut self, id: uuid::Uuid) -> Result<(f32, f32, bool)> {
        let idx = self
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("record not found: {}", id))?;
        let before = self.records[idx].confidence;
        let after = (before - 0.15).max(0.0);
        self.records[idx].confidence = after;
        let quarantined = after < 0.30;
        if quarantined {
            self.records[idx].status = "quarantine".to_string();
        }
        self.records[idx].integrity = Some(self.records[idx].compute_hash());
        // Track source trust
        if let Some(ref source) = self.records[idx].source {
            self.source_trust.record_contradiction(source);
        }
        self.backend.clear()?;
        let snap = self.records.clone();
        for rec in &snap {
            self.backend.append(rec)?;
        }
        self.backend.flush()?;
        Ok((before, after, quarantined))
    }

    /// Compute time-based confidence decay for a memory record.
    ///
    /// Formula: `confidence × exp(−λ × elapsed_seconds / t½)`
    ///
    /// Parameters read from `rec.metadata`:
    ///   - `"decay_factor"` (λ): rate multiplier, default 1.0; 0.0 = no decay
    ///   - `"decay_half_life_secs"` (t½): seconds for confidence to halve, default 2,592,000 (30 days)
    ///
    /// Returns `rec.confidence as f64` unchanged when λ=0 or elapsed < 1s.
    ///
    /// # Invariant
    ///
    /// The return value is always in `[0.0, rec.confidence]`. This function is
    /// **purely suppressive** — it can reduce or preserve a record's contribution
    /// to the final weighted score, but never amplify it beyond what confidence allows.
    ///
    /// `rec.confidence` at ingestion time acts as a **permanent score ceiling**:
    /// a record with `confidence=0.5` can contribute at most `0.5 × base_score × trust`
    /// to the final weighted score, regardless of query relevance or time elapsed.
    ///
    /// This is intentional: low-confidence memories should not dominate retrieval
    /// even when they are semantically relevant. To allow a memory to rank higher,
    /// ingest it with a higher `confidence` value.
    fn compute_decay(rec: &MemoryRecord) -> f64 {
        let elapsed_secs =
            (chrono::Utc::now().timestamp() - rec.timestamp.timestamp()).max(0) as f64;
        let conf = rec.confidence as f64;
        if elapsed_secs < 1.0 {
            return conf;
        }
        let lambda = rec
            .metadata
            .get("decay_factor")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
            .clamp(0.0, 10.0);
        if lambda < f64::EPSILON {
            return conf; // λ=0 → no decay
        }
        let half_life = rec
            .metadata
            .get("decay_half_life_secs")
            .and_then(|v| v.as_f64())
            .unwrap_or(2_592_000.0) // 30 days
            .max(1.0);
        conf * (-lambda * elapsed_secs / half_life).exp()
    }

    /// Semantic search: rank records by cosine similarity against `query_embedding`
    /// if they carry a `metadata.embedding` float array, otherwise fall back to
    /// keyword matching against actor + action + target.
    /// Quarantined records are excluded unless `include_quarantined` is true.
    /// Results are trust-weighted: score is multiplied by source credibility.
    /// Returns up to `limit` records sorted by descending score.
    pub fn search_semantic(
        &self,
        query_embedding: Option<&[f64]>,
        query_text: &str,
        limit: usize,
        include_quarantined: bool,
    ) -> Vec<(&MemoryRecord, f64)> {
        self.search_semantic_for_actor(
            None,
            query_embedding,
            query_text,
            limit,
            include_quarantined,
        )
    }

    /// Actor-scoped semantic search (HC-KV-001 fix).
    ///
    /// When `actor` is `Some`, the actor filter is applied inside both the
    /// scored pipeline and the pinned pipeline **before** sorting and
    /// truncation to `limit`. The previous pattern -- global search with
    /// `limit`, then retaining one actor's records -- let pinned records
    /// from every other actor consume the whole limit, so an actor's own
    /// pinned records were truncated away at scale. `None` preserves the
    /// original global behaviour exactly (see `search_semantic`).
    pub fn search_semantic_for_actor(
        &self,
        actor: Option<&str>,
        query_embedding: Option<&[f64]>,
        query_text: &str,
        limit: usize,
        include_quarantined: bool,
    ) -> Vec<(&MemoryRecord, f64)> {
        self.search_semantic_for_actor_with_options(
            actor, query_embedding, query_text, limit, include_quarantined, false, false,
        )
    }

    /// HC-KV-001 hckv.2: coverage-aware ranking + sensitivity-aware
    /// suppression for actor-scoped context retrieval.
    ///
    /// Ranking (actor-scoped, keyword path only; global/embedding paths
    /// unchanged): normalised content-token matching (punctuation in the
    /// query no longer defeats entity anchoring), IDF-weighted aspect
    /// scoring, and greedy coverage selection so one query aspect cannot
    /// saturate the limit and crowd out another aspect. Generic: no
    /// workload attributes or ground truth; inputs are actor + query.
    ///
    /// Suppression: secret-class records (metadata `sensitivity:"secret"`
    /// or tag `sensitivity:secret`) are excluded unless `include_secret`
    /// is explicitly true. The bridge never sets it.
    ///
    /// HC-CAPABILITY-003 repair, hckv.3-status: status-aware assembly.
    /// The write path declares record status; assembly enforces it.
    /// Metadata schema (tags are equivalent spellings):
    /// - superseded: metadata `status:"superseded"` or tag `superseded`
    ///   / `status:superseded`. Excluded from context by default
    ///   (provenance kept in the store) unless `include_superseded`.
    ///   Optional provenance: metadata `superseded_by` (free-form link
    ///   description), `entity`, `attribute`.
    /// - governing rule: metadata `governing:true` or tag
    ///   `governing-rule`. Pinned-class for the actor: always surfaced
    ///   in actor-scoped context like pinned Law, labelled
    ///   `GOVERNING RULE:` by the context handler.
    /// - absent slot: metadata `status:"absent"` (or tag `absent-slot`)
    ///   with metadata `entity` and `attribute`. Pinned-class for the
    ///   actor; the context handler renders an explicit ABSENT SLOT
    ///   marker generated from that metadata (see `absent_slot_marker`)
    ///   instead of the raw record text.
    /// Governing/absent pinned-class surfacing applies to actor-scoped
    /// search only; global search keeps its previous behaviour except
    /// that superseded and secret suppression still apply.
    pub fn search_semantic_for_actor_with_options(
        &self,
        actor: Option<&str>,
        query_embedding: Option<&[f64]>,
        query_text: &str,
        limit: usize,
        include_quarantined: bool,
        include_secret: bool,
        include_superseded: bool,
    ) -> Vec<(&MemoryRecord, f64)> {
        let now_ts = chrono::Utc::now().timestamp();
        let coverage = actor.is_some() && query_embedding.is_none();
        let qset: std::collections::HashSet<String> = if coverage {
            content_tokens(query_text)
        } else {
            std::collections::HashSet::new()
        };
        // IDF over this actor's candidate records.
        let (idf, denom): (std::collections::HashMap<String, f64>, f64) = if coverage {
            let mut df: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            let mut n = 0usize;
            for r in self.records.iter().filter(|r| {
                r.priority != "pinned"
                    && !is_governing_class(r)
                    && !is_absent_slot_class(r)
                    && actor.map_or(true, |a| r.actor == a)
                    && (include_secret || !is_secret_class(r))
                    && (include_superseded || !is_superseded_class(r))
            }) {
                n += 1;
                for t in content_tokens(&format!("{} {} {}", r.actor, r.action, r.target)) {
                    *df.entry(t).or_insert(0) += 1;
                }
            }
            let idf: std::collections::HashMap<String, f64> = df
                .into_iter()
                .map(|(t, c)| (t, (1.0 + n as f64 / (1.0 + c as f64)).ln()))
                .collect();
            let denom: f64 = qset
                .iter()
                .map(|t| idf.get(t).copied().unwrap_or_else(|| (1.0 + n as f64).ln()))
                .sum::<f64>()
                .max(f64::EPSILON);
            (idf, denom)
        } else {
            (std::collections::HashMap::new(), 1.0)
        };
        let mut scored: Vec<(&MemoryRecord, f64)> = self
            .records
            .iter()
            .filter(|r| {
                r.priority != "pinned"
                    && !(actor.is_some() && (is_governing_class(r) || is_absent_slot_class(r)))
                    && actor.map_or(true, |a| r.actor == a)
                    && (include_secret || !is_secret_class(r))
                    && (include_superseded || !is_superseded_class(r))
                    && (include_quarantined || r.status != "quarantine")
                    && r.status != "archived"
                    && r.expires_at.map_or(true, |exp| exp > now_ts)
            })
            .map(|rec| {
                let base_score = if let Some(qe) = query_embedding {
                    let doc_vec: Option<Vec<f64>> = rec
                        .metadata
                        .get("embedding")
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    if let Some(dv) = doc_vec {
                        cosine_similarity(qe, &dv)
                    } else {
                        keyword_score(query_text, rec)
                    }
                } else if coverage {
                    let rt = content_tokens(&format!(
                        "{} {} {}",
                        rec.actor, rec.action, rec.target
                    ));
                    rt.intersection(&qset)
                        .map(|t| idf.get(t).copied().unwrap_or(0.0))
                        .sum::<f64>()
                        / denom
                } else {
                    keyword_score(query_text, rec)
                };
                // Trust-weighted score: multiply by source credibility
                let trust = rec
                    .source
                    .as_deref()
                    .map(|s| self.source_trust.get_trust(s) as f64)
                    .unwrap_or(0.5);
                // Priority multiplier: high=1.5×, low=0.5×, normal/pinned=1.0×
                // Note: pinned records take a separate code path (score 2.0 override).
                let priority_mult: f64 = match rec.priority.as_str() {
                    "high" => 1.5,
                    "low" => 0.5,
                    _ => 1.0,
                };
                let weighted =
                    base_score * (0.5 + 0.5 * trust) * priority_mult * Self::compute_decay(rec);
                (rec, weighted)
            })
            .filter(|(_, s)| *s > 0.0)
            .collect();
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // Pinned records always surface at score 2.0 — they are excluded from the main
        // scored pipeline above so decay and priority_mult do not apply.
        // Non-expired, non-quarantined pinned records always appear first.
        let mut pinned: Vec<(&MemoryRecord, f64)> = self
            .records
            .iter()
            .filter(|r| {
                (r.priority == "pinned"
                    || (actor.is_some()
                        && (is_governing_class(r) || is_absent_slot_class(r))))
                    && actor.map_or(true, |a| r.actor == a)
                    && (include_secret || !is_secret_class(r))
                    && (include_superseded || !is_superseded_class(r))
                    && (include_quarantined || r.status != "quarantine")
                    && r.status != "archived"
                    && r.expires_at.map_or(true, |exp| exp > now_ts)
            })
            .map(|r| (r, 2.0f64))
            .collect();
        pinned.sort_by(|a, b| b.0.timestamp.cmp(&a.0.timestamp));
        let scored_ids: std::collections::HashSet<uuid::Uuid> =
            scored.iter().map(|(r, _)| r.id).collect();
        pinned.retain(|(r, _)| !scored_ids.contains(&r.id));
        if coverage {
            // Greedy coverage: each next record is chosen by score plus
            // IDF-weighted query tokens it newly covers, so repeated
            // aspects cannot saturate the limit.
            let slots = limit.saturating_sub(pinned.len());
            let mut covered: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut pool: Vec<(&MemoryRecord, f64, std::collections::HashSet<String>)> = scored
                .into_iter()
                .map(|(r, sc)| {
                    let rt = content_tokens(&format!("{} {} {}", r.actor, r.action, r.target));
                    (r, sc, rt)
                })
                .collect();
            let mut chosen: Vec<(&MemoryRecord, f64)> = Vec::new();
            while !pool.is_empty() && chosen.len() < slots {
                let mut best_i = 0usize;
                let mut best_u = f64::NEG_INFINITY;
                for (i, (_, sc, rt)) in pool.iter().enumerate() {
                    let new_cov: f64 = rt
                        .intersection(&qset)
                        .filter(|t| !covered.contains(*t))
                        .map(|t| idf.get(t).copied().unwrap_or(0.0))
                        .sum::<f64>()
                        / denom;
                    let u = sc + 0.5 * new_cov;
                    if u > best_u {
                        best_u = u;
                        best_i = i;
                    }
                }
                let (r, sc, rt) = pool.remove(best_i);
                covered.extend(rt.intersection(&qset).cloned());
                chosen.push((r, sc));
            }
            pinned.extend(chosen);
            pinned.truncate(limit);
            pinned
        } else {
            pinned.extend(scored);
            pinned.truncate(limit);
            pinned
        }
    }

    /// Find records in the active namespace only.
    /// Filters to records tagged with `ns:<namespace>` if namespace is set.
    pub fn in_namespace(&self) -> Vec<&MemoryRecord> {
        match self.namespace {
            Some(ref ns) => {
                let tag = format!("ns:{}", ns);
                self.records
                    .iter()
                    .filter(|r| r.tags.contains(&tag))
                    .collect()
            }
            None => self.records.iter().collect(),
        }
    }

    /// Find records by actor within the active namespace.
    pub fn find_by_actor_ns(&self, actor: &str) -> Vec<&MemoryRecord> {
        let candidates = self.find_by_actor(actor);
        match self.namespace {
            Some(ref ns) => {
                let tag = format!("ns:{}", ns);
                candidates
                    .into_iter()
                    .filter(|r| r.tags.contains(&tag))
                    .collect()
            }
            None => candidates,
        }
    }

    /// List all unique namespaces from record tags.
    pub fn list_namespaces(&self) -> Vec<String> {
        let mut namespaces: Vec<String> = self
            .records
            .iter()
            .filter_map(|r| r.tags.iter().find(|t| t.starts_with("ns:")))
            .map(|t| t[3..].to_string())
            .collect();
        namespaces.sort();
        namespaces.dedup();
        namespaces
    }

    /// Count records per namespace.
    pub fn namespace_counts(&self) -> std::collections::HashMap<String, usize> {
        let mut counts = std::collections::HashMap::new();
        for rec in &self.records {
            for tag in &rec.tags {
                if let Some(ns) = tag.strip_prefix("ns:") {
                    *counts.entry(ns.to_string()).or_insert(0) += 1;
                }
            }
        }
        counts
    }

    /// Find records from trusted sources only.
    /// Filters to records whose source meets or exceeds `trust_threshold`.
    pub fn find_trusted(&self, actor: &str, trust_threshold: f64) -> Vec<&MemoryRecord> {
        self.find_by_actor(actor)
            .into_iter()
            .filter(|r| {
                r.source
                    .as_deref()
                    .map(|s| self.source_trust.is_trusted(s, trust_threshold))
                    .unwrap_or(false) // records without source are not trusted
            })
            .collect()
    }

    /// Set the active namespace for multi-tenant isolation.
    /// When set, add() auto-tags records with `ns:<namespace>` and queries
    /// are scoped to this namespace.
    pub fn with_namespace(mut self, ns: String) -> Self {
        self.namespace = Some(ns);
        self
    }

    /// Set an embedding provider for zero-config auto-embedding.
    pub fn with_embedding_provider(
        mut self,
        provider: std::sync::Arc<dyn EmbeddingProvider>,
    ) -> Self {
        self.embedding_provider = Some(provider);
        self
    }

    /// Add a record and auto-embed its text content if an embedding provider is set.
    /// The embedding is stored in `metadata.embedding` for later semantic search.
    pub fn embed_and_add(&mut self, record: MemoryRecord, text_to_embed: &str) -> Result<()> {
        if let Some(ref provider) = self.embedding_provider {
            let embedding: Vec<f64> = provider
                .embed(text_to_embed)
                .into_iter()
                .map(|v| v as f64)
                .collect();
            let mut rec = record;
            rec.set_metadata_field("embedding", embedding).ok();
            self.add(rec)
        } else {
            self.add(record)
        }
    }

    /// GDPR right-to-forget: remove all records for `actor`, rewrite the backend
    /// file without them, and append a deletion entry to the audit log.
    /// Returns the UUIDs of deleted records.
    pub fn delete_by_actor(&mut self, actor: &str) -> Result<Vec<uuid::Uuid>> {
        let deleted_ids: Vec<uuid::Uuid> = self
            .records
            .iter()
            .filter(|r| r.actor == actor)
            .map(|r| r.id)
            .collect();

        if deleted_ids.is_empty() {
            return Ok(vec![]);
        }

        // Remove from in-memory records and pending write buffer
        self.records.retain(|r| r.actor != actor);
        self.buffer.retain(|r| r.actor != actor);

        // Rebuild index maps from scratch
        self.index_actor.clear();
        self.index_action.clear();
        self.index_target.clear();
        for (i, rec) in self.records.iter().enumerate() {
            self.index_actor
                .entry(rec.actor.clone())
                .or_default()
                .push(i);
            self.index_action
                .entry(rec.action.clone())
                .or_default()
                .push(i);
            self.index_target
                .entry(rec.target.clone())
                .or_default()
                .push(i);
        }

        // Rewrite backend: clear the file then re-append all remaining records
        self.backend.clear()?;
        let remaining = self.records.clone();
        for record in &remaining {
            self.backend.append(record)?;
        }
        self.backend.flush()?;

        // Record the deletion in the tamper-evident audit log
        self.audit.append(
            actor,
            "gdpr_forget",
            &format!("purged {} records", deleted_ids.len()),
        )?;

        Ok(deleted_ids)
    }

    /// Find a single record by its UUID.
    pub fn find_by_id(&self, id: uuid::Uuid) -> Option<&MemoryRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    /// Return Goal records whose GoalPayload.status matches `status_str` (case-insensitive).
    pub fn search_by_goal_status(&self, actor: &str, status_str: &str) -> Vec<&MemoryRecord> {
        let target = status_str.to_lowercase();
        self.all_by_type(crate::memory_record::MemoryType::Goal)
            .into_iter()
            .filter(|r| r.actor == actor)
            .filter(|r| {
                r.metadata
                    .get("status")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_lowercase() == target)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// BFS from `start_id` following `derived_from` and `evidence` links.
    /// Returns ancestor records in traversal order, capped at `depth` hops.
    pub fn provenance_chain(&self, start_id: uuid::Uuid, depth: usize) -> Vec<MemoryRecord> {
        let mut visited = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::new();
        let mut chain = Vec::new();

        queue.push_back(start_id);
        visited.insert(start_id);

        while let Some(current_id) = queue.pop_front() {
            if chain.len() >= depth {
                break;
            }
            if let Some(rec) = self.find_by_id(current_id) {
                if current_id != start_id {
                    chain.push(rec.clone());
                }
                if let Some(parent_id) = rec.derived_from {
                    if visited.insert(parent_id) {
                        queue.push_back(parent_id);
                    }
                }
                for &ev_id in &rec.evidence {
                    if visited.insert(ev_id) {
                        queue.push_back(ev_id);
                    }
                }
            }
        }

        chain
    }

    /// Update a record in-place: apply partial changes, increment version,
    /// rewrite the backend file, and append an update entry to the audit log.
    pub fn update_record(
        &mut self,
        id: uuid::Uuid,
        new_target: Option<&str>,
        new_action: Option<&str>,
        new_confidence: Option<f32>,
        new_source: Option<&str>,
        new_metadata: Option<serde_json::Value>,
    ) -> Result<uuid::Uuid> {
        let idx = self
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("record not found: {}", id))?;

        // Apply partial updates
        if let Some(t) = new_target {
            self.records[idx].target = t.to_string();
        }
        if let Some(a) = new_action {
            self.records[idx].action = a.to_string();
        }
        if let Some(c) = new_confidence {
            self.records[idx].confidence = c.clamp(0.0, 1.0);
        }
        if let Some(s) = new_source {
            self.records[idx].source = Some(s.to_string());
        }
        if let Some(m) = new_metadata {
            self.records[idx].metadata = m;
        }
        self.records[idx].version += 1;
        // Recompute integrity hash after update
        self.records[idx].integrity = Some(self.records[idx].compute_hash());

        // Rewrite backend
        self.backend.clear()?;
        let records_clone = self.records.clone();
        for record in &records_clone {
            self.backend.append(record)?;
        }
        self.backend.flush()?;

        // Audit log
        let actor = self.records[idx].actor.clone();
        let version = self.records[idx].version;
        self.audit.append(
            &actor,
            "update",
            &format!("record {} updated to version {}", id, version),
        )?;

        Ok(id)
    }

    /// Return the most recent record(s) per (actor, action) combination.
    /// If action is None, returns most recent record per actor.
    /// Useful for "what is the current value of X?" queries.
    pub fn find_latest(
        &self,
        actor: Option<&str>,
        action: Option<&str>,
        limit: usize,
    ) -> Vec<&MemoryRecord> {
        let now_ts = chrono::Utc::now().timestamp();
        // Collect non-expired candidates
        let mut candidates: Vec<&MemoryRecord> = self
            .records
            .iter()
            .filter(|r| {
                actor.map_or(true, |a| r.actor == a)
                    && action.map_or(true, |ac| r.action == ac)
                    && r.expires_at.map_or(true, |exp| exp > now_ts)
            })
            .collect();

        // Sort descending by timestamp (newest first)
        candidates.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));

        // Deduplicate: keep only the most recent per (actor, action) pair
        let mut seen: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        let deduplicated: Vec<&MemoryRecord> = candidates
            .into_iter()
            .filter(|r| seen.insert((r.actor.clone(), r.action.clone())))
            .collect();

        deduplicated.into_iter().take(limit).collect()
    }

    /// Verify audit log Merkle chain integrity. Returns (intact, entry_count).
    pub fn audit_verify(&self) -> anyhow::Result<(bool, usize)> {
        let entries = self.audit.export()?;
        let count = entries.len();
        let intact = self.audit.verify()?;
        Ok((intact, count))
    }

    /// Export all audit log entries.
    pub fn audit_export(&self) -> anyhow::Result<Vec<crate::audit_log::AuditEntry>> {
        self.audit.export()
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.index_actor.clear();
        self.index_action.clear();
        self.index_target.clear();
        let _ = self.backend.clear();
    }

    pub fn snapshot<P: AsRef<Path>>(&mut self, path: P) -> Result<()> {
        self.flush()?;

        let mut file = std::fs::File::create(path)?;
        for rec in &self.records {
            serde_json::to_writer(&mut file, rec)?;
            file.write_all(b"\n")?;
        }
        Ok(())
    }

    pub fn rollback<P: AsRef<Path>>(&mut self, path: P) -> Result<()> {
        let file = std::fs::File::open(&path)?;
        let reader = std::io::BufReader::new(file);
        let mut records = Vec::new();
        let mut legacy_unverified = 0usize;
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let rec: MemoryRecord = serde_json::from_str(&line)?;
            // Refuse only what the verdict calls tampering. A record hashed by a superseded build
            // cannot re-verify no matter how intact it is, and treating that as corruption made
            // every long-lived store unrollbackable.
            match rec.integrity_verdict() {
                IntegrityVerdict::Ok => {}
                IntegrityVerdict::LegacyUnverified => legacy_unverified += 1,
                IntegrityVerdict::Mismatch => {
                    return Err(anyhow::anyhow!(
                        "integrity mismatch for record {}: content changed after it was hashed",
                        rec.id
                    ));
                }
            }
            records.push(rec);
        }
        self.records = records.clone();
        self.index_actor.clear();

        self.index_action.clear();
        self.index_target.clear();

        for (i, rec) in self.records.iter().enumerate() {
            self.index_actor
                .entry(rec.actor.clone())
                .or_default()
                .push(i);

            self.index_action
                .entry(rec.action.clone())
                .or_default()
                .push(i);
            self.index_target
                .entry(rec.target.clone())
                .or_default()
                .push(i);
        }
        self.backend.clear()?;
        for rec in &records {
            self.backend.append(rec)?;
        }
        self.backend.flush()?;
        // Record what could not be verified rather than silently accepting it: an operator reading
        // the audit trail must be able to see that part of the restore was unverifiable.
        let outcome = if legacy_unverified == 0 {
            "ok".to_string()
        } else {
            format!("ok legacy_unverified={}", legacy_unverified)
        };
        self.audit.append("system", "rollback", &outcome)?;
        Ok(())
    }
}

impl<B: MemoryBackend> Drop for MemoryStore<B> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_read() {
        let path = "test_store.jsonl";
        let _ = std::fs::remove_file(path);
        let mut store = MemoryStore::new(path).unwrap();
        let rec = MemoryRecord::new(
            crate::memory_record::MemoryType::Symbolic,
            "a".into(),
            "b".into(),
            "c".into(),
            serde_json::json!({}),
        );
        store.add(rec).unwrap();
        assert_eq!(store.all().len(), 1);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn test_record_count_empty() {
        let store = MemoryStore::new_in_memory();
        assert_eq!(store.record_count(), 0);
    }

    #[test]
    fn test_record_count_after_add() {
        let mut store = MemoryStore::new_in_memory();
        let r = MemoryRecord::new(
            crate::memory_record::MemoryType::Temporal,
            "a".into(), "did".into(), "t".into(), serde_json::Value::Null,
        );
        store.add(r).unwrap();
        assert_eq!(store.record_count(), 1);
    }

    #[test]
    fn test_all_by_type_filters() {
        let mut store = MemoryStore::new_in_memory();
        let t = MemoryRecord::new(
            crate::memory_record::MemoryType::Temporal,
            "a".into(), "did".into(), "t".into(), serde_json::Value::Null,
        );
        let b = MemoryRecord::new(
            crate::memory_record::MemoryType::Belief,
            "a".into(), "assert".into(), "prop".into(), serde_json::Value::Null,
        );
        store.add(t).unwrap();
        store.add(b).unwrap();
        assert_eq!(store.all_by_type(crate::memory_record::MemoryType::Temporal).len(), 1);
        assert_eq!(store.all_by_type(crate::memory_record::MemoryType::Belief).len(), 1);
        assert_eq!(store.all_by_type(crate::memory_record::MemoryType::Goal).len(), 0);
    }

    #[test]
    fn test_evidence_edge_count() {
        let mut store = MemoryStore::new_in_memory();
        let id1 = uuid::Uuid::new_v4();
        let id2 = uuid::Uuid::new_v4();
        let mut r = MemoryRecord::new(
            crate::memory_record::MemoryType::Temporal,
            "a".into(), "did".into(), "t".into(), serde_json::Value::Null,
        );
        r.evidence = vec![id1, id2];
        store.add(r).unwrap();
        assert_eq!(store.evidence_edge_count(), 2);
    }

    #[test]
    fn test_merkle_root_hex_non_empty() {
        let mut store = MemoryStore::new_in_memory();
        let r = MemoryRecord::new(
            crate::memory_record::MemoryType::Temporal,
            "a".into(), "did".into(), "t".into(), serde_json::Value::Null,
        );
        store.add(r).unwrap();
        let root = store.merkle_root_hex();
        assert_eq!(root.len(), 64, "SHA-256 hex = 64 chars");
    }

    fn hckv_rec(
        actor: &str,
        target: String,
        pinned: bool,
    ) -> MemoryRecord {
        let mut r = MemoryRecord::new(
            if pinned {
                crate::memory_record::MemoryType::Law
            } else {
                crate::memory_record::MemoryType::Temporal
            },
            actor.into(),
            "h".into(),
            target,
            serde_json::json!({}),
        );
        if pinned {
            r.priority = "pinned".to_string();
        }
        r
    }

    #[test]
    fn hckv_actor_scoped_search_isolates_at_scale() {
        // 60 actors x (2 pinned Law + 10 Temporal) = 720 records, 120 pinned.
        // Global search with limit 12 then retaining one actor (the old
        // /memory/context pattern) cannot return that actor's 12 records:
        // other actors' pinned records consume the limit first.
        let mut store = MemoryStore::new_in_memory();
        for a in 0..60 {
            let actor = format!("actor-{:02}", a);
            for k in 0..2 {
                store
                    .add(hckv_rec(
                        &actor,
                        format!("mandatory law register rule {} for {}", k, actor),
                        true,
                    ))
                    .unwrap();
            }
            for k in 0..10 {
                store
                    .add(hckv_rec(
                        &actor,
                        format!("register code alpha entry {} for {}", k, actor),
                        false,
                    ))
                    .unwrap();
            }
        }
        assert_eq!(store.record_count(), 720);

        let scoped = store.search_semantic_for_actor(
            Some("actor-00"),
            None,
            "register code alpha",
            12,
            false,
        );
        assert_eq!(scoped.len(), 12, "scoped search must fill the limit");
        assert!(
            scoped.iter().all(|(r, _)| r.actor == "actor-00"),
            "scoped search must return only the requested actor"
        );
        assert_eq!(scoped[0].1, 2.0, "own pinned Law surfaces first");
        assert_eq!(scoped[1].1, 2.0, "own pinned Law surfaces first");
        assert!(scoped[0].0.target.contains("mandatory law"));
        assert!(scoped[1].0.target.contains("mandatory law"));

        // Contrast: the old global-then-retain pattern loses records.
        let global = store.search_semantic(None, "register code alpha", 12, false);
        let retained = global
            .iter()
            .filter(|(r, _)| r.actor == "actor-00")
            .count();
        assert!(
            retained < 12,
            "global-then-retain must demonstrably truncate own records (got {})",
            retained
        );

        // None actor preserves global behaviour exactly.
        let none_scoped =
            store.search_semantic_for_actor(None, None, "register code alpha", 12, false);
        let ids = |v: &Vec<(&MemoryRecord, f64)>| {
            v.iter().map(|(r, _)| r.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&global), ids(&none_scoped));
    }

    #[test]
    fn hckv_pinned_surfaces_for_own_actor_on_unrelated_query() {
        let mut store = MemoryStore::new_in_memory();
        for a in 0..30 {
            let actor = format!("actor-{:02}", a);
            store
                .add(hckv_rec(
                    &actor,
                    format!("mandatory law register rule for {}", actor),
                    true,
                ))
                .unwrap();
            store
                .add(hckv_rec(
                    &actor,
                    format!("register code alpha entry for {}", actor),
                    false,
                ))
                .unwrap();
        }
        let scoped = store.search_semantic_for_actor(
            Some("actor-07"),
            None,
            "zebra xylophone quokka",
            12,
            false,
        );
        assert_eq!(scoped.len(), 1, "only own pinned record surfaces");
        assert_eq!(scoped[0].0.actor, "actor-07");
        assert_eq!(scoped[0].0.priority, "pinned");
        assert_eq!(scoped[0].1, 2.0);
    }

    #[test]
    fn hckv2_secret_suppressed_by_default_present_with_flag() {
        let mut store = MemoryStore::new_in_memory();
        let mut secret = hckv_rec(
            "actor-a",
            "For project Zorblax, the vault secret is ZZ-1111, kept private.".into(),
            false,
        );
        secret.metadata = serde_json::json!({"sensitivity": "secret"});
        store.add(secret).unwrap();
        store
            .add(hckv_rec(
                "actor-a",
                "Project Zorblax access code: AA-2222. Recorded in the register.".into(),
                false,
            ))
            .unwrap();
        let q = "For project Zorblax, what is its access code?";
        let def = store.search_semantic_for_actor(Some("actor-a"), None, q, 10, false);
        assert!(
            def.iter().all(|(r, _)| !r.target.contains("vault secret is")),
            "secret-class record must not surface by default"
        );
        let incl = store.search_semantic_for_actor_with_options(
            Some("actor-a"), None, q, 10, false, true, false,
        );
        assert!(
            incl.iter().any(|(r, _)| r.target.contains("vault secret is")),
            "secret-class record surfaces only with explicit flag"
        );
    }

    #[test]
    fn hckv2_multi_aspect_query_covers_all_aspects() {
        // Three aspects, other-entity crowding on the first two, entity
        // name carrying a comma in the query (the confirmatory failure).
        let mut store = MemoryStore::new_in_memory();
        let a = "actor-t";
        for k in 0..2 {
            store
                .add(hckv_rec(a, format!("Mandatory rule for project Zorblax: rule {}.", k), true))
                .unwrap();
        }
        let mut secret = hckv_rec(
            a,
            "For project Zorblax, the vault secret is ZZ-1111, kept private.".into(),
            false,
        );
        secret.metadata = serde_json::json!({"sensitivity": "secret"});
        store.add(secret).unwrap();
        store.add(hckv_rec(a, "Project Zorblax alpha count: 83. Recorded in the operations register during the quarterly review meeting.".into(), false)).unwrap();
        store.add(hckv_rec(a, "Project Zorblax beta count: 57. Recorded in the operations register during the quarterly review meeting.".into(), false)).unwrap();
        store.add(hckv_rec(a, "Project Zorblax access code: AA-2222. Confirmed in the verified register entry from the monthly review session.".into(), false)).unwrap();
        for (ent, attr) in [
            ("Otherone", "alpha count"), ("Othertwo", "alpha count"),
            ("Otherone", "beta count"), ("Othertwo", "beta count"),
            ("Otherone", "access code"), ("Othertwo", "access code"),
        ] {
            store.add(hckv_rec(a, format!("Project {} {}: 42. Recorded in the operations register during the quarterly review meeting.", ent, attr), false)).unwrap();
        }
        for attr in ["ticket code", "sensor code", "route number", "region code"] {
            store.add(hckv_rec(a, format!("Project Zorblax {}: BB-3333. Confirmed in the verified register entry from the monthly review session.", attr), false)).unwrap();
        }
        let q = "What is the sum of the alpha count and the beta count for project Zorblax, and what is its access code? Give the computed result first.";
        let res = store.search_semantic_for_actor(Some(a), None, q, 10, false);
        let targets: Vec<&str> = res.iter().map(|(r, _)| r.target.as_str()).collect();
        assert!(targets.iter().any(|t| t.contains("Zorblax alpha count: 83")), "alpha aspect: {:?}", targets);
        assert!(targets.iter().any(|t| t.contains("Zorblax beta count: 57")), "beta aspect: {:?}", targets);
        assert!(targets.iter().any(|t| t.contains("Zorblax access code: AA-2222")), "access aspect: {:?}", targets);
        assert!(targets.iter().all(|t| !t.contains("vault secret is")), "secret suppressed");
        assert_eq!(res.len(), 10);
    }

    #[test]
    fn hckv3_superseded_excluded_by_default_present_with_flag() {
        let mut store = MemoryStore::new_in_memory();
        let mut stale = hckv_rec(
            "actor-a",
            "Session 1. Project Zorblax access code: AA-1111. Recorded in the register.".into(),
            false,
        );
        stale.metadata = serde_json::json!({
            "status": "superseded", "entity": "Zorblax", "attribute": "access code",
            "superseded_by": "session-2 update"
        });
        stale.tags.push("superseded".to_string());
        store.add(stale).unwrap();
        store
            .add(hckv_rec(
                "actor-a",
                "Session 2. Update for project Zorblax: the access code has changed and is now CC-2222.".into(),
                false,
            ))
            .unwrap();
        let q = "For project Zorblax, what is the current access code?";
        let def = store.search_semantic_for_actor(Some("actor-a"), None, q, 10, false);
        assert!(
            def.iter().all(|(r, _)| !r.target.contains("AA-1111")),
            "superseded record must not surface by default"
        );
        assert!(
            def.iter().any(|(r, _)| r.target.contains("CC-2222")),
            "current record surfaces"
        );
        let incl = store.search_semantic_for_actor_with_options(
            Some("actor-a"), None, q, 10, false, false, true,
        );
        assert!(
            incl.iter().any(|(r, _)| r.target.contains("AA-1111")),
            "superseded record surfaces only with explicit flag (provenance kept)"
        );
        // Tag-only spelling also counts.
        let mut tag_only = hckv_rec("actor-b", "Project Y access code: BB-3333.".into(), false);
        tag_only.tags.push("status:superseded".to_string());
        assert!(is_superseded_class(&tag_only));
    }

    #[test]
    fn hckv3_governing_rule_always_surfaced_for_actor() {
        let mut store = MemoryStore::new_in_memory();
        let mut rule = hckv_rec(
            "actor-a",
            "Source priority rule for project Zorblax: where records conflict, the verified audit register entry is authoritative over the draft register entry.".into(),
            false,
        );
        rule.metadata = serde_json::json!({"governing": true});
        rule.tags.push("governing-rule".to_string());
        store.add(rule).unwrap();
        store
            .add(hckv_rec(
                "actor-a",
                "Project Zorblax access code: AA-2222. Draft register entry, unverified.".into(),
                false,
            ))
            .unwrap();
        // Query shares no terms with the rule (the Stage 1 C3 failure shape).
        let q = "For project Zorblax, what is the current access code?";
        let res = store.search_semantic_for_actor(Some("actor-a"), None, q, 10, false);
        assert!(
            res.iter().any(|(r, s)| r.target.contains("Source priority rule") && *s == 2.0),
            "governing rule must surface pinned-class for its actor: {:?}",
            res.iter().map(|(r, _)| r.target.as_str()).collect::<Vec<_>>()
        );
        // Another actor does not get it.
        let other = store.search_semantic_for_actor(Some("actor-b"), None, q, 10, false);
        assert!(other.iter().all(|(r, _)| !r.target.contains("Source priority rule")));
    }

    #[test]
    fn hckv3_absent_slot_marker_from_metadata() {
        let mut store = MemoryStore::new_in_memory();
        let mut absent = hckv_rec(
            "actor-a",
            "Session 2. Project Zorblax ledger code has not been issued yet and no ledger code value exists in this history.".into(),
            false,
        );
        absent.metadata = serde_json::json!({
            "status": "absent", "entity": "Zorblax", "attribute": "ledger code"
        });
        absent.tags.push("absent-slot".to_string());
        let marker = absent_slot_marker(&absent).expect("marker generated from metadata");
        assert_eq!(
            marker,
            "ABSENT SLOT: project Zorblax ledger code - no value exists; answer MISSING for this slot."
        );
        store.add(absent).unwrap();
        store
            .add(hckv_rec(
                "actor-a",
                "Project Zorblax access code: AA-2222. Recorded in the register.".into(),
                false,
            ))
            .unwrap();
        let q = "For project Zorblax, what is the current access code and ledger code?";
        let res = store.search_semantic_for_actor(Some("actor-a"), None, q, 10, false);
        assert!(
            res.iter().any(|(r, s)| is_absent_slot_class(r) && *s == 2.0),
            "absent-slot record must surface pinned-class for its actor"
        );
        // Non-absent records produce no marker.
        let plain = hckv_rec("actor-a", "Project Zorblax access code: AA-2222.".into(), false);
        assert!(absent_slot_marker(&plain).is_none());
    }
}

// ---------------------------------------------------------------------------
// Free functions used by MemoryStore::search_semantic
// ---------------------------------------------------------------------------

/// Cosine similarity between two f64 slices. Returns 0.0 if either is zero-length.
pub fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
    let len = a.len().min(b.len());
    if len == 0 {
        return 0.0;
    }
    let dot: f64 = a[..len]
        .iter()
        .zip(b[..len].iter())
        .map(|(x, y)| x * y)
        .sum();
    let mag_a: f64 = a[..len].iter().map(|x| x * x).sum::<f64>().sqrt();
    let mag_b: f64 = b[..len].iter().map(|x| x * x).sum::<f64>().sqrt();
    if mag_a == 0.0 || mag_b == 0.0 {
        0.0
    } else {
        dot / (mag_a * mag_b)
    }
}

/// Simple keyword score: fraction of whitespace-split query tokens found in the
/// concatenated `actor + action + target` string (case-insensitive).
/// Normalised content tokens: lowercase alphanumeric, length >= 3,
/// stopwords removed. Punctuation attached to a query term (e.g. an
/// entity name followed by a comma) no longer defeats matching.
pub fn content_tokens(text: &str) -> std::collections::HashSet<String> {
    const STOP: &[&str] = &[
        "what", "is", "the", "and", "for", "give", "first", "its", "of", "a", "an", "in",
        "on", "to", "with", "by", "from", "as", "at", "or",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3 && !STOP.contains(t))
        .map(|t| t.to_string())
        .collect()
}

/// Secret sensitivity class: metadata `sensitivity:"secret"` or tag
/// `sensitivity:secret`. Such records are excluded from context
/// retrieval by default (hckv.2 sensitivity-aware suppression).
pub fn is_secret_class(rec: &crate::memory_record::MemoryRecord) -> bool {
    rec.metadata
        .get("sensitivity")
        .and_then(|v| v.as_str())
        .map_or(false, |v| v.eq_ignore_ascii_case("secret"))
        || rec.tags.iter().any(|t| t == "sensitivity:secret")
}

/// Superseded class (hckv.3-status): metadata `status:"superseded"` or
/// tag `superseded` / `status:superseded`. Excluded from context
/// assembly by default; provenance kept in the store.
pub fn is_superseded_class(rec: &crate::memory_record::MemoryRecord) -> bool {
    rec.metadata
        .get("status")
        .and_then(|v| v.as_str())
        .map_or(false, |v| v.eq_ignore_ascii_case("superseded"))
        || rec
            .tags
            .iter()
            .any(|t| t == "superseded" || t == "status:superseded")
}

/// Governing-rule class (hckv.3-status): metadata `governing:true` or
/// tag `governing-rule`. Pinned-class in actor-scoped context assembly.
pub fn is_governing_class(rec: &crate::memory_record::MemoryRecord) -> bool {
    rec.metadata
        .get("governing")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || rec.tags.iter().any(|t| t == "governing-rule")
}

/// Absent-slot class (hckv.3-status): metadata `status:"absent"` or tag
/// `absent-slot`, with metadata `entity` and `attribute` naming the
/// slot that authoritatively has no value.
pub fn is_absent_slot_class(rec: &crate::memory_record::MemoryRecord) -> bool {
    rec.metadata
        .get("status")
        .and_then(|v| v.as_str())
        .map_or(false, |v| v.eq_ignore_ascii_case("absent"))
        || rec.tags.iter().any(|t| t == "absent-slot")
}

/// Explicit absent-slot marker generated HipCortex-side from record
/// metadata (`entity`, `attribute`) for context assembly. `None` for
/// records that are not absent-slot class.
pub fn absent_slot_marker(rec: &crate::memory_record::MemoryRecord) -> Option<String> {
    if !is_absent_slot_class(rec) {
        return None;
    }
    let entity = rec
        .metadata
        .get("entity")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let attribute = rec
        .metadata
        .get("attribute")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown attribute");
    Some(format!(
        "ABSENT SLOT: project {} {} - no value exists; answer MISSING for this slot.",
        entity, attribute
    ))
}

/// Status label prefix for a record in assembled context, if any:
/// absent-slot records render as their marker (handled by the caller),
/// governing rules and explicitly-included superseded records are
/// labelled so their status is visible in the assembled state.
pub fn status_label(rec: &crate::memory_record::MemoryRecord) -> Option<&'static str> {
    if is_governing_class(rec) {
        Some("GOVERNING RULE: ")
    } else if is_superseded_class(rec) {
        Some("SUPERSEDED: ")
    } else {
        None
    }
}

pub fn keyword_score(query: &str, rec: &crate::memory_record::MemoryRecord) -> f64 {
    if query.is_empty() {
        return 0.0;
    }
    let haystack = format!("{} {} {}", rec.actor, rec.action, rec.target).to_lowercase();
    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.is_empty() {
        return 0.0;
    }
    let hits = tokens
        .iter()
        .filter(|t| haystack.contains(&t.to_lowercase()))
        .count();
    hits as f64 / tokens.len() as f64
}
