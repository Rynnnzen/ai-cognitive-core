//! Memory G3: layers L1-L5, v040 store, dreams, consolidation, sleep.
//! Port of memory/{layers,manager,v040_store,dreams,consolidation}.py v0.7.3.
//! Deterministic injected `now` (ISO string) for Q5; IDs are md5-derived
//! (Python uses uuid4 — shadow diff must normalise IDs, see G3 report).
use crate::config::*;
use crate::heart::HeartEngine;
use crate::mood_history::{iso_from_unix, utc_now_iso};
use crate::schemas::{py_round4, PADVector};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashSet;

// ---------- MD5 (RFC 1321, needed for embed/dream parity) ----------
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());
    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(m[g])
                    .rotate_left(S[i]),
            );
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    [a0, b0, c0, d0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn md5_u32(s: &str) -> u32 {
    u32::from_str_radix(&md5_hex(s.as_bytes())[..8], 16).unwrap_or(0)
}
fn det_id(prefix: &str, seed: &str, n: usize) -> String {
    format!("{prefix}_{}", &md5_hex(seed.as_bytes())[..n])
}

// ---------- time / text helpers ----------
pub fn parse_iso_unix(s: &str) -> Option<i64> {
    // "YYYY-MM-DDTHH:MM:SS[.frac][+00:00|Z]" (offset applied if present)
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |a: usize, n: usize| s.get(a..a + n)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (
        num(0, 4)?,
        num(5, 2)?,
        num(8, 2)?,
        num(11, 2)?,
        num(14, 2)?,
        num(17, 2)?,
    );
    // days_from_civil (Hinnant)
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let mut unix = (era * 146097 + doe - 719468) * 86400 + h * 3600 + mi * 60 + sec;
    if let Some(pos) = s[19..].find(['+', '-']) {
        let off = &s[19 + pos..];
        if off.len() >= 6 {
            let sign = if off.starts_with('-') { -1 } else { 1 };
            if let (Ok(oh), Ok(om)) = (off[1..3].parse::<i64>(), off[4..6].parse::<i64>()) {
                unix -= sign * (oh * 3600 + om * 60);
            }
        }
    }
    Some(unix)
}
fn add_seconds_iso(iso: &str, secs: i64) -> String {
    iso_from_unix(parse_iso_unix(iso).unwrap_or(0) + secs)
}
const STOPWORDS: &[&str] = &[
    "yang", "dan", "di", "ke", "dari", "aku", "kamu", "saya", "ini", "itu", "ada", "sudah", "lagi",
    "banget", "sih", "dong", "ya", "nggak", "tidak", "apa", "gimana", "kenapa", "kapan", "dimana",
    "dengan", "untuk", "atau", "juga", "saja", "aja", "kok", "kan", "tuh", "nih", "deh", "loh",
    "lah",
];
fn tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .replace([',', '.', '!', '?'], " ")
        .split_whitespace()
        .map(|w| w.trim_matches(|c| "'\"()[]{}:;".contains(c)).to_string())
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .collect()
}
fn token_overlap(a: &str, b: &str) -> f64 {
    let (ta, tb) = (tokens(a), tokens(b));
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    ta.intersection(&tb).count() as f64 / ta.len().min(tb.len()).max(1) as f64
}
fn norm_text(t: &str) -> String {
    t.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn json_list(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}
fn from_json_list(raw: Option<&str>) -> Vec<String> {
    raw.and_then(|r| serde_json::from_str::<Vec<Value>>(r).ok())
        .map(|v| {
            v.iter()
                .map(|x| {
                    x.as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| x.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}
fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn round3(x: f64) -> f64 {
    format!("{x:.3}").parse().unwrap_or(x)
}

// ---------- schema (migration.py + manager.py DDL, no new tables) ----------
pub fn ensure_memory_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS episodic_nodes (node_id TEXT PRIMARY KEY, timestamp_utc TEXT, summary TEXT, entities_json TEXT, pad_json TEXT, arousal_weight REAL, stability_status TEXT, importance_score REAL, access_count INTEGER, next_node_id TEXT, embedding_blob BLOB);
         CREATE TABLE IF NOT EXISTS semantic_facts (fact_id TEXT PRIMARY KEY, category TEXT, subject TEXT, predicate TEXT, object_val TEXT, confidence REAL, updated_utc TEXT);
         CREATE TABLE IF NOT EXISTS procedural_habits (habit_id TEXT PRIMARY KEY, trigger_pattern TEXT, action_template TEXT, success_count INTEGER);
         CREATE TABLE IF NOT EXISTS curiosity_questions (question_id TEXT PRIMARY KEY, text TEXT NOT NULL, topic TEXT, created_at TEXT, priority REAL, status TEXT, last_offered_at TEXT, context_tags_json TEXT, expires_at TEXT, source TEXT);
         CREATE TABLE IF NOT EXISTS reminder_intents (intent_id TEXT PRIMARY KEY, text TEXT NOT NULL, created_at TEXT, due_at TEXT, trigger_condition TEXT, source TEXT, priority REAL, status TEXT, last_surfaced_at TEXT, repeat_policy TEXT, basis TEXT);
         CREATE TABLE IF NOT EXISTS dream_records (dream_id TEXT PRIMARY KEY, created_at TEXT, source_episode_ids_json TEXT, theme TEXT, idea_text TEXT, category TEXT, novelty_score REAL, status TEXT, sensitivity_tags_json TEXT);
         CREATE TABLE IF NOT EXISTS photo_moments (moment_id TEXT PRIMARY KEY, timestamp TEXT, caption TEXT, people_json TEXT, place TEXT, event_tags_json TEXT, source_ref TEXT, consent_status TEXT, linked_episode_ids_json TEXT);
         CREATE TABLE IF NOT EXISTS turn_markers (turn_id TEXT PRIMARY KEY, phase TEXT, created_at TEXT, updated_at TEXT, episode_id TEXT, drained INTEGER);
         CREATE TABLE IF NOT EXISTS energy_telemetry (id INTEGER PRIMARY KEY AUTOINCREMENT, timestamp_utc TEXT, turn_id TEXT, drain REAL, recharge REAL, energy_after REAL, noradrenaline REAL, cortisol REAL);
         CREATE TABLE IF NOT EXISTS working_memory_chunks (chunk_id TEXT PRIMARY KEY, role TEXT NOT NULL, content TEXT NOT NULL, timestamp_utc TEXT NOT NULL, access_count INTEGER DEFAULT 1);
         CREATE TABLE IF NOT EXISTS worker_tasks (task_id TEXT PRIMARY KEY, worker_name TEXT NOT NULL, description TEXT NOT NULL, status TEXT NOT NULL, result_summary TEXT DEFAULT '', created_utc TEXT NOT NULL, updated_utc TEXT NOT NULL, alerted_utc TEXT DEFAULT '');
         CREATE TABLE IF NOT EXISTS inside_jokes (joke_id TEXT PRIMARY KEY, phrase TEXT NOT NULL, meaning TEXT DEFAULT '', trigger_keywords_json TEXT DEFAULT '[]', times_used INTEGER DEFAULT 0, created_utc TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS schema_meta (key TEXT PRIMARY KEY, value TEXT);")?;
    for (table, col, def) in crate::db::migration::ADDITIVE_COLUMNS {
        let cols = crate::db::migration::table_columns(conn, table);
        if !cols.is_empty() && !cols.iter().any(|c| c == col) {
            conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {def}"), [])?;
        }
    }
    conn.execute(
        "INSERT OR REPLACE INTO schema_meta(key,value) VALUES('schema_version','4')",
        [],
    )?;
    Ok(())
}

// ---------- L1 sensory + L2 working pager ----------
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingChunk {
    pub chunk_id: String,
    pub role: String,
    pub content: String,
    pub timestamp_utc: String,
    pub access_count: i64,
}

pub struct SensoryRingBuffer {
    buf: Vec<WorkingChunk>,
    max_items: usize,
}
impl SensoryRingBuffer {
    pub fn new(max_items: usize) -> Self {
        Self {
            buf: vec![],
            max_items,
        }
    }
    pub fn push(&mut self, chunk: WorkingChunk) {
        self.buf.push(chunk);
        if self.buf.len() > self.max_items {
            self.buf.remove(0);
        }
    }
    pub fn recent(&self, k: usize) -> Vec<WorkingChunk> {
        self.buf
            .iter()
            .skip(self.buf.len().saturating_sub(k))
            .cloned()
            .collect()
    }
}
impl Default for SensoryRingBuffer {
    fn default() -> Self {
        Self::new(8)
    }
}

pub struct WorkingMemoryPager {
    pub capacity: usize,
    pub active_pages: Vec<WorkingChunk>,
}
impl WorkingMemoryPager {
    pub fn new(capacity: Option<usize>) -> Self {
        Self {
            capacity: capacity.unwrap_or(WORKING_MEMORY_PERSIST_CAPACITY as usize),
            active_pages: vec![],
        }
    }
    pub fn promote(&mut self, chunk: WorkingChunk) -> Vec<WorkingChunk> {
        for e in &mut self.active_pages {
            if e.chunk_id == chunk.chunk_id {
                e.access_count += 1;
                return vec![];
            }
        }
        for e in &mut self.active_pages {
            if e.role == chunk.role && e.content.trim() == chunk.content.trim() {
                e.access_count += 1;
                return vec![];
            }
        }
        let mut evicted = vec![];
        if self.active_pages.len() >= self.capacity {
            self.active_pages.sort_by(|a, b| {
                (a.access_count, &a.timestamp_utc).cmp(&(b.access_count, &b.timestamp_utc))
            });
            evicted.push(self.active_pages.remove(0));
        }
        self.active_pages.push(chunk);
        evicted
    }
    pub fn load_from_db(&mut self, conn: &Connection) {
        if !ENABLE_PERSISTENT_WORKING_MEMORY {
            return;
        }
        let Ok(mut st) = conn.prepare("SELECT chunk_id,role,content,timestamp_utc,access_count FROM working_memory_chunks ORDER BY timestamp_utc DESC LIMIT ?1") else { return };
        let rows: Vec<WorkingChunk> = st
            .query_map([self.capacity as i64], |r| {
                Ok(WorkingChunk {
                    chunk_id: r.get(0)?,
                    role: r.get(1)?,
                    content: r.get(2)?,
                    timestamp_utc: r.get(3)?,
                    access_count: r.get::<_, Option<i64>>(4)?.unwrap_or(1),
                })
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default();
        self.active_pages = rows.into_iter().rev().collect();
    }
    pub fn save_to_db(&self, conn: &Connection) {
        if !ENABLE_PERSISTENT_WORKING_MEMORY {
            return;
        }
        let _ = conn.execute("DELETE FROM working_memory_chunks", []);
        for c in self
            .active_pages
            .iter()
            .skip(self.active_pages.len().saturating_sub(self.capacity))
        {
            let content = if c.content.chars().count() > 500 {
                format!("{}…", trunc(&c.content, 499))
            } else {
                c.content.clone()
            };
            let _ = conn.execute("INSERT OR REPLACE INTO working_memory_chunks(chunk_id,role,content,timestamp_utc,access_count) VALUES(?1,?2,?3,?4,?5)",
                params![c.chunk_id, c.role, content, c.timestamp_utc, c.access_count]);
        }
    }
}

// ---------- L4 semantic + L5 habits ----------
pub fn retrieve_semantic_facts(conn: &Connection, limit: i64) -> Vec<Value> {
    let cols = crate::db::migration::table_columns(conn, "semantic_facts");
    let has_prov = cols.iter().any(|c| c == "source");
    let sql = if has_prov {
        "SELECT fact_id,category,subject,predicate,object_val,confidence,updated_utc,source,inference_status FROM semantic_facts ORDER BY confidence DESC, updated_utc DESC LIMIT ?1"
    } else {
        "SELECT fact_id,category,subject,predicate,object_val,confidence,updated_utc,'','inferred' FROM semantic_facts ORDER BY confidence DESC, updated_utc DESC LIMIT ?1"
    };
    let Ok(mut st) = conn.prepare(sql) else {
        return vec![];
    };
    st.query_map([limit], |r| {
        Ok(json!({
            "fact_id": r.get::<_, String>(0)?, "category": r.get::<_, Option<String>>(1)?,
            "subject": r.get::<_, Option<String>>(2)?, "predicate": r.get::<_, Option<String>>(3)?,
            "object_val": r.get::<_, Option<String>>(4)?, "confidence": r.get::<_, Option<f64>>(5)?,
            "updated_utc": r.get::<_, Option<String>>(6)?, "source": r.get::<_, Option<String>>(7)?,
            "inference_status": r.get::<_, Option<String>>(8)?,
        }))
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

pub fn match_habits(conn: &Connection, user_input: &str, top_k: usize) -> Vec<Value> {
    let Ok(mut st) = conn.prepare("SELECT habit_id,trigger_pattern,action_template,success_count FROM procedural_habits WHERE success_count >= ?1") else { return vec![] };
    let rows: Vec<(String, String, String, i64)> = st
        .query_map([HABIT_MIN_SCORE], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            ))
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    let lower = user_input.to_lowercase();
    let input_tokens = tokens(&lower);
    let mut scored: Vec<(f64, Value)> = vec![];
    for (hid, trigger, action, count) in rows {
        let trig = trigger.trim().to_lowercase();
        if trig.is_empty() {
            continue;
        }
        let mut score = 0.0;
        if lower.contains(&trig) {
            score = 1.0;
        } else {
            let tt = tokens(&trig);
            if !tt.is_empty() && !input_tokens.is_empty() {
                let common = tt.intersection(&input_tokens).count();
                if common > 0 {
                    let overlap = common as f64 / tt.len() as f64;
                    if overlap >= 0.30 || common >= 2 {
                        score = 0.55 + 0.35 * overlap;
                    }
                }
            }
        }
        if score > 0.0 {
            let boost = (count.max(0) as f64 * 0.05).min(0.35);
            scored.push((score + boost, json!({"habit_id":hid,"trigger_pattern":trigger,"action_template":action,"success_count":count})));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(top_k).map(|(_, v)| v).collect()
}

pub fn learn_habit(
    conn: &Connection,
    trigger_pattern: &str,
    action_template: &str,
    now: &str,
) -> Value {
    let (trigger, action) = (trigger_pattern.trim(), action_template.trim());
    if trigger.is_empty() || action.is_empty() {
        return json!({"stored":false,"habit_id":null,"reason":"empty_trigger_or_action"});
    }
    let existing: Option<(String, i64)> = conn.query_row(
        "SELECT habit_id,success_count FROM procedural_habits WHERE lower(trigger_pattern)=lower(?1)", [trigger],
        |r| Ok((r.get(0)?, r.get::<_,Option<i64>>(1)?.unwrap_or(0)))).ok();
    if let Some((hid, count)) = existing {
        let _ = conn.execute(
            "UPDATE procedural_habits SET action_template=?1, success_count=?2 WHERE habit_id=?3",
            params![trunc(action, 400), count.max(1), hid],
        );
        json!({"stored":true,"habit_id":hid,"status":"updated"})
    } else {
        let hid = det_id("hab", &format!("{trigger}|{now}"), 8);
        let _ = conn.execute("INSERT INTO procedural_habits(habit_id,trigger_pattern,action_template,success_count) VALUES(?1,?2,?3,1)",
            params![hid, trunc(trigger,160), trunc(action,400)]);
        json!({"stored":true,"habit_id":hid,"status":"created"})
    }
}

pub fn reinforce_habit(conn: &Connection, habit_id: &str, delta: i64) -> Option<Value> {
    if habit_id.is_empty() {
        return None;
    }
    let row: Option<i64> = conn
        .query_row(
            "SELECT success_count FROM procedural_habits WHERE habit_id=?1",
            [habit_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten();
    match row {
        None => Some(json!({"updated":false,"reason":"not_found"})),
        Some(count) => {
            let new_count = count + delta;
            let _ = conn.execute(
                "UPDATE procedural_habits SET success_count=?1 WHERE habit_id=?2",
                params![new_count, habit_id],
            );
            Some(json!({"updated":true,"habit_id":habit_id,"success_count":new_count}))
        }
    }
}

// ---------- L3 episodic graph ----------
pub const EMBED_DIM: usize = 128;
const RECALL_STOPWORDS: &[&str] = &[
    "yang",
    "dan",
    "di",
    "ke",
    "dari",
    "aku",
    "kamu",
    "saya",
    "ini",
    "itu",
    "ada",
    "sudah",
    "lagi",
    "banget",
    "sih",
    "dong",
    "ya",
    "nggak",
    "tidak",
    "apa",
    "gimana",
    "kenapa",
    "kapan",
    "dimana",
    "dengan",
    "untuk",
    "atau",
    "juga",
    "saja",
    "aja",
    "kok",
    "kan",
    "tuh",
    "nih",
    "deh",
    "loh",
    "lah",
    "user",
    "monologue",
];
const TECH_DOMAIN_WORDS: &[&str] = &[
    "codex",
    "oauth",
    "sqlite",
    "pytest",
    "unittest",
    "pyproject",
    "github",
    "python",
    "venv",
    "pip",
    "json",
    "mcp",
    "server",
    "token",
    "secret",
    "config",
    "migration",
    "schema",
    "branch",
    "commit",
    "repo",
    "bug",
    "error",
    "debug",
    "traceback",
    "script",
    "install",
    "backup",
    "restore",
];
fn content_tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .replace(['|', ',', '.', '!', '?'], " ")
        .split_whitespace()
        .map(|w| w.trim_matches(|c| "'\"()[]{}:;".contains(c)).to_string())
        .filter(|w| w.chars().count() >= 3 && !RECALL_STOPWORDS.contains(&w.as_str()))
        .collect()
}
pub fn deterministic_embed(text: &str) -> Vec<f32> {
    let mut vec = vec![0f32; EMBED_DIM];
    let clean = text.to_lowercase();
    let clean = clean.trim();
    if clean.is_empty() {
        return vec;
    }
    let chars: Vec<char> = clean.chars().collect();
    let mut shingles: Vec<String> = clean.split_whitespace().map(|s| s.to_string()).collect();
    for i in 0..chars.len().saturating_sub(2) {
        shingles.push(chars[i..i + 3].iter().collect());
    }
    for sh in &shingles {
        let h = md5_u32(sh);
        vec[(h as usize) % EMBED_DIM] += if (h >> 8) & 1 == 0 { 1.0 } else { -1.0 };
    }
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut vec {
            *x /= norm;
        }
    }
    vec
}
pub fn cosine_sim(a: &[f32], b: &[f32]) -> f64 {
    // Python: float(np.dot(a,b) / float(norm(a)*norm(b))) — f32 dot/norms,
    // denominator product in f64.
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    let denom = na as f64 * nb as f64;
    if denom < 1e-8 {
        0.0
    } else {
        dot as f64 / denom
    }
}
fn pad_dist(a: &PADVector, b: &PADVector) -> f64 {
    ((a.P - b.P).powi(2) + (a.A - b.A).powi(2) + (a.D - b.D).powi(2)).sqrt()
}
pub fn pad_congruence_bias(now: &PADVector, enc: &PADVector) -> f64 {
    (1.3 - 0.25 * pad_dist(now, enc)).max(0.6)
}
pub fn mood_congruence_bonus(now: &PADVector, enc: &PADVector, arousal: f64) -> f64 {
    let closeness = (1.0 - pad_dist(now, enc) / MOOD_CONGRUENT_DISTANCE_SCALE).max(0.0);
    let somatic = 0.5 + 0.5 * arousal.clamp(0.0, 1.0);
    1.0 + MOOD_CONGRUENT_BONUS_MAX * closeness * somatic
}
pub fn somatic_trigger_delta(triggers: &[Value]) -> Value {
    let Some(top) = triggers.first() else {
        return json!({});
    };
    let arousal = top["arousal_weight"]
        .as_f64()
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);
    let valence = top["pad_at_encoding"]["P"].as_f64().unwrap_or(0.0);
    if valence >= 0.0 {
        json!({"dopamine":py_round4(SOMATIC_TRIGGER_DOPAMINE*arousal),"oxytocin":py_round4(SOMATIC_TRIGGER_OXYTOCIN*arousal),
               "noradrenaline":py_round4(SOMATIC_TRIGGER_NORADRENALINE*arousal),"cortisol":py_round4(-SOMATIC_TRIGGER_CORTISOL*arousal),
               "trigger_node_id":top["node_id"]})
    } else {
        json!({"dopamine":py_round4(0.01*arousal),"oxytocin":0.0,
               "noradrenaline":py_round4(SOMATIC_TRIGGER_NORADRENALINE*arousal),"cortisol":py_round4(SOMATIC_TRIGGER_CORTISOL*arousal),
               "trigger_node_id":top["node_id"]})
    }
}

struct EpNode {
    node_id: String,
    timestamp_utc: String,
    summary: String,
    entities: Vec<String>,
    pad: PADVector,
    arousal: f64,
    stability: String,
    importance: f64,
    access: i64,
    next: Option<String>,
    vec: Vec<f32>,
}

/// Bounded PPR recall (l3_episodic_graph.run_bounded_ppr). All PPR arrays
/// are f32 exactly like Python numpy float32 (tie-break parity, QA G7 Q2);
/// only the final score combination is f64, as in Python.
pub fn run_bounded_ppr(
    conn: &Connection,
    query: &str,
    pad_now: &PADVector,
    top_k: usize,
    alpha: f64,
) -> (Vec<Value>, f64) {
    let Ok(mut st) = conn.prepare("SELECT node_id,timestamp_utc,summary,entities_json,pad_json,arousal_weight,stability_status,importance_score,access_count,next_node_id,embedding_blob FROM episodic_nodes ORDER BY timestamp_utc DESC LIMIT ?1") else { return (vec![],1.0) };
    type Row = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<String>,
        Option<f64>,
        Option<i64>,
        Option<String>,
        Option<Vec<u8>>,
    );
    let rows: Vec<Row> = st
        .query_map([EPISODE_SCAN_LIMIT], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    if rows.is_empty() {
        return (vec![], 1.0);
    }
    let q_vec = deterministic_embed(query);
    let q_tokens = content_tokens(query);
    let query_is_tech = q_tokens
        .iter()
        .any(|t| TECH_DOMAIN_WORDS.contains(&t.as_str()));
    let mut nodes: Vec<EpNode> = vec![];
    for r in rows {
        let pad: PADVector = match r.4.as_deref().and_then(|s| serde_json::from_str(s).ok()) {
            Some(p) => p,
            None => continue,
        };
        let entities = from_json_list(r.3.as_deref());
        let summary = r.2.clone().unwrap_or_default();
        let vec = match &r.10 {
            Some(blob) if !blob.is_empty() => {
                if blob.len() != EMBED_DIM * 4 {
                    continue;
                }
                blob.chunks(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            }
            _ => deterministic_embed(&summary),
        };
        nodes.push(EpNode {
            node_id: r.0,
            timestamp_utc: r.1.unwrap_or_default(),
            summary,
            entities,
            pad,
            arousal: r.5.unwrap_or(0.5),
            stability: r.6.unwrap_or_else(|| "STABLE".into()),
            importance: r.7.unwrap_or(0.5),
            access: r.8.unwrap_or(1),
            next: r.9,
            vec,
        });
    }
    if nodes.is_empty() {
        return (vec![], 1.0);
    }
    let n = nodes.len();
    let id_to_idx: std::collections::HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, nd)| (nd.node_id.as_str(), i))
        .collect();
    let (mut sims, mut overlaps, mut domain) = (vec![0f32; n], vec![0f32; n], vec![1f32; n]);
    for (i, nd) in nodes.iter().enumerate() {
        sims[i] = cosine_sim(&q_vec, &nd.vec).max(0.0) as f32;
        let mut ep_tokens = content_tokens(&nd.summary);
        ep_tokens.extend(nd.entities.iter().map(|e| e.to_lowercase()));
        if !q_tokens.is_empty() && !ep_tokens.is_empty() {
            overlaps[i] = (q_tokens.intersection(&ep_tokens).count() as f64
                / q_tokens.len().min(ep_tokens.len()).max(1) as f64)
                as f32;
        }
        let tech_hits = ep_tokens
            .iter()
            .filter(|t| TECH_DOMAIN_WORDS.contains(&t.as_str()))
            .count();
        if !query_is_tech && tech_hits >= 2 && overlaps[i] < 0.25 {
            domain[i] = RECALL_TECH_DOMAIN_PENALTY as f32;
        }
    }
    let mut adj = vec![vec![0f32; n]; n];
    for (i, nd) in nodes.iter().enumerate() {
        if let Some(j) = nd.next.as_deref().and_then(|id| id_to_idx.get(id).copied()) {
            adj[i][j] = 1.0;
            adj[j][i] = 0.5;
        }
        if !nd.entities.is_empty() {
            for j in (i + 1)..n {
                if nd.entities.iter().any(|e| nodes[j].entities.contains(e)) {
                    adj[i][j] += 0.6;
                    adj[j][i] += 0.6;
                }
            }
        }
    }
    let trans: Vec<Vec<f32>> = adj
        .iter()
        .map(|row| {
            let sum: f32 = row.iter().sum();
            if sum > 1e-8 {
                row.iter().map(|x| x / sum).collect()
            } else {
                vec![0.0; n]
            }
        })
        .collect();
    let mut p0: Vec<f32> = (0..n)
        .map(|i| 0.65f32 * sims[i] + 0.35f32 * overlaps[i])
        .collect();
    let p0sum: f32 = p0.iter().sum();
    if p0sum > 1e-8 {
        for x in &mut p0 {
            *x /= p0sum;
        }
    } else {
        p0 = vec![1.0f32 / n as f32; n];
    }
    let mut ppr = p0.clone();
    for _ in 0..12 {
        ppr = (0..n)
            .map(|j| {
                (1.0f32 - alpha as f32) * (0..n).map(|i| trans[i][j] * ppr[i]).sum::<f32>()
                    + alpha as f32 * p0[j]
            })
            .collect();
    }
    let mut scored: Vec<(f64, usize)> = (0..n)
        .map(|i| {
            let bias = pad_congruence_bias(pad_now, &nodes[i].pad);
            let mood = mood_congruence_bonus(pad_now, &nodes[i].pad, nodes[i].arousal);
            let recency = 1.0 + 0.08 * (-(i as f64) / 25.0).exp();
            let base = 0.35 * ppr[i] as f64 + 0.40 * sims[i] as f64 + 0.25 * overlaps[i] as f64;
            (bias * mood * recency * domain[i] as f64 * base, i)
        })
        .collect();
    // Stable sort: exact ties keep scan order, like Python list.sort.
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let max_sim = sims.iter().cloned().fold(0.0f32, f32::max) as f64;
    let mismatch = py_round4((1.0 - max_sim).max(0.0));
    let winners = scored.into_iter().take(top_k).map(|(_, i)| {
        let nd = &nodes[i];
        json!({"node_id":nd.node_id,"summary":nd.summary,
               "somatic_tag":{"pad_at_encoding":{"P":nd.pad.P,"A":nd.pad.A,"D":nd.pad.D},"arousal_weight":nd.arousal},
               "timestamp_utc":nd.timestamp_utc,"entities":nd.entities,"stability_status":nd.stability,
               "importance_score":nd.importance,"access_count":nd.access,"next_node_id":nd.next})
    }).collect();
    (winners, mismatch)
}

pub fn retrieve_context(
    conn: &Connection,
    query: &str,
    pad_now: &PADVector,
) -> (Vec<Value>, Vec<Value>, f64) {
    let (episodes, mismatch) =
        run_bounded_ppr(conn, query, pad_now, RETRIEVAL_TOP_K_EPISODES as usize, 0.6);
    for ep in &episodes {
        let _ = conn.execute("UPDATE episodic_nodes SET stability_status='LABILE', access_count=access_count+1 WHERE node_id=?1",
            [ep["node_id"].as_str().unwrap_or("")]);
    }
    (
        episodes,
        retrieve_semantic_facts(conn, RETRIEVAL_TOP_K_FACTS),
        mismatch,
    )
}

pub fn detect_somatic_triggers(conn: &Connection, user_text: &str) -> Vec<Value> {
    let q = content_tokens(user_text);
    if q.is_empty() {
        return vec![];
    }
    let Ok(mut st) = conn.prepare("SELECT node_id,summary,entities_json,pad_json,arousal_weight FROM episodic_nodes WHERE arousal_weight>=?1 ORDER BY arousal_weight DESC LIMIT ?2") else { return vec![] };
    type SomaticRow = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<f64>,
    );
    let rows: Vec<SomaticRow> = st
        .query_map(
            params![SOMATIC_TRIGGER_AROUSAL_MIN, SOMATIC_TRIGGER_MAX_EPISODES],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    let mut hits = vec![];
    for (node_id, summary, entities_json, pad_json, arousal) in rows {
        let entities = from_json_list(entities_json.as_deref());
        let pad_enc: Value = pad_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({}));
        let mut ep_tokens = content_tokens(summary.as_deref().unwrap_or(""));
        ep_tokens.extend(entities.iter().map(|e| e.to_lowercase()));
        let overlap = q.intersection(&ep_tokens).count() as f64 / q.len().max(1) as f64;
        if overlap > 0.0 {
            hits.push(
                json!({"node_id":node_id,"arousal_weight":arousal.unwrap_or(0.0),
                             "pad_at_encoding":pad_enc,"overlap":py_round4(overlap)}),
            );
        }
    }
    hits
}

/// manager._insert_episode (deterministic id/timestamp injected).
pub fn insert_episode(
    conn: &Connection,
    summary: &str,
    pad: &PADVector,
    entities: Option<Vec<String>>,
    last_node_id: Option<&str>,
    now: &str,
) -> Value {
    // Python: len(w)>4 BEFORE strip (G6)
    let entities = entities.unwrap_or_else(|| {
        summary
            .split_whitespace()
            .filter(|w| w.chars().count() > 4)
            .map(|w| w.trim_matches(|c| ".,!?".contains(c)).to_lowercase())
            .take(6)
            .collect()
    });
    let vec = deterministic_embed(summary);
    let blob: Vec<u8> = vec.iter().flat_map(|x| x.to_le_bytes()).collect();
    let arousal = py_round4((0.4 + 0.6 * pad.A.abs()).min(1.0));
    let importance = py_round4((0.20 + 0.45 * pad.P.abs() + 0.35 * pad.A.abs()).min(1.0));
    let node_id = det_id("ep", &format!("{summary}|{now}"), 10);
    if let Some(last) = last_node_id {
        let _ = conn.execute(
            "UPDATE episodic_nodes SET next_node_id=?1 WHERE node_id=?2",
            params![node_id, last],
        );
    }
    let _ = conn.execute("INSERT INTO episodic_nodes(node_id,timestamp_utc,summary,entities_json,pad_json,arousal_weight,stability_status,importance_score,access_count,next_node_id,embedding_blob) VALUES(?1,?2,?3,?4,?5,?6,'STABLE',?7,1,NULL,?8)",
        params![node_id, now, summary, json_list(&entities),
                serde_json::to_string(pad).unwrap_or_default(), arousal, importance, blob]);
    let _ = conn.execute("UPDATE episodic_nodes SET stability_status='STABLE', pad_json=?1 WHERE stability_status='LABILE'",
        [serde_json::to_string(pad).unwrap_or_default()]);
    json!({"node_id":node_id,"summary":summary,"entities":entities,
           "somatic_tag":{"pad_at_encoding":{"P":pad.P,"A":pad.A,"D":pad.D},"arousal_weight":arousal},
           "timestamp_utc":now,"stability_status":"STABLE","importance_score":importance,"access_count":1,"next_node_id":null})
}

// ---------- v040 store: meta / curiosity / reminder ----------
pub fn get_meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM schema_meta WHERE key=?1", [key], |r| {
        r.get::<_, Option<String>>(0)
    })
    .ok()
    .flatten()
}
pub fn set_meta(conn: &Connection, key: &str, value: &str) {
    let _ = conn.execute(
        "INSERT OR REPLACE INTO schema_meta(key,value) VALUES(?1,?2)",
        params![key, value],
    );
}
pub fn expire_questions(conn: &Connection, now: &str) -> i64 {
    conn.execute("UPDATE curiosity_questions SET status='dismissed' WHERE status='pending' AND expires_at IS NOT NULL AND expires_at<?1", [now])
        .map(|n| n as i64).unwrap_or(0)
}
// Signature mirrors the Python v040_store API exactly.
#[allow(clippy::too_many_arguments)]
pub fn propose_question(
    conn: &Connection,
    text: &str,
    topic: &str,
    priority: f64,
    context_tags: &[String],
    expires_at: Option<&str>,
    source: &str,
    now: &str,
) -> Value {
    let text = text.trim();
    if text.is_empty() {
        return json!({"stored":false,"question_id":null,"reason":"empty_text"});
    }
    if text.chars().count() > 500 {
        return json!({"stored":false,"question_id":null,"reason":"text_too_long"});
    }
    expire_questions(conn, now);
    let norm = norm_text(text);
    let rows: Vec<(String, String, Option<String>)> = conn
        .prepare("SELECT question_id,text,topic FROM curiosity_questions WHERE status='pending'")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    for (qid, existing, existing_topic) in &rows {
        if norm_text(existing) == norm {
            return json!({"stored":false,"question_id":qid,"reason":"duplicate_text"});
        }
        if !topic.is_empty()
            && existing_topic.as_deref() == Some(topic)
            && token_overlap(text, existing) >= 0.6
        {
            return json!({"stored":false,"question_id":qid,"reason":"duplicate_topic"});
        }
    }
    if rows.len() as i64 >= MAX_PENDING_CURIOSITY {
        return json!({"stored":false,"question_id":null,"reason":"cap_reached"});
    }
    let expires = expires_at
        .map(|s| s.to_string())
        .unwrap_or_else(|| add_seconds_iso(now, CURIOSITY_DEFAULT_TTL_DAYS * 86400));
    let qid = det_id("cq", &format!("{text}|{now}"), 10);
    let _ = conn.execute("INSERT INTO curiosity_questions(question_id,text,topic,created_at,priority,status,last_offered_at,context_tags_json,expires_at,source) VALUES(?1,?2,?3,?4,?5,'pending',NULL,?6,?7,?8)",
        params![qid, text, topic, now, priority.clamp(0.0,1.0), json_list(context_tags), expires, source]);
    json!({"stored":true,"question_id":qid,"reason":"stored"})
}
fn curiosity_gate(
    user_text: &str,
    mood: &str,
    bubble: &str,
    texting: &str,
) -> Option<&'static str> {
    if !ENABLE_CURIOSITY {
        return Some("feature_disabled");
    }
    if ["Hostile", "Anxious", "Disdainful", "Bored/Depressed"].contains(&mood) {
        return Some("negative_mood");
    }
    if ["exhausted_sleepy_1_bubble", "dry_short_1_bubble"].contains(&bubble) {
        return Some("low_energy_or_dry");
    }
    if ["dry_short", "cold_passive_aggressive", "shouting_caps"].contains(&texting) {
        return Some("user_texting_style");
    }
    let lower = user_text.to_lowercase();
    if CURIOSITY_SENSITIVE_KEYWORDS
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some("sensitive_context");
    }
    if CURIOSITY_TASK_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return Some("task_focused");
    }
    None
}
// Signature mirrors the Python v040_store API exactly.
#[allow(clippy::too_many_arguments)]
pub fn select_curiosity_prompt(
    conn: &Connection,
    user_text: &str,
    mood: &str,
    bubble: &str,
    texting: &str,
    total_turns: i64,
    novelty_need: f64,
    now: &str,
) -> Option<Value> {
    if curiosity_gate(user_text, mood, bubble, texting).is_some() {
        return None;
    }
    expire_questions(conn, now);
    let now_unix = parse_iso_unix(now).unwrap_or(0);
    if let Some(last) = get_meta(conn, "last_curiosity_offered_at").and_then(|s| parse_iso_unix(&s))
    {
        if now_unix - last < CURIOSITY_COOLDOWN_MINUTES * 60 {
            return None;
        }
    }
    if let Some(last_turn) =
        get_meta(conn, "last_curiosity_offered_turn").and_then(|s| s.parse::<i64>().ok())
    {
        if total_turns - last_turn < CURIOSITY_MIN_TURNS_BETWEEN
            && novelty_need < DRIVE_NOVELTY_CURIOSITY_MIN
        {
            return None;
        }
    }
    type CuriosityRow = (String, String, Option<String>, Option<f64>, Option<String>);
    let rows: Vec<CuriosityRow> = conn.prepare(
        "SELECT question_id,text,topic,priority,context_tags_json FROM curiosity_questions WHERE status='pending' ORDER BY priority DESC, created_at ASC LIMIT ?1")
        .and_then(|mut st| st.query_map([CURIOSITY_CANDIDATE_BUDGET], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    let mut best: Option<Value> = None;
    let mut best_score = -1.0;
    for (qid, text, topic, priority, tags_json) in rows {
        let topic = topic.unwrap_or_default();
        let topic_text = format!("{topic} {}", from_json_list(tags_json.as_deref()).join(" "));
        let relevance = if topic_text.trim().is_empty() {
            0.0
        } else {
            token_overlap(user_text, &topic_text)
        };
        let score = 0.6 * priority.unwrap_or(0.0) + 0.4 * relevance;
        if score > best_score {
            best_score = score;
            best = Some(
                json!({"question_id":qid,"text":text,"topic":topic,"priority":priority.unwrap_or(0.0),"score":round3(score)}),
            );
        }
    }
    let best = best?;
    let _ = conn.execute(
        "UPDATE curiosity_questions SET last_offered_at=?1 WHERE question_id=?2",
        params![now, best["question_id"].as_str().unwrap_or("")],
    );
    set_meta(conn, "last_curiosity_offered_at", now);
    set_meta(
        conn,
        "last_curiosity_offered_turn",
        &total_turns.to_string(),
    );
    Some(best)
}
pub fn mark_question_asked(conn: &Connection, id: &str) -> bool {
    conn.execute(
        "UPDATE curiosity_questions SET status='asked' WHERE question_id=?1 AND status='pending'",
        [id],
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}
pub fn dismiss_question(conn: &Connection, id: &str) -> bool {
    conn.execute("UPDATE curiosity_questions SET status='dismissed' WHERE question_id=?1 AND status IN ('pending','asked')", [id]).map(|n| n>0).unwrap_or(false)
}
pub fn count_pending_questions(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM curiosity_questions WHERE status='pending'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

// Signature mirrors the Python v040_store API exactly.
#[allow(clippy::too_many_arguments)]
pub fn create_reminder(
    conn: &Connection,
    text: &str,
    due_at: Option<&str>,
    trigger: Option<&str>,
    source: &str,
    priority: f64,
    repeat_policy: &str,
    now: &str,
) -> Value {
    let text = text.trim();
    if text.is_empty() {
        return json!({"stored":false,"intent_id":null,"reason":"empty_text"});
    }
    if due_at.is_none() && trigger.is_none() {
        return json!({"stored":false,"intent_id":null,"reason":"no_trigger"});
    }
    if let Some(d) = due_at {
        if parse_iso_unix(d).is_none() {
            return json!({"stored":false,"intent_id":null,"reason":"bad_due_at"});
        }
    }
    if let Some(t) = trigger {
        let (kind, value) = t.split_once(':').unwrap_or((t, ""));
        if !["time", "keyword"].contains(&kind) {
            return json!({"stored":false,"intent_id":null,"reason":"bad_trigger_condition"});
        }
        if kind == "time" && parse_iso_unix(value).is_none() {
            return json!({"stored":false,"intent_id":null,"reason":"bad_trigger_condition"});
        }
    }
    if !REMINDER_REPEAT_POLICIES.contains(&repeat_policy) {
        return json!({"stored":false,"intent_id":null,"reason":"bad_repeat_policy"});
    }
    let norm = norm_text(text);
    let rows: Vec<(String,String,Option<String>)> = conn.prepare("SELECT intent_id,text,due_at FROM reminder_intents WHERE status IN ('pending','surfaced')")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    for (iid, existing, existing_due) in &rows {
        if norm_text(existing) == norm && existing_due.as_deref() == due_at {
            return json!({"stored":false,"intent_id":iid,"reason":"duplicate"});
        }
    }
    if rows.len() as i64 >= MAX_PENDING_REMINDERS {
        return json!({"stored":false,"intent_id":null,"reason":"cap_reached"});
    }
    let iid = det_id("ri", &format!("{text}|{now}"), 10);
    let _ = conn.execute("INSERT INTO reminder_intents(intent_id,text,created_at,due_at,trigger_condition,source,priority,status,last_surfaced_at,repeat_policy,basis) VALUES(?1,?2,?3,?4,?5,?6,?7,'pending',NULL,?8,'schedule')",
        params![iid, text, now, due_at, trigger, source, priority.clamp(0.0,1.0), repeat_policy]);
    json!({"stored":true,"intent_id":iid,"reason":"stored"})
}
fn trigger_due(
    trigger: Option<&str>,
    due_at: Option<&str>,
    user_text: &str,
    now_unix: i64,
) -> bool {
    if let Some(d) = due_at.and_then(parse_iso_unix) {
        if d <= now_unix {
            return true;
        }
    }
    if let Some(t) = trigger {
        let (kind, value) = t.split_once(':').unwrap_or((t, ""));
        if kind == "time" {
            if let Some(d) = parse_iso_unix(value) {
                if d <= now_unix {
                    return true;
                }
            }
        } else if kind == "keyword"
            && !value.trim().is_empty()
            && user_text
                .to_lowercase()
                .contains(&value.trim().to_lowercase())
        {
            return true;
        }
    }
    false
}
pub fn select_due_reminder(conn: &Connection, user_text: &str, now: &str) -> Option<Value> {
    if !ENABLE_REMINDERS {
        return None;
    }
    let now_unix = parse_iso_unix(now).unwrap_or(0);
    type R = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<R> = conn.prepare("SELECT intent_id,text,due_at,trigger_condition,priority,last_surfaced_at,basis FROM reminder_intents WHERE status IN ('pending','surfaced') ORDER BY priority DESC, due_at ASC LIMIT ?1")
        .and_then(|mut st| st.query_map([REMINDER_CANDIDATE_BUDGET], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    for (iid, text, due_at, trigger, priority, last_surfaced, basis) in rows {
        if let Some(last) = last_surfaced.as_deref().and_then(parse_iso_unix) {
            if now_unix - last < REMINDER_COOLDOWN_MINUTES * 60 {
                continue;
            }
        }
        if !trigger_due(trigger.as_deref(), due_at.as_deref(), user_text, now_unix) {
            continue;
        }
        let _ = conn.execute(
            "UPDATE reminder_intents SET status='surfaced', last_surfaced_at=?1 WHERE intent_id=?2",
            params![now, iid],
        );
        return Some(
            json!({"intent_id":iid,"text":text,"due_at":due_at,"priority":priority.unwrap_or(0.0),
            "basis":basis.unwrap_or_else(||"schedule".into()),
            "basis_note":"Berdasarkan jadwal/perkiraan yang disimpan, bukan deteksi langsung."}),
        );
    }
    None
}
pub fn apply_reminder_action(
    conn: &Connection,
    intent_id: &str,
    action: &str,
    snooze_until: Option<&str>,
) -> bool {
    let n = match action {
        "complete" => conn.execute("UPDATE reminder_intents SET status='completed' WHERE intent_id=?1 AND status IN ('pending','surfaced')", [intent_id]),
        "dismiss" => conn.execute("UPDATE reminder_intents SET status='dismissed' WHERE intent_id=?1 AND status IN ('pending','surfaced')", [intent_id]),
        "snooze" => match snooze_until.and_then(parse_iso_unix) {
            Some(due) => conn.execute("UPDATE reminder_intents SET status='pending', due_at=?1, last_surfaced_at=NULL WHERE intent_id=?2 AND status IN ('pending','surfaced')",
                params![iso_from_unix(due), intent_id]),
            None => return false,
        },
        _ => return false,
    };
    n.map(|n| n > 0).unwrap_or(false)
}
pub fn sweep_expired_reminders(conn: &Connection, now: &str) -> Value {
    let now_unix = parse_iso_unix(now).unwrap_or(0);
    let cutoff = iso_from_unix(now_unix - REMINDER_EXPIRY_GRACE_HOURS * 3600);
    let rows: Vec<(String,Option<String>,Option<String>)> = conn.prepare(
        "SELECT intent_id,due_at,repeat_policy FROM reminder_intents WHERE status IN ('pending','surfaced') AND due_at IS NOT NULL AND due_at<?1")
        .and_then(|mut st| st.query_map([cutoff], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    let (mut expired, mut rescheduled) = (0i64, 0i64);
    for (iid, due_at, policy) in rows {
        if policy.as_deref() == Some("daily") {
            let mut due = due_at
                .as_deref()
                .and_then(parse_iso_unix)
                .unwrap_or(now_unix);
            while due <= now_unix {
                due += 86400;
            }
            let _ = conn.execute("UPDATE reminder_intents SET due_at=?1, status='pending', last_surfaced_at=NULL WHERE intent_id=?2",
                params![iso_from_unix(due), iid]);
            rescheduled += 1;
        } else {
            let _ = conn.execute(
                "UPDATE reminder_intents SET status='dismissed' WHERE intent_id=?1",
                [iid],
            );
            expired += 1;
        }
    }
    json!({"expired":expired,"rescheduled":rescheduled})
}
pub fn count_pending_reminders(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM reminder_intents WHERE status IN ('pending','surfaced')",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

// ---------- v040 store: dream / photo / worker / joke / counts ----------
// Signature mirrors the Python v040_store API exactly.
#[allow(clippy::too_many_arguments)]
pub fn store_dream(
    conn: &Connection,
    source_ids: &[String],
    theme: &str,
    idea_text: &str,
    dream_story: &str,
    category: &str,
    novelty: f64,
    sensitivity_tags: &[String],
    now: &str,
) -> Value {
    let idea = idea_text.trim();
    if idea.is_empty() {
        return json!({"stored":false,"dream_id":null,"reason":"empty_idea"});
    }
    let category = if ["date_idea", "photo_idea", "other"].contains(&category) {
        category
    } else {
        "other"
    };
    let theme = theme.trim();
    let mut sorted = source_ids.to_vec();
    sorted.sort();
    let source_key = json_list(&sorted);
    let rows: Vec<(String,Option<String>,Option<String>)> = conn.prepare("SELECT dream_id,theme,source_episode_ids_json FROM dream_records WHERE status IN ('stored','surfaced')")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    for (did, existing_theme, existing_sources) in &rows {
        let mut ex = from_json_list(existing_sources.as_deref());
        ex.sort();
        if existing_theme.as_deref() == Some(theme) && json_list(&ex) == source_key {
            return json!({"stored":false,"dream_id":did,"reason":"duplicate_dream"});
        }
    }
    if rows.len() as i64 >= MAX_STORED_DREAMS {
        if let Ok(oldest) = conn.query_row("SELECT dream_id FROM dream_records WHERE status='stored' ORDER BY created_at ASC LIMIT 1", [], |r| r.get::<_,String>(0)) {
            let _ = conn.execute("DELETE FROM dream_records WHERE dream_id=?1", [oldest]);
        }
    }
    let did = det_id("dr", &format!("{theme}|{source_key}|{idea}"), 10);
    let _ = conn.execute("INSERT INTO dream_records(dream_id,created_at,source_episode_ids_json,theme,dream_story,idea_text,category,novelty_score,status,sensitivity_tags_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'stored',?9)",
        params![did, now, source_key, theme, dream_story.trim(), idea, category, novelty.clamp(0.0,1.0), json_list(sensitivity_tags)]);
    json!({"stored":true,"dream_id":did,"reason":"stored"})
}
pub fn select_dream_to_surface(conn: &Connection) -> Option<Value> {
    if !ENABLE_DREAMS {
        return None;
    }
    type R = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<String>,
        Option<String>,
    );
    let row: R = conn.query_row("SELECT dream_id,theme,COALESCE(dream_story,''),idea_text,category,novelty_score,source_episode_ids_json,created_at FROM dream_records WHERE status='stored' ORDER BY created_at ASC LIMIT 1", [],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).ok()?;
    let _ = conn.execute(
        "UPDATE dream_records SET status='surfaced' WHERE dream_id=?1",
        [&row.0],
    );
    Some(
        json!({"dream_id":row.0,"theme":row.1,"dream_story":row.2,"idea_text":row.3,"category":row.4,
        "novelty_score":row.5.unwrap_or(0.0),"source_episode_ids":from_json_list(row.6.as_deref()),"created_at":row.7,
        "generative_note":"Ide generatif dari mimpi saat tidur — bukan kejadian nyata."}),
    )
}
pub fn dismiss_dream(conn: &Connection, id: &str) -> bool {
    conn.execute("UPDATE dream_records SET status='dismissed' WHERE dream_id=?1 AND status IN ('stored','surfaced')", [id]).map(|n| n>0).unwrap_or(false)
}
pub fn count_stored_dreams(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM dream_records WHERE status='stored'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

// Signature mirrors the Python v040_store API exactly.
#[allow(clippy::too_many_arguments)]
pub fn store_photo_moment(
    conn: &Connection,
    caption: &str,
    people: &[String],
    place: &str,
    event_tags: &[String],
    source_ref: &str,
    consent: &str,
    timestamp: Option<&str>,
    feeling: &str,
    when_label: &str,
    linked: &[String],
    now: &str,
) -> Value {
    let caption = caption.trim();
    if caption.is_empty() {
        return json!({"stored":false,"moment_id":null,"reason":"empty_caption"});
    }
    let consent = if ["granted", "revoked", "unknown"].contains(&consent) {
        consent
    } else {
        "unknown"
    };
    if let Some(ts) = timestamp {
        if parse_iso_unix(ts).is_none() {
            return json!({"stored":false,"moment_id":null,"reason":"bad_timestamp"});
        }
    }
    let mid = det_id("pm", &format!("{caption}|{now}"), 10);
    let _ = conn.execute("INSERT INTO photo_moments(moment_id,timestamp,caption,people_json,place,event_tags_json,source_ref,consent_status,feeling,when_label,linked_episode_ids_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![mid, timestamp.unwrap_or(now), caption, json_list(people), place, json_list(event_tags), source_ref, consent, feeling.trim(), when_label.trim(), json_list(linked)]);
    json!({"stored":true,"moment_id":mid,"reason":"stored"})
}
pub fn select_photo_reference(conn: &Connection, user_text: &str) -> Option<Value> {
    if !ENABLE_PHOTO_MEMORY {
        return None;
    }
    type R = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<R> = conn.prepare("SELECT moment_id,timestamp,caption,people_json,place,event_tags_json,source_ref,COALESCE(feeling,''),COALESCE(when_label,'') FROM photo_moments WHERE consent_status IN ('granted') ORDER BY timestamp DESC LIMIT ?1")
        .and_then(|mut st| st.query_map([PHOTO_CANDIDATE_BUDGET*10], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    let query = tokens(user_text);
    let mut best: Option<Value> = None;
    let mut best_overlap = 0usize;
    for (mid, ts, caption, people_json, place, tags_json, source_ref, feeling, when_label) in rows {
        let people = from_json_list(people_json.as_deref());
        let tags = from_json_list(tags_json.as_deref());
        let haystack = format!(
            "{} {} {} {} {} {}",
            caption.clone().unwrap_or_default(),
            place.clone().unwrap_or_default(),
            feeling.clone().unwrap_or_default(),
            when_label.clone().unwrap_or_default(),
            tags.join(" "),
            people.join(" ")
        );
        let overlap = query.intersection(&tokens(&haystack)).count();
        if overlap as i64 >= PHOTO_MIN_KEYWORD_OVERLAP && overlap > best_overlap {
            best_overlap = overlap;
            best = Some(
                json!({"moment_id":mid,"timestamp":ts,"when_label":when_label,"caption":caption,"people":people,
                "place":place,"feeling":feeling,"event_tags":tags,"source_ref":source_ref,"keyword_overlap":overlap,
                "uncertainty_note":"Berdasarkan caption & catatan momen yang disimpan — modul tidak melihat isi foto."}),
            );
        }
    }
    best
}
pub fn correct_photo_moment(conn: &Connection, moment_id: &str, fields: &Value) -> bool {
    let Some(obj) = fields.as_object() else {
        return false;
    };
    let mut updates: Vec<(String, String)> = vec![];
    for (k, v) in obj {
        match k.as_str() {
            "caption" | "place" | "consent_status" | "feeling" | "when_label" => {
                if let Some(s) = v.as_str() {
                    updates.push((k.clone(), s.to_string()));
                }
            }
            "people" | "event_tags" | "linked_episode_ids" => {
                if let Some(arr) = v.as_array() {
                    let col = format!("{k}_json");
                    updates.push((
                        col,
                        json_list(
                            &arr.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect::<Vec<_>>(),
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
    if updates.is_empty() {
        return false;
    }
    if let Some((_, c)) = updates.iter().find(|(k, _)| k == "consent_status") {
        if !["granted", "revoked", "unknown"].contains(&c.as_str()) {
            return false;
        }
    }
    let set_clause = updates
        .iter()
        .enumerate()
        .map(|(i, (k, _))| format!("{k}=?{}", i + 1))
        .collect::<Vec<_>>()
        .join(", ");
    let mut vals: Vec<&dyn rusqlite::ToSql> = updates
        .iter()
        .map(|(_, v)| v as &dyn rusqlite::ToSql)
        .collect();
    vals.push(&moment_id);
    conn.execute(
        &format!(
            "UPDATE photo_moments SET {set_clause} WHERE moment_id=?{}",
            updates.len() + 1
        ),
        vals.as_slice(),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}
pub fn delete_photo_moment(conn: &Connection, id: &str) -> bool {
    conn.execute("DELETE FROM photo_moments WHERE moment_id=?1", [id])
        .map(|n| n > 0)
        .unwrap_or(false)
}
pub fn count_photo_moments(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM photo_moments", [], |r| r.get(0))
        .unwrap_or(0)
}

pub fn upsert_worker_task(
    conn: &Connection,
    worker_name: &str,
    description: &str,
    status: &str,
    result_summary: &str,
    task_id: Option<&str>,
    now: &str,
) -> Value {
    let worker_name = worker_name.trim();
    if worker_name.is_empty() {
        return json!({"stored":false,"task_id":null,"reason":"empty_worker_name"});
    }
    let status = if ["pending", "running", "done", "failed"].contains(&status) {
        status
    } else {
        "pending"
    };
    if let Some(tid) = task_id {
        let row: Option<(String, Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT description,status,result_summary FROM worker_tasks WHERE task_id=?1",
                [tid],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        r.get(1)?,
                        r.get(2)?,
                    ))
                },
            )
            .ok();
        if let Some((old_desc, old_status, old_summary)) = row {
            let desc = if description.trim().is_empty() {
                old_desc
            } else {
                description.trim().to_string()
            };
            let new_summary = trunc(result_summary, 400);
            if status != old_status.as_deref().unwrap_or("")
                || ["pending", "running"].contains(&status)
                || (!new_summary.is_empty() && new_summary != old_summary.as_deref().unwrap_or(""))
            {
                let _ = conn.execute(
                    "UPDATE worker_tasks SET alerted_utc='' WHERE task_id=?1",
                    [tid],
                );
            }
            let _ = conn.execute("UPDATE worker_tasks SET worker_name=?1,description=?2,status=?3,result_summary=?4,updated_utc=?5 WHERE task_id=?6",
                params![trunc(worker_name,80), trunc(&desc,300), status, new_summary, now, tid]);
            return json!({"stored":true,"task_id":tid,"status":status,"action":"updated"});
        }
    }
    let tid = task_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| det_id("wt", &format!("{worker_name}|{description}|{now}"), 8));
    let _ = conn.execute("INSERT INTO worker_tasks(task_id,worker_name,description,status,result_summary,created_utc,updated_utc) VALUES(?1,?2,?3,?4,?5,?6,?6)",
        params![tid, trunc(worker_name,80), trunc(description,300), status, trunc(result_summary,400), now]);
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM worker_tasks", [], |r| r.get(0))
        .unwrap_or(0);
    if total > MAX_ACTIVE_WORKER_TASKS {
        let _ = conn.execute("DELETE FROM worker_tasks WHERE task_id IN (SELECT task_id FROM worker_tasks WHERE status IN ('done','failed') ORDER BY updated_utc ASC LIMIT ?1)",
            [total - MAX_ACTIVE_WORKER_TASKS]);
    }
    json!({"stored":true,"task_id":tid,"status":status,"action":"created"})
}
pub fn list_worker_tasks(conn: &Connection, limit: i64, only_active: bool) -> Vec<Value> {
    if !ENABLE_WORKER_BLACKBOARD {
        return vec![];
    }
    let sql = if only_active {
        "SELECT task_id,worker_name,description,status,result_summary,created_utc,updated_utc FROM worker_tasks WHERE status IN ('pending','running','failed') ORDER BY updated_utc DESC LIMIT ?1"
    } else {
        "SELECT task_id,worker_name,description,status,result_summary,created_utc,updated_utc FROM worker_tasks ORDER BY updated_utc DESC LIMIT ?1"
    };
    let Ok(mut st) = conn.prepare(sql) else {
        return vec![];
    };
    st.query_map([limit], |r| Ok(json!({"task_id":r.get::<_,String>(0)?,"worker_name":r.get::<_,String>(1)?,
        "description":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"result_summary":r.get::<_,Option<String>>(4)?,
        "created_utc":r.get::<_,String>(5)?,"updated_utc":r.get::<_,String>(6)?})))
        .map(|it| it.flatten().collect()).unwrap_or_default()
}
pub fn mark_worker_task_alerted(conn: &Connection, task_id: &str, now: &str) -> bool {
    conn.execute(
        "UPDATE worker_tasks SET alerted_utc=?1 WHERE task_id=?2",
        params![now, task_id],
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

pub fn add_inside_joke(
    conn: &Connection,
    phrase: &str,
    meaning: &str,
    trigger_keywords: &[String],
    now: &str,
) -> Value {
    let phrase = phrase.trim();
    if phrase.is_empty() {
        return json!({"stored":false,"joke_id":null,"reason":"empty_phrase"});
    }
    let norm = norm_text(phrase);
    let existing: Vec<(String, String)> = conn
        .prepare("SELECT joke_id,phrase FROM inside_jokes")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    for (jid, ex) in &existing {
        if norm_text(ex) == norm {
            return json!({"stored":false,"joke_id":jid,"reason":"duplicate"});
        }
    }
    if existing.len() as i64 >= MAX_INSIDE_JOKES {
        if let Ok(oldest) = conn.query_row(
            "SELECT joke_id FROM inside_jokes ORDER BY times_used ASC, created_utc ASC LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        ) {
            let _ = conn.execute("DELETE FROM inside_jokes WHERE joke_id=?1", [oldest]);
        }
    }
    let jid = det_id("jk", &format!("{phrase}|{now}"), 8);
    let kw: Vec<String> = if trigger_keywords.is_empty() {
        tokens(phrase).into_iter().take(5).collect()
    } else {
        trigger_keywords.to_vec()
    };
    let _ = conn.execute("INSERT INTO inside_jokes(joke_id,phrase,meaning,trigger_keywords_json,times_used,created_utc) VALUES(?1,?2,?3,?4,0,?5)",
        params![jid, trunc(phrase,200), trunc(meaning.trim(),300), json_list(&kw), now]);
    json!({"stored":true,"joke_id":jid,"reason":"stored"})
}
pub fn match_inside_joke(conn: &Connection, user_text: &str) -> Option<Value> {
    if !ENABLE_RELATIONSHIP_EVOLUTION {
        return None;
    }
    type R = (String, String, Option<String>, Option<String>, Option<i64>);
    let rows: Vec<R> = conn
        .prepare("SELECT joke_id,phrase,meaning,trigger_keywords_json,times_used FROM inside_jokes")
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    let lower = user_text.to_lowercase();
    let q = tokens(&lower);
    let mut best: Option<Value> = None;
    let mut best_score = 0usize;
    for (jid, phrase, meaning, kw_json, times_used) in rows {
        let hits = from_json_list(kw_json.as_deref())
            .iter()
            .map(|k| k.to_lowercase())
            .filter(|k| {
                !k.is_empty()
                    && if k.chars().count() >= 5 {
                        lower.contains(k.as_str()) || q.contains(k)
                    } else {
                        q.contains(k)
                    }
            })
            .count();
        if hits > best_score {
            best_score = hits;
            best = Some(
                json!({"joke_id":jid,"phrase":phrase,"meaning":meaning,"times_used":times_used.unwrap_or(0)+1}),
            );
        }
    }
    if let Some(b) = &best {
        let _ = conn.execute(
            "UPDATE inside_jokes SET times_used=times_used+1 WHERE joke_id=?1",
            [b["joke_id"].as_str().unwrap_or("")],
        );
    }
    best
}
pub fn v040_counts(conn: &Connection) -> Value {
    json!({"pending_curiosity_questions":count_pending_questions(conn),
           "pending_reminder_intents":count_pending_reminders(conn),
           "stored_dreams":count_stored_dreams(conn),"photo_moments":count_photo_moments(conn)})
}
fn is_quiet_hour(h: i64) -> bool {
    // Quiet window wraps midnight (23:00-07:00 in config).
    !(QUIET_HOURS_END..QUIET_HOURS_START).contains(&h)
}
pub fn evaluate_idle_heartbeat(
    conn: &Connection,
    elapsed_seconds: f64,
    energy: f64,
    is_resting: bool,
    local_hour: i64,
    social_need: f64,
    now: &str,
) -> Value {
    if !ENABLE_IDLE_HEARTBEAT {
        return json!({"should_initiate":false,"reason":"disabled"});
    }
    if is_quiet_hour(local_hour) {
        return json!({"should_initiate":false,"reason":"quiet_hours","local_hour":local_hour});
    }
    if is_resting || energy < 0.30 {
        return json!({"should_initiate":false,"reason":"resting_or_low_energy","local_hour":local_hour});
    }
    let now_unix = parse_iso_unix(now).unwrap_or(0);
    type R = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<R> = conn.prepare("SELECT intent_id,text,due_at,trigger_condition,last_surfaced_at FROM reminder_intents WHERE status IN ('pending','surfaced') ORDER BY priority DESC, due_at ASC LIMIT 5")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    for (iid, text, due_at, trigger, last_surfaced) in rows {
        if let Some(last) = last_surfaced.as_deref().and_then(parse_iso_unix) {
            if now_unix - last < REMINDER_COOLDOWN_MINUTES * 60 {
                continue;
            }
        }
        if trigger_due(trigger.as_deref(), due_at.as_deref(), "", now_unix) {
            let _ = conn.execute("UPDATE reminder_intents SET status='surfaced', last_surfaced_at=?1 WHERE intent_id=?2", params![now, iid]);
            return json!({"should_initiate":true,"reason":"due_reminder","local_hour":local_hour,
                          "suggested_payload":{"intent_id":iid,"text":text,"due_at":due_at}});
        }
    }
    type W = (String, String, String, String, Option<String>);
    let alert: Option<W> = conn.query_row("SELECT task_id,worker_name,description,status,result_summary FROM worker_tasks WHERE status IN ('done','failed') AND (alerted_utc IS NULL OR alerted_utc='') ORDER BY updated_utc DESC LIMIT 1", [],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).ok();
    if let Some((tid, name, desc, status, summary)) = alert {
        if elapsed_seconds >= 300.0 {
            mark_worker_task_alerted(conn, &tid, now);
            return json!({"should_initiate":true,"reason":format!("worker_task_{status}"),"local_hour":local_hour,
                "suggested_payload":{"task_id":tid,"worker_name":name,"description":desc,"status":status,"result_summary":summary}});
        }
    }
    let mut min_idle = IDLE_HEARTBEAT_MIN_MINUTES as f64 * 60.0;
    if social_need >= DRIVE_SOCIAL_HEARTBEAT_MIN {
        min_idle *= 0.5;
    }
    if elapsed_seconds < min_idle {
        return json!({"should_initiate":false,"reason":"idle_too_short","local_hour":local_hour});
    }
    type D = (String, Option<String>, Option<String>, Option<String>);
    if let Ok((did, theme, story, idea)) = conn.query_row("SELECT dream_id,theme,COALESCE(dream_story,''),idea_text FROM dream_records WHERE status='stored' ORDER BY created_at ASC LIMIT 1", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?))) as Result<D,_> {
        let _ = conn.execute("UPDATE dream_records SET status='surfaced' WHERE dream_id=?1", [&did]);
        return json!({"should_initiate":true,"reason":"share_dream","local_hour":local_hour,
            "suggested_payload":{"dream_id":did,"theme":theme,"dream_story":story,"idea_text":idea}});
    }
    type C = (String, String, Option<String>);
    if let Ok((qid, text, topic)) = conn.query_row("SELECT question_id,text,topic FROM curiosity_questions WHERE status='pending' ORDER BY priority DESC, created_at ASC LIMIT 1", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))) as Result<C,_> {
        if let Some(last) = get_meta(conn, "last_curiosity_offered_at").and_then(|s| parse_iso_unix(&s)) {
            if now_unix - last < CURIOSITY_COOLDOWN_MINUTES*60 {
                return json!({"should_initiate":false,"reason":"nothing_pending","local_hour":local_hour});
            }
        }
        let _ = conn.execute("UPDATE curiosity_questions SET last_offered_at=?1 WHERE question_id=?2", params![now, qid]);
        set_meta(conn, "last_curiosity_offered_at", now);
        return json!({"should_initiate":true,"reason":"curiosity_checkin","local_hour":local_hour,
            "suggested_payload":{"question_id":qid,"text":text,"topic":topic}});
    }
    json!({"should_initiate":false,"reason":"nothing_pending","local_hour":local_hour})
}
const _SENSITIVE_WORDS: &[&str] = &[
    "bangkrut",
    "benci",
    "berantem",
    "bertengkar",
    "ditipu",
    "kecewa",
    "kesal",
    "ketipu",
    "marah",
    "menangis",
    "meninggal",
    "putus",
    "rugi",
    "sakit",
    "scam",
    "sedih",
    "takut",
];
const _THEME_CONCEPTS: &[&str] = &[
    "akuarium",
    "alun-alun",
    "angkringan",
    "anjing",
    "anniversary",
    "awan",
    "balkon",
    "balon",
    "binatang",
    "bintang",
    "bioskop",
    "bola",
    "boneka",
    "buku",
    "bulan",
    "bunga",
    "burung",
    "candi",
    "cerita",
    "coklat",
    "danau",
    "dansa",
    "dapur",
    "desa",
    "dingin",
    "embun",
    "es",
    "fajar",
    "festival",
    "film",
    "foto",
    "gambar",
    "game",
    "gitar",
    "gugur",
    "gunung",
    "hadiah",
    "hamster",
    "hangat",
    "hujan",
    "hutan",
    "istana",
    "isya",
    "jadian",
    "jalan-jalan",
    "jendela",
    "kabut",
    "kafe",
    "kamar",
    "kapal",
    "karang",
    "karnaval",
    "kastil",
    "kebun",
    "kelinci",
    "kencan",
    "kereta",
    "konser",
    "kopi",
    "kota",
    "krim",
    "kucing",
    "kue",
    "kunang-kunang",
    "kupu-kupu",
    "lagu",
    "lampion",
    "langit",
    "lari",
    "laut",
    "layang-layang",
    "lebaran",
    "liburan",
    "lukis",
    "maghrib",
    "makan",
    "malam",
    "masak",
    "matahari",
    "mawar",
    "melati",
    "mobil",
    "monumen",
    "motor",
    "museum",
    "musik",
    "natal",
    "nonton",
    "nyanyi",
    "ombak",
    "pagi",
    "panas",
    "pantai",
    "pasar",
    "pasir",
    "pelangi",
    "peluk",
    "perahu",
    "pesawat",
    "piano",
    "piknik",
    "potret",
    "puisi",
    "renang",
    "restoran",
    "rumah",
    "sakura",
    "salju",
    "sampan",
    "sawah",
    "sejuk",
    "selfie",
    "semi",
    "senja",
    "sepeda",
    "siang",
    "sore",
    "subuh",
    "sungai",
    "surat",
    "taman",
    "tari",
    "teh",
    "valentine",
    "video",
    "vlog",
    "warung",
    "yoga",
];
const _TECHNICAL_WORDS: &[&str] = &[
    "account",
    "across",
    "airdrop",
    "akun",
    "api",
    "artifact",
    "astra",
    "audit",
    "auth",
    "autorisasi",
    "backup",
    "binance",
    "bounty",
    "branch",
    "bug",
    "cache",
    "client",
    "code",
    "codex",
    "cognitive",
    "commit",
    "config",
    "contract",
    "credential",
    "cron",
    "database",
    "debug",
    "downgrade",
    "download",
    "drive",
    "endpoint",
    "error",
    "exploit",
    "file",
    "folder",
    "foundry",
    "function",
    "fungsi",
    "gemini",
    "github",
    "http",
    "https",
    "immunefi",
    "instalasi",
    "install",
    "json",
    "kode",
    "konfigurasi",
    "kredensial",
    "lapisan",
    "layer",
    "link",
    "log",
    "logging",
    "login",
    "mcp",
    "migrasi",
    "migration",
    "mining",
    "mint",
    "modul",
    "module",
    "nft",
    "nim",
    "nvidia",
    "oauth",
    "otorisasi",
    "package",
    "parameter",
    "password",
    "patch",
    "pip",
    "poc",
    "prompt",
    "proxy",
    "pxio",
    "pycache",
    "pyproject",
    "python",
    "query",
    "readme",
    "relay",
    "repo",
    "restore",
    "runcrate",
    "sandi",
    "schema",
    "script",
    "secret",
    "server",
    "session",
    "severity",
    "shell",
    "sinkron",
    "sinkronisasi",
    "skema",
    "solana",
    "solidity",
    "space",
    "spark",
    "sqlite",
    "subagent",
    "sync",
    "tabel",
    "table",
    "terminal",
    "token",
    "tracker",
    "update",
    "upgrade",
    "upload",
    "url",
    "usdc",
    "uuid",
    "venv",
    "versi",
    "version",
    "vulnerability",
    "wallet",
    "widget",
    "workflow",
    "zip",
];
const _STRICT_TECHNICAL_WORDS: &[&str] = &[
    "bounty",
    "client",
    "codex",
    "credential",
    "endpoint",
    "exploit",
    "immunefi",
    "kredensial",
    "mcp",
    "oauth",
    "pip",
    "pycache",
    "pyproject",
    "solidity",
    "sqlite",
    "subagent",
    "traceback",
    "venv",
    "vulnerability",
];
// ---------- dreams (dreams.py) ----------
const DATE_TEMPLATES: &[&str] = &[
    "Kencan santai bertema {theme} — jalan-jalan tanpa agenda padat, nikmati obrolan dan suasananya.",
    "Ulangi momen {theme} versi lebih santai: pilih satu spot, duduk bareng, biarkan waktu mengalir.",
    "Date dadakan bertema {theme}: ajak user tanpa rencana detail, biar spontan dan natural."];
const PHOTO_TEMPLATES: &[&str] = &[
    "Foto bareng bertema {theme} — pose santai, ekspresi natural, cahaya sore yang hangat.",
    "Foto candid saat momen {theme}: biarkan momennya yang bicara, tanpa pose kaku.",
    "Selfie berdua dengan latar {theme}, senyum manis, tanpa filter berlebihan.",
];
const OTHER_TEMPLATES: &[&str] = &[
    "Ceritakan lagi momen {theme} ke user dan tanyakan bagian mana yang paling dia ingat.",
    "Tulis catatan pendek tentang {theme} untuk dibaca lagi nanti saat kangen.",
];
fn story_bank(category: &str) -> &'static [&'static str] {
    match category {
        "date_idea" => &["Tadi aku sempat mimpi kita lagi jalan santai di suasana {theme}, langitnya hangat dan kita ngobrol lama tanpa buru-buru.",
            "Di mimpiku barusan, aku sama user duduk berdua sambil menikmati suasana {theme}, rasanya tenang banget sampai nggak pengen bangun.",
            "Aku mimpi kita tiba-tiba nyasar ke tempat bernuansa {theme}, tapi malah ketawa-ketawa bareng dan lupa waktu."],
        "photo_idea" => &["Aku mimpi kita lagi motret momen {theme} dengan cahaya sore yang lembut, terus kamu tiba-tiba candid aku pas lagi ketawa.",
            "Di mimpiku tadi, ada potret kita berdua dengan latar {theme} yang warnanya hangat banget seperti adegan film.",
            "Sempat kebawa mimpi kita sibuk cari angle lucu bertema {theme}, ujung-ujungnya malah selfie bareng sambil senyum tipis."],
        _ => &["Tadi pas tidur aku mimpi lagi mengulang obrolan kecil tentang {theme}, suasananya akrab dan bikin kangen.",
            "Di mimpiku barusan, potongan kenangan soal {theme} muncul lagi dengan nuansa hangat yang bikin kepikiran pas bangun."],
    }
}
fn clean_word(raw: &str) -> String {
    let w = raw
        .trim_matches(|c| ".,!?\"'()[]:;".contains(c))
        .to_lowercase();
    if w.is_empty() || !w.chars().all(|c| c.is_alphabetic()) || w.chars().count() > 20 {
        String::new()
    } else {
        w
    }
}
fn summary_words(summary: &str) -> HashSet<String> {
    summary
        .split_whitespace()
        .map(clean_word)
        .filter(|w| !w.is_empty())
        .collect()
}
fn is_technical_summary(summary: &str) -> bool {
    let words = summary_words(summary);
    let tech_hits = words
        .iter()
        .filter(|w| _TECHNICAL_WORDS.contains(&w.as_str()))
        .count();
    if tech_hits == 0 {
        return false;
    }
    let has_theme = words.iter().any(|w| _THEME_CONCEPTS.contains(&w.as_str()));
    if words
        .iter()
        .any(|w| _STRICT_TECHNICAL_WORDS.contains(&w.as_str()))
        && !has_theme
    {
        return true;
    }
    tech_hits as i64 >= DREAM_TECHNICAL_WORD_THRESHOLD
}
fn pick_theme(entities: &[String], summary: &str) -> String {
    let mut matches: Vec<String> = entities
        .iter()
        .map(|e| {
            e.trim_matches(|c| ".,!?\"'()[]:;".contains(c))
                .to_lowercase()
        })
        .filter(|w| _THEME_CONCEPTS.contains(&w.as_str()))
        .collect();
    if matches.is_empty() {
        matches = summary
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c| ".,!?\"'()[]:;".contains(c))
                    .to_lowercase()
            })
            .filter(|w| _THEME_CONCEPTS.contains(&w.as_str()))
            .collect();
    }
    matches.sort_by_key(|w| std::cmp::Reverse(w.len()));
    matches
        .into_iter()
        .next()
        .unwrap_or_else(|| "kita berdua".into())
}
fn pick_category(theme: &str, summary: &str, episode_id: &str) -> &'static str {
    let _ = theme;
    let lower = summary.to_lowercase();
    if ["foto", "potret", "gambar", "selfie", "kamera"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return "photo_idea";
    }
    if ["kencan", "date", "jalan-jalan", "jalan jalan", "piknik"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return "date_idea";
    }
    if md5_u32(episode_id).is_multiple_of(2) {
        "date_idea"
    } else {
        "other"
    }
}
pub fn draft_dreams(conn: &Connection, episodes: &[Value], now: &str) -> Value {
    let mut stats = json!({"drafted":0,"skipped_duplicate":0,"skipped_sensitive":0,"skipped_low_importance":0,"skipped_technical":0});
    if !ENABLE_DREAMS {
        return stats;
    }
    let mut seen: HashSet<String> = conn
        .prepare("SELECT idea_text FROM dream_records WHERE status='stored'")
        .and_then(|mut st| {
            st.query_map([], |r| r.get::<_, String>(0))
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    let mut drafted = 0i64;
    for ep in episodes {
        if drafted >= DREAMS_PER_SLEEP_MAX {
            break;
        }
        let summary = ep["summary"].as_str().unwrap_or("");
        let importance = ep["importance_score"].as_f64().unwrap_or(0.0);
        if importance < DREAM_MIN_EPISODE_IMPORTANCE {
            stats["skipped_low_importance"] =
                json!(stats["skipped_low_importance"].as_i64().unwrap() + 1);
            continue;
        }
        let lower = summary.to_lowercase();
        if _SENSITIVE_WORDS.iter().any(|w| lower.contains(w)) {
            stats["skipped_sensitive"] = json!(stats["skipped_sensitive"].as_i64().unwrap() + 1);
            continue;
        }
        if is_technical_summary(summary) {
            stats["skipped_technical"] = json!(stats["skipped_technical"].as_i64().unwrap() + 1);
            continue;
        }
        let entities: Vec<String> = ep["entities"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let theme = pick_theme(&entities, summary);
        let node_id = ep["node_id"].as_str().unwrap_or("");
        let category = pick_category(&theme, summary, node_id);
        let story_bank = story_bank(category);
        let story = story_bank
            [(md5_u32(&format!("story|{node_id}|{theme}")) as usize) % story_bank.len()]
        .replace("{theme}", &theme);
        let bank = match category {
            "date_idea" => DATE_TEMPLATES,
            "photo_idea" => PHOTO_TEMPLATES,
            _ => OTHER_TEMPLATES,
        };
        let idea = bank[(md5_u32(&format!("{node_id}|{theme}")) as usize) % bank.len()]
            .replace("{theme}", &theme);
        if seen.contains(&idea) {
            stats["skipped_duplicate"] = json!(stats["skipped_duplicate"].as_i64().unwrap() + 1);
            continue;
        }
        let novelty = round3((0.35 + 0.6 * importance).min(0.95));
        let result = store_dream(
            conn,
            &[node_id.to_string()],
            &theme,
            &idea,
            &story,
            category,
            novelty,
            &[],
            now,
        );
        if result["stored"].as_bool() == Some(true) {
            drafted += 1;
            seen.insert(idea);
            stats["drafted"] = json!(drafted);
        } else {
            stats["skipped_duplicate"] = json!(stats["skipped_duplicate"].as_i64().unwrap() + 1);
        }
    }
    stats
}

// ---------- consolidation + sleep (consolidation.py, mcp sleep/consolidate) ----------
pub fn run_sleep_consolidation(conn: &mut Connection, now: &str) -> Value {
    let _ = ensure_memory_tables(conn);
    type R = (
        String,
        Option<String>,
        Option<f64>,
        Option<i64>,
        Option<String>,
        f64,
    );
    let high: Vec<R> = conn.prepare("SELECT node_id,summary,importance_score,access_count,entities_json,COALESCE(arousal_weight,0.0) FROM episodic_nodes WHERE importance_score>=?1 OR COALESCE(arousal_weight,0.0)>=?2 ORDER BY (0.6*importance_score+0.4*COALESCE(arousal_weight,0.0)) DESC, timestamp_utc ASC LIMIT ?3")
        .and_then(|mut st| st.query_map(params![CONSOLIDATION_PROMOTE_IMPORTANCE_MIN, CONSOLIDATION_PRESERVE_AROUSAL_MIN, CONSOLIDATION_MAX_PROMOTED],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    let (mut promoted, mut milestones) = (0i64, 0i64);
    let mut promoted_summaries: Vec<String> = vec![];
    for (node_id, summary, imp, _acc, _entities, arousal) in &high {
        let imp = imp.unwrap_or(0.0);
        let summary = summary.clone().unwrap_or_default();
        let is_milestone = *arousal >= CONSOLIDATION_MILESTONE_AROUSAL_MIN
            || imp >= CONSOLIDATION_MILESTONE_IMPORTANCE_MIN;
        let fact_id = format!("refl_{}", trunc(node_id, 8));
        let _ = conn.execute("INSERT OR REPLACE INTO semantic_facts(fact_id,category,subject,predicate,object_val,confidence,updated_utc,source,inference_status) VALUES(?1,?2,'self_experience',?3,?4,?5,?6,?7,'inferred')",
            params![fact_id, if is_milestone {"milestone"} else {"reflection_schema"},
                    if is_milestone {"milestone_memory"} else {"consolidated_insight"},
                    trunc(&summary,240), (0.6*imp + 0.4*arousal + 0.15).min(0.97), now, format!("episode:{node_id}")]);
        let _ = conn.execute(
            "UPDATE episodic_nodes SET stability_status='STABLE' WHERE node_id=?1",
            [node_id],
        );
        promoted += 1;
        if is_milestone {
            milestones += 1;
        }
        promoted_summaries.push(trunc(&summary, 200));
    }
    let _ = conn.execute("UPDATE episodic_nodes SET importance_score=importance_score*0.92 WHERE access_count<=1 AND importance_score<0.35 AND COALESCE(arousal_weight,0.0)<?1",
        [CONSOLIDATION_PRESERVE_AROUSAL_MIN]);
    let pruned = conn.execute("DELETE FROM episodic_nodes WHERE importance_score<0.12 AND access_count<=1 AND COALESCE(arousal_weight,0.0)<?1",
        [CONSOLIDATION_PRESERVE_AROUSAL_MIN]).map(|n| n as i64).unwrap_or(0);
    let preserved: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM episodic_nodes WHERE COALESCE(arousal_weight,0.0)>=?1",
            [CONSOLIDATION_PRESERVE_AROUSAL_MIN],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let telemetry_pruned = conn.execute("DELETE FROM energy_telemetry WHERE id NOT IN (SELECT id FROM energy_telemetry ORDER BY id DESC LIMIT 2000)", [])
        .map(|n| n as i64).unwrap_or(0);
    type D = (String, Option<String>, Option<f64>, Option<String>);
    let dream_rows: Vec<D> = conn.prepare("SELECT node_id,summary,importance_score,entities_json FROM episodic_nodes WHERE importance_score>=?1 ORDER BY importance_score DESC LIMIT ?2")
        .and_then(|mut st| st.query_map(params![DREAM_MIN_EPISODE_IMPORTANCE, DREAM_CANDIDATE_LIMIT],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map(|it| it.flatten().collect()))
        .unwrap_or_default();
    let dream_episodes: Vec<Value> = dream_rows.into_iter().map(|(node_id, summary, imp, entities_json)| json!({
        "node_id":node_id,"summary":summary.unwrap_or_default(),"importance_score":imp.unwrap_or(0.0),
        "entities":from_json_list(entities_json.as_deref())})).collect();
    let dream_stats = draft_dreams(conn, &dream_episodes, now);
    let reminder_sweep = sweep_expired_reminders(conn, now);
    expire_questions(conn, now);
    json!({
        "replayed_high_priority_episodes": high.len(),
        "promoted_semantic_reflections": promoted,
        "consolidated_milestones": milestones,
        "preserved_high_emotion_episodes": preserved,
        "promoted_summaries": promoted_summaries,
        "pruned_trivial_episodes": pruned,
        "telemetry_pruned": telemetry_pruned,
        "dreams_drafted": dream_stats["drafted"],
        "dreams_skipped_duplicate": dream_stats["skipped_duplicate"],
        "dreams_skipped_sensitive": dream_stats["skipped_sensitive"],
        "dreams_skipped_technical": dream_stats["skipped_technical"],
        "reminders_expired": reminder_sweep["expired"],
        "reminders_rescheduled": reminder_sweep["rescheduled"],
    })
}

/// cognitive_sleep_cycle core (Drive/md sync = G4, not here).
pub fn sleep_cycle(conn: &mut Connection, heart: &mut HeartEngine, now: &str) -> Value {
    let sleep_state = heart.enter_sleep_mode_at(now);
    let mut stats = run_sleep_consolidation(conn, now);
    stats["sleep_energy_status"] = sleep_state;
    stats
}
/// cognitive_consolidate_memory core: no resting, no energy change.
pub fn consolidate_memory(conn: &mut Connection, heart: &HeartEngine, now: &str) -> Value {
    let mut stats = run_sleep_consolidation(conn, now);
    stats["is_resting"] = json!(heart.state.is_resting);
    stats["energy"] = json!(heart.state.neuro.energy);
    stats
}
pub fn now_iso() -> String {
    utc_now_iso()
}
