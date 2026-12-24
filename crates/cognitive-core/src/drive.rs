//! Port of drive_bridge.py (v0.7.3) to full Rust — no Python helper.
//! OAuth authorized-user (env JSON / token file, refresh + write-back),
//! service-account JWT RS256, Drive API v3 files list/create/update/get_media,
//! pull-if-newer with checksum staging, push, workspace .md whitelist sync.
//! All public paths are offline-safe: errors land in `last_init_error`/bool/dict,
//! never panic, and never contain token/secret values.
use crate::config::{device_id, StatePaths, ENABLE_DRIVE_SYNC};
use crate::memory::parse_iso_unix;
use crate::mood_history::iso_from_unix;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCOPES: &[&str] = &["https://www.googleapis.com/auth/drive"];
pub const DRIVE_ROOT_FOLDER_NAME: &str = "ai_cognitive_system";
pub const DRIVE_STATE_FOLDER_NAME: &str = "live_state";
pub const DRIVE_WORKSPACE_MD_FOLDER_NAME: &str = "workspace_md";
const DRIVE_API: &str = "https://www.googleapis.com/drive/v3";
const DRIVE_UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3";
const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn sha256_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
fn trunc300(s: String) -> String {
    s.chars().take(300).collect()
}
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------- HTTP transport (real ureq / recording mock in tests) ----------
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}
pub trait HttpTransport: Send {
    fn execute(&mut self, req: &HttpRequest) -> Result<HttpResponse, String>;
}
pub struct UreqTransport {
    agent: ureq::Agent,
}
impl Default for UreqTransport {
    fn default() -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(60))
                .timeout_write(Duration::from_secs(60))
                .build(),
        }
    }
}
impl HttpTransport for UreqTransport {
    fn execute(&mut self, req: &HttpRequest) -> Result<HttpResponse, String> {
        let mut r = self.agent.request(&req.method, &req.url);
        for (k, v) in &req.headers {
            r = r.set(k, v);
        }
        let resp = if req.body.is_empty() && req.method == "GET" {
            r.call()
        } else {
            r.send_bytes(&req.body)
        };
        match resp {
            Ok(resp) => {
                let status = resp.status();
                let mut body = Vec::new();
                resp.into_reader()
                    .read_to_end(&mut body)
                    .map_err(|e| trunc300(e.to_string()))?;
                Ok(HttpResponse { status, body })
            }
            Err(ureq::Error::Status(status, resp)) => {
                let mut body = Vec::new();
                let _ = resp.into_reader().read_to_end(&mut body);
                Ok(HttpResponse { status, body })
            }
            Err(e) => Err(trunc300(e.to_string())),
        }
    }
}

// ---------- Drive API surface (real HTTP client / folder mock) ----------
pub trait DriveApi: Send {
    fn folder_root(&self) -> Option<PathBuf> {
        None
    }
    fn list_files(&mut self, query: &str) -> Result<Vec<Value>, String>;
    fn create_folder(&mut self, name: &str, parent: Option<&str>) -> Result<String, String>;
    fn upload(
        &mut self,
        name: &str,
        parent: &str,
        mime: &str,
        bytes: &[u8],
        existing: Option<&str>,
    ) -> Result<String, String>;
    fn download(&mut self, file_id: &str) -> Result<Vec<u8>, String>;
}

pub struct DriveHttpClient<T: HttpTransport> {
    pub transport: T,
    access_token: String,
    pub api_base: String,
    pub upload_base: String,
}
impl<T: HttpTransport> DriveHttpClient<T> {
    pub fn new(transport: T, access_token: String) -> Self {
        Self {
            transport,
            access_token,
            api_base: DRIVE_API.into(),
            upload_base: DRIVE_UPLOAD_API.into(),
        }
    }
    fn call(
        &mut self,
        method: &str,
        url: String,
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Value, String> {
        let mut headers = vec![(
            "Authorization".into(),
            format!("Bearer {}", self.access_token),
        )];
        if let Some(ct) = content_type {
            headers.push(("Content-Type".into(), ct.into()));
        }
        let resp = self.transport.execute(&HttpRequest {
            method: method.into(),
            url,
            headers,
            body,
        })?;
        if !(200..300).contains(&resp.status) {
            return Err(trunc300(format!(
                "drive http {}: {}",
                resp.status,
                String::from_utf8_lossy(&resp.body)
            )));
        }
        if resp.body.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&resp.body).map_err(|e| trunc300(e.to_string()))
    }
}
impl<T: HttpTransport> DriveApi for DriveHttpClient<T> {
    fn list_files(&mut self, query: &str) -> Result<Vec<Value>, String> {
        let mut files = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/files?q={}&spaces=drive&fields={}",
                self.api_base,
                url_encode(query),
                url_encode("files(id,name),nextPageToken")
            );
            if let Some(p) = &page {
                url += &format!("&pageToken={}", url_encode(p));
            }
            let v = self.call("GET", url, None, vec![])?;
            if let Some(arr) = v.get("files").and_then(|f| f.as_array()) {
                files.extend(arr.iter().cloned());
            }
            page = v
                .get("nextPageToken")
                .and_then(|p| p.as_str())
                .map(|s| s.to_string());
            if page.is_none() {
                break;
            }
        }
        Ok(files)
    }
    fn create_folder(&mut self, name: &str, parent: Option<&str>) -> Result<String, String> {
        let mut meta = json!({"name": name, "mimeType": "application/vnd.google-apps.folder"});
        if let Some(p) = parent {
            meta["parents"] = json!([p]);
        }
        let v = self.call(
            "POST",
            format!("{}/files?fields=id", self.api_base),
            Some("application/json"),
            serde_json::to_vec(&meta).unwrap_or_default(),
        )?;
        v.get("id")
            .and_then(|i| i.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "drive create folder: no id".to_string())
    }
    fn upload(
        &mut self,
        name: &str,
        parent: &str,
        mime: &str,
        bytes: &[u8],
        existing: Option<&str>,
    ) -> Result<String, String> {
        // multipart/related: metadata part + media part (Drive v3 uploadType=multipart)
        let boundary = format!("cognitive_{}", &sha256_hex(bytes)[..16]);
        let meta = if existing.is_some() {
            json!({"name": name})
        } else {
            json!({"name": name, "parents": [parent]})
        };
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(&serde_json::to_vec(&meta).unwrap_or_default());
        body.extend_from_slice(
            format!("\r\n--{boundary}\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
        let ct = format!("multipart/related; boundary={boundary}");
        let (method, url) = match existing {
            Some(id) => (
                "PATCH",
                format!(
                    "{}/files/{}?uploadType=multipart&fields=id",
                    self.upload_base,
                    url_encode(id)
                ),
            ),
            None => (
                "POST",
                format!("{}/files?uploadType=multipart&fields=id", self.upload_base),
            ),
        };
        let v = self.call(method, url, Some(&ct), body)?;
        Ok(v.get("id")
            .and_then(|i| i.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| existing.unwrap_or_default().to_string()))
    }
    fn download(&mut self, file_id: &str) -> Result<Vec<u8>, String> {
        let req = HttpRequest {
            method: "GET".into(),
            url: format!("{}/files/{}?alt=media", self.api_base, url_encode(file_id)),
            headers: vec![(
                "Authorization".into(),
                format!("Bearer {}", self.access_token),
            )],
            body: vec![],
        };
        let resp = self.transport.execute(&req)?;
        if !(200..300).contains(&resp.status) {
            return Err(trunc300(format!("drive download http {}", resp.status)));
        }
        Ok(resp.body)
    }
}

/// Folder-backed Drive mock for Q6: ids are relative paths, upload updates in
/// place (same parent+name never duplicates), folders are real directories.
pub struct FolderDriveApi {
    pub root: PathBuf,
}
impl FolderDriveApi {
    pub fn new(root: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&root);
        Self { root }
    }
    fn abs(&self, id: &str) -> PathBuf {
        if id.is_empty() {
            self.root.clone()
        } else {
            self.root.join(id)
        }
    }
    fn rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    }
}
impl DriveApi for FolderDriveApi {
    fn folder_root(&self) -> Option<PathBuf> {
        Some(self.root.clone())
    }
    fn list_files(&mut self, query: &str) -> Result<Vec<Value>, String> {
        // Understand the two query shapes the bridge emits.
        let name = query
            .split("name = '")
            .nth(1)
            .and_then(|s| s.split('\'').next())
            .unwrap_or("");
        let parent = query
            .split('\'')
            .collect::<Vec<_>>()
            .windows(2)
            .find(|w| w[1].starts_with(" in parents"))
            .map(|w| w[0].to_string());
        let dir = parent
            .as_deref()
            .map(|p| self.abs(p))
            .unwrap_or_else(|| self.root.clone());
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy() == name {
                    out.push(json!({"id": self.rel(&e.path()), "name": name}));
                }
            }
        }
        Ok(out)
    }
    fn create_folder(&mut self, name: &str, parent: Option<&str>) -> Result<String, String> {
        let dir = parent
            .map(|p| self.abs(p))
            .unwrap_or_else(|| self.root.clone())
            .join(name);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(self.rel(&dir))
    }
    fn upload(
        &mut self,
        name: &str,
        parent: &str,
        _mime: &str,
        bytes: &[u8],
        existing: Option<&str>,
    ) -> Result<String, String> {
        let dest = existing
            .map(|id| self.abs(id))
            .unwrap_or_else(|| self.abs(parent).join(name));
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, bytes).map_err(|e| e.to_string())?;
        Ok(self.rel(&dest))
    }
    fn download(&mut self, file_id: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.abs(file_id)).map_err(|e| e.to_string())
    }
}

// ---------- OAuth / service-account token acquisition ----------
fn form_encode(pairs: &[(&str, &str)]) -> Vec<u8> {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
        .into_bytes()
}
fn token_post<T: HttpTransport>(
    t: &mut T,
    uri: &str,
    pairs: &[(&str, &str)],
) -> Result<Value, String> {
    let resp = t.execute(&HttpRequest {
        method: "POST".into(),
        url: uri.into(),
        headers: vec![(
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        )],
        body: form_encode(pairs),
    })?;
    let v: Value = serde_json::from_slice(&resp.body).unwrap_or(json!({}));
    if !(200..300).contains(&resp.status) || v.get("access_token").is_none() {
        let err = v
            .get("error")
            .and_then(|e| e.as_str())
            .unwrap_or("token request failed");
        return Err(trunc300(format!("oauth init failed: {err}")));
    }
    Ok(v)
}
fn expiry_unix(info: &Value) -> Option<i64> {
    match info.get("expiry") {
        Some(Value::String(s)) => parse_iso_unix(s),
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    }
}

/// Authorized-user flow. Returns access token; refreshes + writes token file
/// back when expired (Python parity). Never logs token material.
pub fn oauth_access_token<T: HttpTransport>(
    t: &mut T,
    info: &Value,
    token_path: Option<&Path>,
    now: i64,
) -> Result<String, String> {
    let access = info
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let expired = expiry_unix(info)
        .map(|e| e <= now)
        .unwrap_or(access.is_empty());
    if !expired && !access.is_empty() {
        return Ok(access.to_string());
    }
    let refresh = info
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if refresh.is_empty() {
        return Err("oauth credentials invalid".into());
    }
    let uri = info
        .get("token_uri")
        .and_then(|v| v.as_str())
        .unwrap_or(DEFAULT_TOKEN_URI);
    let client_id = info.get("client_id").and_then(|v| v.as_str()).unwrap_or("");
    let client_secret = info
        .get("client_secret")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let v = token_post(
        t,
        uri,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", client_id),
            ("client_secret", client_secret),
        ],
    )?;
    let new_access = v["access_token"].as_str().unwrap_or_default().to_string();
    if let Some(path) = token_path {
        let mut out = info.clone();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("access_token".into(), json!(new_access));
            if let Some(r) = v.get("refresh_token") {
                obj.insert("refresh_token".into(), r.clone());
            }
            let ttl = v.get("expires_in").and_then(|e| e.as_i64()).unwrap_or(3600);
            obj.insert("expiry".into(), json!(iso_from_unix(now + ttl)));
        }
        let _ = std::fs::write(path, serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    Ok(new_access)
}

/// Service-account JWT (RS256) -> access token.
pub fn service_account_access_token<T: HttpTransport>(
    t: &mut T,
    info: &Value,
    now: i64,
) -> Result<String, String> {
    use rsa::pkcs8::DecodePrivateKey;
    let email = info
        .get("client_email")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let pem = info
        .get("private_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let uri = info
        .get("token_uri")
        .and_then(|v| v.as_str())
        .unwrap_or(DEFAULT_TOKEN_URI);
    let key = rsa::RsaPrivateKey::from_pkcs8_pem(pem)
        .map_err(|_| "service account init failed: bad private key".to_string())?;
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({"iss": email, "scope": SCOPES.join(" "), "aud": uri,
        "iat": now, "exp": now + 3600});
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap_or_default());
    let signing_input = format!("{header}.{payload}");
    let digest = Sha256::digest(signing_input.as_bytes());
    let sig = key
        .sign(rsa::Pkcs1v15Sign::new::<Sha256>(), &digest)
        .map_err(|_| "service account init failed: sign".to_string())?;
    let jwt = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(sig));
    let v = token_post(
        t,
        uri,
        &[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", &jwt),
        ],
    )?;
    Ok(v["access_token"].as_str().unwrap_or_default().to_string())
}

// ---------- Bridge ----------
pub struct DriveSyncBridge {
    pub local_dir: PathBuf,
    pub device_id: String,
    pub meta_path: PathBuf,
    pub heart_path: PathBuf,
    pub db_path: PathBuf,
    pub mood_history_path: PathBuf,
    pub md_hashes_path: PathBuf,
    pub token_path: PathBuf,
    pub client_secret_path: PathBuf,
    pub pull_cooldown_sec: f64,
    pub last_init_error: Option<String>,
    pub enable_sync: bool,
    pub now_override: Option<i64>,
    api: Option<Box<dyn DriveApi>>,
    state_folder_id: Option<String>,
    root_folder_id: Option<String>,
    ws_md_folder_id: Option<String>,
    file_id_cache: HashMap<String, String>,
    last_pull_check: Option<Instant>,
}
impl DriveSyncBridge {
    fn blank(paths: StatePaths, device: String) -> Self {
        let _ = std::fs::create_dir_all(&paths.local_dir);
        Self {
            md_hashes_path: paths.local_dir.join("md_backup_hashes.json"),
            meta_path: paths.meta_path,
            heart_path: paths.heart_path,
            db_path: paths.db_path,
            mood_history_path: paths.mood_history_path,
            token_path: paths.token_path,
            client_secret_path: paths.client_secret_path,
            local_dir: paths.local_dir,
            device_id: device,
            pull_cooldown_sec: 60.0,
            last_init_error: None,
            enable_sync: ENABLE_DRIVE_SYNC,
            now_override: None,
            api: None,
            state_folder_id: None,
            root_folder_id: None,
            ws_md_folder_id: None,
            file_id_cache: HashMap::new(),
            last_pull_check: None,
        }
    }
    /// Offline / mock constructor (tests, folder uji). No credential files read.
    pub fn with_api(local_dir: PathBuf, device: String, api: Option<Box<dyn DriveApi>>) -> Self {
        let mut b = Self::blank(StatePaths::with_dir(local_dir), device);
        if api.is_none() {
            b.last_init_error = Some("no credentials configured".into());
        }
        b.api = api;
        b
    }
    /// Production constructor: env token JSON -> token file -> service account
    /// env/file (Python order). Failure = offline bridge + last_init_error.
    pub fn from_env() -> Self {
        Self::with_transport(StatePaths::from_env(), UreqTransport::default())
    }
    pub fn with_transport<T: HttpTransport + 'static>(paths: StatePaths, mut transport: T) -> Self {
        let mut b = Self::blank(paths, device_id());
        let now = now_unix();
        let mut error: Option<String> = None;
        // 1) authorized user
        let oauth_info: Option<(Value, Option<PathBuf>)> =
            if let Ok(raw) = std::env::var("GDRIVE_OAUTH_TOKEN_JSON") {
                serde_json::from_str(&raw)
                    .ok()
                    .map(|v| (v, Some(b.token_path.clone())))
            } else if b.token_path.exists() {
                std::fs::read_to_string(&b.token_path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .map(|v| (v, Some(b.token_path.clone())))
            } else {
                None
            };
        if let Some((info, write_back)) = oauth_info {
            match oauth_access_token(&mut transport, &info, write_back.as_deref(), now) {
                Ok(token) if !token.is_empty() => {
                    b.api = Some(Box::new(DriveHttpClient::new(transport, token)));
                    return b;
                }
                Ok(_) => error = Some("oauth credentials invalid".into()),
                Err(e) => error = Some(e),
            }
        }
        // 2) service account
        let sa_path = std::env::var("GDRIVE_CREDENTIALS_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| b.local_dir.join("service_account.json"));
        let sa_info: Option<Value> = if let Ok(raw) = std::env::var("GDRIVE_SERVICE_ACCOUNT_JSON") {
            serde_json::from_str(&raw).ok()
        } else if sa_path.exists() {
            std::fs::read_to_string(&sa_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
        } else {
            None
        };
        if let Some(info) = sa_info {
            match service_account_access_token(&mut transport, &info, now) {
                Ok(token) if !token.is_empty() => {
                    b.api = Some(Box::new(DriveHttpClient::new(transport, token)));
                    b.last_init_error = None;
                    return b;
                }
                Ok(_) => error = Some("service account init failed: empty token".into()),
                Err(e) => error = Some(e),
            }
        }
        b.last_init_error = Some(error.unwrap_or_else(|| "no credentials configured".into()));
        b
    }
    pub fn connected(&self) -> bool {
        self.api.is_some()
    }
    /// Mock folder root if api is FolderDriveApi (async worker rebuild).
    pub fn folder_api_root(&self) -> Option<PathBuf> {
        self.api.as_ref().and_then(|a| a.folder_root())
    }
    fn now(&self) -> i64 {
        self.now_override.unwrap_or_else(now_unix)
    }
    fn now_iso(&self) -> String {
        iso_from_unix(self.now())
    }

    fn get_or_create_folder(&mut self, name: &str, parent: Option<&str>) -> Result<String, String> {
        let key = format!("folder:{}:{name}", parent.unwrap_or("root"));
        if let Some(id) = self.file_id_cache.get(&key) {
            return Ok(id.clone());
        }
        let mut q = format!("name = '{name}' and mimeType = 'application/vnd.google-apps.folder' and trashed = false");
        if let Some(p) = parent {
            q += &format!(" and '{p}' in parents");
        }
        let api = self.api.as_mut().ok_or("drive offline")?;
        let files = api.list_files(&q)?;
        let id = if let Some(f) = files.first() {
            f.get("id")
                .and_then(|i| i.as_str())
                .unwrap_or_default()
                .to_string()
        } else {
            api.create_folder(name, parent)?
        };
        self.file_id_cache.insert(key, id.clone());
        Ok(id)
    }
    fn ensure_state_folder(&mut self) -> Option<String> {
        self.api.as_ref()?;
        if let Some(id) = &self.state_folder_id {
            return Some(id.clone());
        }
        let root = self
            .get_or_create_folder(DRIVE_ROOT_FOLDER_NAME, None)
            .ok()?;
        self.root_folder_id = Some(root.clone());
        let id = self
            .get_or_create_folder(DRIVE_STATE_FOLDER_NAME, Some(&root))
            .ok()?;
        self.state_folder_id = Some(id.clone());
        Some(id)
    }
    fn ensure_ws_md_folder(&mut self) -> Option<String> {
        self.api.as_ref()?;
        if let Some(id) = &self.ws_md_folder_id {
            return Some(id.clone());
        }
        let root = match &self.root_folder_id {
            Some(r) => r.clone(),
            None => {
                let r = self
                    .get_or_create_folder(DRIVE_ROOT_FOLDER_NAME, None)
                    .ok()?;
                self.root_folder_id = Some(r.clone());
                r
            }
        };
        let id = self
            .get_or_create_folder(DRIVE_WORKSPACE_MD_FOLDER_NAME, Some(&root))
            .ok()?;
        self.ws_md_folder_id = Some(id.clone());
        Some(id)
    }
    fn find_remote_file_id(&mut self, filename: &str, folder_id: &str) -> Option<String> {
        let key = format!("file:{folder_id}:{filename}");
        if let Some(id) = self.file_id_cache.get(&key) {
            return Some(id.clone());
        }
        let q = format!("name = '{filename}' and '{folder_id}' in parents and trashed = false");
        let files = self.api.as_mut()?.list_files(&q).ok()?;
        let id = files.first()?.get("id")?.as_str()?.to_string();
        self.file_id_cache.insert(key, id.clone());
        Some(id)
    }
    fn upload_file(&mut self, local: &Path, folder_id: &str, mime: &str) -> Result<(), String> {
        if !local.exists() {
            return Ok(());
        }
        let name = local
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let existing = self.find_remote_file_id(&name, folder_id);
        let bytes = std::fs::read(local).map_err(|e| e.to_string())?;
        let id = self.api.as_mut().ok_or("drive offline")?.upload(
            &name,
            folder_id,
            mime,
            &bytes,
            existing.as_deref(),
        )?;
        self.file_id_cache
            .insert(format!("file:{folder_id}:{name}"), id);
        Ok(())
    }
    fn checkpoint_sqlite(&self) {
        if !self.db_path.exists() {
            return;
        }
        if let Ok(conn) = rusqlite::Connection::open(&self.db_path) {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
    pub fn read_local_meta(&self) -> Option<Value> {
        std::fs::read_to_string(&self.meta_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .filter(|v: &Value| v.is_object())
    }
    fn write_sync_meta(&self) {
        let now = self.now();
        let meta = json!({
            "last_sync_utc": iso_from_unix(now),
            "active_device": self.device_id,
            "lock_expires_utc": iso_from_unix(now + 300),
            "checksums": {
                "heart_state.json": sha256_file(&self.heart_path),
                "cognitive_memory.db": sha256_file(&self.db_path),
                "mood_history.jsonl": sha256_file(&self.mood_history_path),
            }
        });
        let _ = std::fs::write(
            &self.meta_path,
            serde_json::to_string_pretty(&meta).unwrap_or_default(),
        );
    }
    fn record_push_attempt(&self) {
        let mut meta = self.read_local_meta().unwrap_or_else(|| json!({}));
        if let Some(o) = meta.as_object_mut() {
            o.insert("last_attempt_utc".into(), json!(self.now_iso()));
        }
        let _ = std::fs::write(
            &self.meta_path,
            serde_json::to_string_pretty(&meta).unwrap_or_default(),
        );
    }

    pub fn pull_if_newer(&mut self, force: bool) -> (bool, f64) {
        let now = self.now();
        let local_meta = self.read_local_meta();
        let local_ts = local_meta
            .as_ref()
            .and_then(|m| m.get("last_sync_utc"))
            .and_then(|v| v.as_str())
            .and_then(parse_iso_unix);
        let local_delta = local_ts.map(|t| (now - t).max(0) as f64).unwrap_or(0.0);
        if self.api.is_none() {
            return (false, local_delta);
        }
        if !force {
            if let Some(last) = self.last_pull_check {
                if last.elapsed().as_secs_f64() < self.pull_cooldown_sec && self.heart_path.exists()
                {
                    return (false, local_delta);
                }
            }
        }
        self.last_pull_check = Some(Instant::now());
        let folder = match self.ensure_state_folder() {
            Some(f) => f,
            None => return (false, local_delta),
        };
        let meta_id = match self.find_remote_file_id("sync_meta.json", &folder) {
            Some(id) => id,
            None => return (false, local_delta),
        };
        let remote_meta: Value = match self
            .api
            .as_mut()
            .unwrap()
            .download(&meta_id)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            Some(v) => v,
            None => return (false, local_delta),
        };
        let remote_ts = remote_meta
            .get("last_sync_utc")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_unix);
        let should_restore = local_ts.is_none()
            || remote_ts
                .map(|r| local_ts.map(|l| r > l).unwrap_or(true))
                .unwrap_or(false)
            || !self.heart_path.exists();
        if !should_restore {
            return (false, local_delta);
        }
        let checksums = remote_meta.get("checksums").cloned().unwrap_or(json!({}));
        for (fname, target) in [
            ("heart_state.json", self.heart_path.clone()),
            ("cognitive_memory.db", self.db_path.clone()),
            ("mood_history.jsonl", self.mood_history_path.clone()),
        ] {
            if let Some(fid) = self.find_remote_file_id(fname, &folder) {
                if let Ok(bytes) = self.api.as_mut().unwrap().download(&fid) {
                    let staging = self.local_dir.join(format!("{fname}.staging"));
                    if std::fs::write(&staging, &bytes).is_ok() {
                        let expected = checksums.get(fname).and_then(|v| v.as_str());
                        let actual = sha256_file(&staging);
                        if expected.is_none() || expected == actual.as_deref() {
                            let _ = std::fs::rename(&staging, &target)
                                .or_else(|_| std::fs::copy(&staging, &target).map(|_| ()));
                        }
                        let _ = std::fs::remove_file(&staging);
                    }
                }
            }
        }
        let _ = std::fs::write(
            &self.meta_path,
            serde_json::to_string_pretty(&remote_meta).unwrap_or_default(),
        );
        (
            true,
            remote_ts.map(|r| (now - r).max(0) as f64).unwrap_or(0.0),
        )
    }

    pub fn push_state(&mut self, include_memory_db: bool, async_mode: bool) -> bool {
        if include_memory_db && self.db_path.exists() {
            self.checkpoint_sqlite();
        }
        if !self.enable_sync || self.api.is_none() {
            self.record_push_attempt();
            return false;
        }
        if async_mode {
            // Python spawns a daemon thread and returns True ("started").
            // Rust bridge is &mut (single-client stdio); caller in G5 owns the
            // thread boundary. Synchronous upload here keeps semantics honest:
            // return value = upload actually succeeded.
        }
        let folder = match self.ensure_state_folder() {
            Some(f) => f,
            None => return false,
        };
        let heart = self.heart_path.clone();
        let mood = self.mood_history_path.clone();
        let db = self.db_path.clone();
        let meta = self.meta_path.clone();
        let r = (|| -> Result<(), String> {
            self.upload_file(&heart, &folder, "application/json")?;
            if mood.exists() {
                self.upload_file(&mood, &folder, "application/x-ndjson")?;
            }
            if include_memory_db && db.exists() {
                self.upload_file(&db, &folder, "application/x-sqlite3")?;
            }
            self.write_sync_meta();
            self.upload_file(&meta, &folder, "application/json")?;
            Ok(())
        })();
        match r {
            Ok(()) => {
                self.last_pull_check = Some(Instant::now());
                true
            }
            Err(e) => {
                eprintln!("[DriveSyncBridge] Push gagal: {}", trunc300(e));
                false
            }
        }
    }

    fn drive_rel_parts(md_file: &Path, ws: &Path) -> Vec<String> {
        let rel = md_file.strip_prefix(ws).unwrap_or(md_file);
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        if parts.len() >= 2 && parts[0] == "workspace" && parts[1] == "goals" {
            parts[1..].to_vec()
        } else {
            parts
        }
    }

    pub fn sync_workspace_markdown(
        &mut self,
        workspace_dir: Option<&str>,
        promoted: Option<&[String]>,
    ) -> Value {
        let ws = workspace_dir
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("COGNITIVE_WORKSPACE_DIR")
                    .ok()
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        if !ws.exists() {
            return json!({"uploaded_md_count": 0, "skipped_unchanged_count": 0});
        }
        let mem_md = if ws.join("MEMORY.md").exists() {
            ws.join("MEMORY.md")
        } else {
            ws.join("memory.md")
        };
        if let Some(summaries) = promoted {
            if mem_md.exists() {
                if let Ok(existing) = std::fs::read_to_string(&mem_md) {
                    let new_lines: Vec<&String> = summaries
                        .iter()
                        .filter(|s| !existing.contains(s.as_str()))
                        .collect();
                    if !new_lines.is_empty() {
                        let stamp = &self.now_iso()[..16].replace('T', " ");
                        let block = format!(
                            "\n\n### Consolidated Sleep Insights ({stamp} UTC)\n{}",
                            new_lines
                                .iter()
                                .map(|l| format!("- {l}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        );
                        let _ =
                            std::fs::write(&mem_md, format!("{}{block}\n", existing.trim_end()));
                    }
                }
            }
        }
        if self.api.is_none() {
            return json!({"uploaded_md_count": 0, "skipped_unchanged_count": 0, "reason": "drive_offline"});
        }
        let mut known: Map<String, Value> = std::fs::read_to_string(&self.md_hashes_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let mut md_files: Vec<PathBuf> = Vec::new();
        for name in [
            "IDENTITY.md",
            "SOUL.md",
            "USER.md",
            "MEMORY.md",
            "AGENTS.md",
            "TOOLS.md",
            "PROACTIVE_PREFERENCES.md",
        ] {
            let p = ws.join(name);
            if p.is_file() {
                md_files.push(p);
            }
        }
        let glob_md = |dir: &Path, out: &mut Vec<PathBuf>| {
            if let Ok(rd) = std::fs::read_dir(dir) {
                let mut v: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && p.extension().map(|e| e == "md").unwrap_or(false))
                    .collect();
                v.sort();
                out.extend(v);
            }
        };
        glob_md(&ws.join("memory"), &mut md_files);
        glob_md(&ws.join("memory/bank"), &mut md_files);
        if let Ok(rd) = std::fs::read_dir(ws.join("workspace/goals")) {
            let mut goals: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            goals.sort();
            for g in goals {
                glob_md(&g, &mut md_files);
            }
        }
        let ws_folder = match self.ensure_ws_md_folder() {
            Some(f) => f,
            None => return json!({"uploaded_md_count": 0, "skipped_unchanged_count": 0}),
        };
        let (mut uploaded, mut skipped) = (0i64, 0i64);
        for md_file in &md_files {
            let rel_parts = Self::drive_rel_parts(md_file, &ws);
            let rel_key = rel_parts.join("/");
            let hash = match sha256_file(md_file) {
                Some(h) => h,
                None => continue,
            };
            if known.get(&rel_key).and_then(|v| v.as_str()) == Some(hash.as_str()) {
                skipped += 1;
                continue;
            }
            let mut parent = ws_folder.clone();
            let mut ok = true;
            for sub in &rel_parts[..rel_parts.len().saturating_sub(1)] {
                match self.get_or_create_folder(sub, Some(&parent.clone())) {
                    Ok(id) => parent = id,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            match self.upload_file(md_file, &parent, "text/markdown") {
                Ok(()) => {
                    known.insert(rel_key, json!(hash));
                    uploaded += 1;
                }
                Err(e) => {
                    return json!({"uploaded_md_count": uploaded,
                    "skipped_unchanged_count": skipped, "error": trunc300(e)})
                }
            }
        }
        let _ = std::fs::write(
            &self.md_hashes_path,
            serde_json::to_string_pretty(&Value::Object(known)).unwrap_or_default(),
        );
        json!({"uploaded_md_count": uploaded, "skipped_unchanged_count": skipped})
    }
}
