//! Provider profiles (2026-12-02, docs/research-openrouter.md): sessions
//! whose model calls go to an Anthropic-compatible gateway - OpenRouter
//! first - instead of the Claude login. Claude Code stays the harness, so
//! hooks, the mod, the inbox, approvals and transcripts work as they do for
//! any session; only the endpoint behind it changes.
//!
//! A profile reaches a session as one settings file, passed with
//! `claude --settings FILE` on every launch path (new, resume, fork,
//! `--bg`, the print-mode fork). Its `env` points Claude Code at the
//! gateway and maps the model aliases; its `apiKeyHelper` runs
//! `imperatorium provider key NAME`, so the key is never on a command line
//! or in a file Claude Code reads; its `modelPicker` lists the profile's
//! models, so Claude Code's own `/model` and the catalog probe show them;
//! its `modelSettings` gives each model its real context window (Claude
//! Code assumes 1M for a model it does not know). Checked against Claude
//! Code 2.1.334 (docs/openrouter-spike.md): the settings `env` reaches a
//! `--bg` session and the hooks, and the helper's key is used without
//! logging the subscription out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use serde_json::{json, Map, Value};

/// The profile config.json gets when it names none: OpenRouter, off until
/// a key is set.
pub const OPENROUTER: &str = "openrouter";
pub const OPENROUTER_BASE: &str = "https://openrouter.ai/api";

/// The models an OpenRouter profile offers when config.json lists none:
/// the ones that passed the qualification runs (docs/openrouter-spike.md),
/// strongest first. The first is the default for opus/sonnet/fable.
pub const DEFAULT_MODELS: &[&str] = &[
    "z-ai/glm-5.4",
    "moonshotai/kimi-k2.7-code",
    "deepseek/deepseek-v4-pro-0813",
    "moonshotai/kimi-k3.1-pro",
    "openai/gpt-6.2-sol",
    "anthropic/claude-sonnet-5.5",
    "anthropic/claude-opus-5.5",
    "deepseek/deepseek-v4.1-flash",
];
/// Background calls (titles, summaries) and the `haiku` alias.
pub const DEFAULT_HAIKU: &str = "deepseek/deepseek-v4.1-flash";
/// A profile session starts in this mode unless the person picks one:
/// the person's own default may be bypassPermissions, which is no place
/// for a model nobody has watched work yet.
pub const DEFAULT_PERMISSION_MODE: &str = "acceptEdits";
/// Claude Code's `autoCompactWindow` takes no less.
const MIN_COMPACT_WINDOW: u64 = 100_000;
/// The gateway's model list is asked again after a day.
pub const CATALOG_MAX_AGE: f64 = 86400.0;

/// One profile, as config.json's `providers.<name>` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub label: String,
    pub enabled: bool,
    pub base_url: String,
    /// Model ids, in the order the pickers show them.
    pub models: Vec<String>,
    /// opus / sonnet / fable resolve to this; first of `models` when unset.
    pub main: Option<String>,
    pub haiku: Option<String>,
    pub subagent: Option<String>,
    /// None: the person's own default mode.
    pub permission_mode: Option<String>,
    /// More `env` for the session, e.g. a switch a model needs.
    pub env: Map<String, Value>,
    /// The prompt cache's lifetimes on it ("5m" / "1h"): conversation,
    /// then subagents and background calls. None: Claude Code's default.
    pub cache_conversation: Option<String>,
    pub cache_subagents: Option<String>,
}

impl Profile {
    pub fn main_model(&self) -> Option<&str> {
        self.main.as_deref().filter(|m| !m.is_empty()).or(self.models.first().map(String::as_str))
    }

    pub fn is_openrouter(&self) -> bool {
        self.base_url.trim_end_matches('/').starts_with("https://openrouter.ai")
    }

    /// `{base}/v1/<rest>`.
    pub fn api(&self, rest: &str) -> String {
        format!("{}/v1/{}", self.base_url.trim_end_matches('/'), rest.trim_start_matches('/'))
    }
}

/// Pure: a profile name is a short lowercase word, so it can name a file.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Pure: a model id fit for a command line and a settings file. The same
/// characters `launch::add_model` takes.
pub fn valid_model(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 120
        && !m.starts_with('-')
        && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._[]:@/".contains(c))
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Pure: the profiles config.json names (`providers`), and OpenRouter when
/// it names none. A profile with a bad name or base URL is left out.
pub fn profiles(config: &Value) -> Vec<Profile> {
    let mut out = Vec::new();
    let given = config.get("providers").and_then(Value::as_object);
    let mut entries: Vec<(String, Value)> = given
        .map(|m| m.iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    if !entries.iter().any(|(k, _)| k == OPENROUTER) {
        entries.insert(0, (OPENROUTER.into(), json!({})));
    }
    for (name, v) in entries {
        if !valid_name(&name) {
            continue;
        }
        let base_url = text(v.get("base_url")).unwrap_or_else(|| {
            if name == OPENROUTER { OPENROUTER_BASE.into() } else { String::new() }
        });
        if !base_url.starts_with("https://") && !base_url.starts_with("http://127.0.0.1") && !base_url.starts_with("http://localhost") {
            continue;
        }
        let mut models: Vec<String> = v
            .get("models")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|m| text(Some(m))).filter(|m| valid_model(m)).collect())
            .unwrap_or_default();
        if models.is_empty() && name == OPENROUTER && v.get("models").is_none() {
            models = DEFAULT_MODELS.iter().map(|s| s.to_string()).collect();
        }
        let mut seen = std::collections::HashSet::new();
        models.retain(|m| seen.insert(m.clone()));
        let model_field = |k: &str| text(v.get(k)).filter(|m| valid_model(m));
        let haiku = model_field("haiku").or_else(|| (name == OPENROUTER).then(|| DEFAULT_HAIKU.to_string()));
        let permission_mode = match v.get("permission_mode") {
            None => Some(DEFAULT_PERMISSION_MODE.to_string()),
            Some(Value::Null) => None,
            Some(m) => text(Some(m)).filter(|m| crate::launch::PERMISSION_MODES.contains(&m.as_str())),
        };
        let env = v
            .get("env")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter(|(k, val)| env_key_ok(k) && val.is_string())
                    .map(|(k, val)| (k.clone(), val.clone()))
                    .collect()
            })
            .unwrap_or_default();
        out.push(Profile {
            label: text(v.get("label")).unwrap_or_else(|| if name == OPENROUTER { "OpenRouter".into() } else { name.clone() }),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            name,
            base_url,
            models,
            main: model_field("main"),
            haiku,
            subagent: model_field("subagent"),
            permission_mode,
            env,
            cache_conversation: crate::launch::cache_ttl(v.get("cache_conversation")).map(str::to_string),
            cache_subagents: crate::launch::cache_ttl(v.get("cache_subagents")).map(str::to_string),
        });
    }
    out
}

/// Pure: an `env` key a profile may set. Never the ones that would point
/// its hooks somewhere else or hand it a key in the clear.
fn env_key_ok(k: &str) -> bool {
    let upper = k.to_ascii_uppercase();
    !k.is_empty()
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !upper.starts_with("IMPERATORIUM_")
        && !["ANTHROPIC_BASE_URL", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "PATH"].contains(&upper.as_str())
}

pub fn find<'a>(all: &'a [Profile], name: &str) -> Option<&'a Profile> {
    all.iter().find(|p| p.name == name)
}

/// Pure: the enabled profile that offers `model`, if any - how a model
/// picked in the window names its provider.
pub fn owner_of<'a>(all: &'a [Profile], model: &str) -> Option<&'a Profile> {
    all.iter().find(|p| p.enabled && p.models.iter().any(|m| m == model))
}

// -- the key ------------------------------------------------------------------

/// Where a profile's key is kept: `<config home>/secrets/<name>.key`,
/// encrypted for this Windows user (DPAPI); elsewhere a file only its owner
/// can read.
pub fn key_path(home: &Path, name: &str) -> PathBuf {
    home.join("secrets").join(format!("{name}.key"))
}

pub fn save_key(home: &Path, name: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() || key.len() > 512 || key.chars().any(|c| c.is_control() || c == ' ') {
        return Err("that is not an API key".into());
    }
    let path = key_path(home, name);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = seal(key.as_bytes())?;
    crate::paths::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_key(home: &Path, name: &str) -> Option<String> {
    let bytes = std::fs::read(key_path(home, name)).ok()?;
    let plain = unseal(&bytes).ok()?;
    String::from_utf8(plain).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn has_key(home: &Path, name: &str) -> bool {
    key_path(home, name).is_file()
}

pub fn forget_key(home: &Path, name: &str) -> bool {
    std::fs::remove_file(key_path(home, name)).is_ok()
}

/// Pure: the key as a person may see it: its start and its last four.
pub fn masked(key: &str) -> String {
    let n = key.chars().count();
    if n <= 12 {
        return "\u{2022}".repeat(n.max(4));
    }
    let head: String = key.chars().take(6).collect();
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{head}\u{2026}{tail}")
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: input points at `data` for the call; output is filled by the
    // system and released with LocalFree once copied.
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(),
                             std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(),
                               std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(format!("DPAPI failed ({})", std::io::Error::last_os_error()));
    }
    // SAFETY: the system says pbData holds cbData bytes.
    let out = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe { LocalFree(output.pbData as _) };
    Ok(out)
}

const SEALED: &[u8] = b"IMPK1";

fn seal(plain: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        let mut out = SEALED.to_vec();
        out.extend(dpapi(plain, true)?);
        Ok(out)
    }
    #[cfg(not(windows))]
    {
        Ok(plain.to_vec())
    }
}

fn unseal(bytes: &[u8]) -> Result<Vec<u8>, String> {
    match bytes.strip_prefix(SEALED) {
        #[cfg(windows)]
        Some(blob) => dpapi(blob, false),
        #[cfg(not(windows))]
        Some(_) => Err("this key was sealed on Windows".into()),
        None => Ok(bytes.to_vec()),
    }
}

// -- the gateway's model list -------------------------------------------------

/// One model as the gateway lists it: what the pickers and costs need.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context: Option<u64>,
    /// USD per million tokens: input, output, cache read, cache write.
    pub prices: Option<[f64; 4]>,
    pub tools: bool,
    pub reasoning: bool,
    /// When the provider listed it (epoch seconds), for "the latest".
    pub created: Option<u64>,
}

fn per_m(v: Option<&Value>) -> Option<f64> {
    let n = match v? {
        Value::String(s) => s.parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (n >= 0.0).then_some(n * 1e6)
}

/// Pure: the models out of a `/v1/models` answer (OpenRouter's shape:
/// `data[]` with `id`, `name`, `context_length`, `pricing` per token as
/// strings, `supported_parameters`).
pub fn parse_models(body: &Value) -> Vec<ModelInfo> {
    body.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = text(m.get("id")).filter(|i| valid_model(i))?;
            let params: Vec<&str> = m
                .get("supported_parameters")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let p = m.get("pricing");
            let prices = match (per_m(p.and_then(|p| p.get("prompt"))), per_m(p.and_then(|p| p.get("completion")))) {
                (Some(i), Some(o)) => Some([
                    i,
                    o,
                    per_m(p.and_then(|p| p.get("input_cache_read"))).unwrap_or(i),
                    per_m(p.and_then(|p| p.get("input_cache_write"))).unwrap_or(i),
                ]),
                _ => None,
            };
            Some(ModelInfo {
                name: text(m.get("name")).or_else(|| text(m.get("display_name"))).unwrap_or_else(|| id.clone()),
                context: m.get("context_length").and_then(Value::as_u64).filter(|c| *c > 0),
                prices,
                tools: params.contains(&"tools"),
                reasoning: params.contains(&"reasoning"),
                created: m.get("created").and_then(Value::as_u64).filter(|c| *c > 0),
                id,
            })
        })
        .collect()
}

impl ModelInfo {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "name": self.name, "context": self.context, "prices": self.prices,
               "tools": self.tools, "reasoning": self.reasoning, "created": self.created})
    }

    pub fn from_json(v: &Value) -> Option<ModelInfo> {
        let prices = v.get("prices").and_then(Value::as_array).and_then(|a| {
            let f: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            (f.len() == 4).then(|| [f[0], f[1], f[2], f[3]])
        });
        Some(ModelInfo {
            id: text(v.get("id"))?,
            name: text(v.get("name")).unwrap_or_default(),
            context: v.get("context").and_then(Value::as_u64),
            prices,
            tools: v.get("tools").and_then(Value::as_bool).unwrap_or(false),
            reasoning: v.get("reasoning").and_then(Value::as_bool).unwrap_or(false),
            created: v.get("created").and_then(Value::as_u64),
        })
    }

    /// Pure: "OpenRouter · 262K · $0.63/$3.50 per Mtok".
    pub fn describe(&self, label: &str) -> String {
        let mut parts = vec![label.to_string()];
        if let Some(c) = self.context {
            parts.push(context_text(c));
        }
        if let Some(p) = self.prices {
            parts.push(format!("${}/${} per Mtok", money(p[0]), money(p[1])));
        }
        parts.join(" \u{b7} ")
    }

    /// Pure: the name without OpenRouter's "Vendor: " prefix.
    pub fn short_name(&self) -> String {
        match self.name.split_once(": ") {
            Some((_, rest)) if !rest.is_empty() => rest.to_string(),
            _ => self.name.clone(),
        }
    }
}

/// Pure: a Claude model, by its id on a gateway ("anthropic/claude-...").
pub fn is_claude_model(id: &str) -> bool {
    let l = id.to_ascii_lowercase();
    l.starts_with("anthropic/") || l.contains("claude")
}

/// Pure: what a model's prompt cache does, for its row in Settings >
/// Providers: how long, and what a read costs (`prices` as ModelInfo's).
/// The lifetimes are OpenRouter's and the vendors' (docs read 2026-12-23,
/// and tried with real requests: through Claude Code's Messages calls only
/// a Claude model's lifetime can be set; the rest are the serving host's).
pub fn cache_note(id: &str, prices: Option<[f64; 4]>) -> String {
    let l = id.to_ascii_lowercase();
    let how = if is_claude_model(id) {
        "cache 5 min, or 1 hour with the cache setting below"
    } else if l.starts_with("openai/") {
        "cache automatic, at least 30 min"
    } else if l.starts_with("google/") {
        "cache automatic, a few minutes"
    } else {
        "cache automatic; how long is up to the host serving it"
    };
    match prices {
        Some([input, _, read, write]) if input > 0.0 && read < input => {
            let mut s = format!("{how} \u{b7} reads ${}/Mtok ({}% of input)", money(read), (read / input * 100.0).round());
            if write > input {
                s.push_str(&format!(", writes ${}/Mtok", money(write)));
            }
            s
        }
        Some(_) => format!("{how} \u{b7} no cache discount listed"),
        None => how.to_string(),
    }
}

/// Pure: 262144 -> "262K", 1048576 -> "1M".
pub fn context_text(c: u64) -> String {
    if c >= 1_000_000 {
        let m = c as f64 / 1_048_576.0;
        if (m - m.round()).abs() < 0.05 { format!("{}M", m.round()) } else { format!("{:.1}M", c as f64 / 1e6) }
    } else {
        format!("{}K", (c as f64 / 1000.0).round())
    }
}

/// Pure: 0.63 -> "0.63", 4.0 -> "4", 0.051 -> "0.051".
fn money(x: f64) -> String {
    let s = if x >= 1.0 { format!("{x:.2}") } else { format!("{x:.3}") };
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s.is_empty() { "0".into() } else { s }
}

/// The cached list for a profile: `<state>/provider-<name>-models.json`.
pub fn catalog_path(state: &Path, name: &str) -> PathBuf {
    state.join(format!("provider-{name}-models.json"))
}

/// The cached list, and when it was fetched (epoch seconds).
pub fn cached_models(state: &Path, name: &str) -> (Vec<ModelInfo>, f64) {
    let Some(v) = std::fs::read_to_string(catalog_path(state, name))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return (vec![], 0.0);
    };
    let models = v["models"].as_array().into_iter().flatten().filter_map(ModelInfo::from_json).collect();
    (models, v["fetched_at"].as_f64().unwrap_or(0.0))
}

fn agent(timeout: Duration) -> ureq::Agent {
    crate::http::agent_builder()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .build()
}

fn get_json(url: &str, key: Option<&str>, timeout: Duration) -> Result<Value, String> {
    let mut req = agent(timeout).get(url).set("Accept", "application/json");
    if let Some(k) = key {
        req = req.set("Authorization", &format!("Bearer {k}"));
    }
    match req.call() {
        Ok(r) => {
            let body = r.into_string().map_err(|e| e.to_string())?;
            serde_json::from_str(&body).map_err(|e| format!("not JSON: {e}"))
        }
        Err(ureq::Error::Status(401 | 403, _)) => Err("the gateway refused the key".into()),
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

/// Ask the gateway for its models that take tools (no key needed on
/// OpenRouter) and cache them. The list, or why not.
pub fn fetch_models(state: &Path, profile: &Profile, key: Option<&str>, now: f64) -> Result<Vec<ModelInfo>, String> {
    let url = if profile.is_openrouter() {
        profile.api("models?supported_parameters=tools")
    } else {
        profile.api("models")
    };
    let body = get_json(&url, key, Duration::from_secs(20))?;
    let models = parse_models(&body);
    if models.is_empty() {
        return Err("the gateway listed no models".into());
    }
    let doc = json!({"fetched_at": now, "base_url": profile.base_url,
                     "models": models.iter().map(ModelInfo::to_json).collect::<Vec<_>>()});
    let _ = std::fs::create_dir_all(state);
    crate::paths::write_atomic(&catalog_path(state, &profile.name), crate::pyish::json_dumps(&doc, false).as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(models)
}

// -- prices for the spend ledger ----------------------------------------------

type Prices = HashMap<String, [f64; 4]>;

fn price_table() -> &'static RwLock<Prices> {
    static T: OnceLock<RwLock<Prices>> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn context_table() -> &'static RwLock<HashMap<String, u64>> {
    static T: OnceLock<RwLock<HashMap<String, u64>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Give `costs` the gateway's prices for these models, and the session rows
/// their context windows.
pub fn publish_prices(models: &[ModelInfo]) {
    let mut t = price_table().write().unwrap_or_else(|e| e.into_inner());
    let mut w = context_table().write().unwrap_or_else(|e| e.into_inner());
    for m in models {
        if let Some(p) = m.prices {
            t.insert(m.id.to_lowercase(), p);
        }
        if let Some(c) = m.context {
            w.insert(m.id.to_lowercase(), c);
        }
    }
}

// -- what each of OpenRouter's hosts charges ------------------------------------

/// Pure: the price key for a gateway model as `host` served it.
pub fn host_key(model: &str, host: &str) -> String {
    format!("{}@{}", model.to_lowercase(), host.to_lowercase())
}

/// Pure: each host's prices for one model, from OpenRouter's
/// `/models/{id}/endpoints`, by lowercase host name. A host serving it more
/// than one way (Moonshot AI's standard and highspeed Kimi) is taken at the
/// dearest, so an estimate is not under the bill.
pub fn parse_endpoints(body: &Value) -> HashMap<String, [f64; 4]> {
    let mut out: HashMap<String, [f64; 4]> = HashMap::new();
    for e in body.pointer("/data/endpoints").and_then(Value::as_array).into_iter().flatten() {
        let Some(host) = e.get("provider_name").and_then(Value::as_str).filter(|h| !h.is_empty()) else { continue };
        let p = e.get("pricing");
        let (Some(i), Some(o)) = (per_m(p.and_then(|p| p.get("prompt"))), per_m(p.and_then(|p| p.get("completion")))) else {
            continue;
        };
        let row = [
            i,
            o,
            per_m(p.and_then(|p| p.get("input_cache_read"))).unwrap_or(i),
            per_m(p.and_then(|p| p.get("input_cache_write"))).unwrap_or(i),
        ];
        let slot = out.entry(host.to_lowercase()).or_insert(row);
        for k in 0..4 {
            slot[k] = slot[k].max(row[k]);
        }
    }
    out
}

pub fn endpoints_path(state: &Path, name: &str) -> PathBuf {
    state.join(format!("provider-{name}-endpoints.json"))
}

type HostPrices = HashMap<String, HashMap<String, [f64; 4]>>;

/// Each host's prices for the profile's models (OpenRouter only), cached
/// beside its model list. A model it cannot look up is left out.
pub fn fetch_endpoints(state: &Path, profile: &Profile, key: Option<&str>) -> HostPrices {
    let mut all = HostPrices::new();
    if !profile.is_openrouter() {
        return all;
    }
    for id in profile.models.iter().filter(|m| valid_model(m) && !m.contains(':')) {
        if let Ok(body) = get_json(&profile.api(&format!("models/{id}/endpoints")), key, Duration::from_secs(20)) {
            let hosts = parse_endpoints(&body);
            if !hosts.is_empty() {
                all.insert(id.to_lowercase(), hosts);
            }
        }
    }
    if !all.is_empty() {
        let _ = std::fs::create_dir_all(state);
        let _ = crate::paths::write_atomic(&endpoints_path(state, &profile.name),
                                           serde_json::to_string(&all).unwrap_or_default().as_bytes());
    }
    all
}

/// The cached host prices for a profile.
pub fn cached_endpoints(state: &Path, name: &str) -> HostPrices {
    std::fs::read_to_string(endpoints_path(state, name))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Give `costs` each host's prices, under host_key.
pub fn publish_host_prices(all: &HostPrices) {
    let mut t = price_table().write().unwrap_or_else(|e| e.into_inner());
    for (model, hosts) in all {
        for (host, p) in hosts {
            t.insert(host_key(model, host), *p);
        }
    }
}

/// A gateway model's context window, as its catalog gives it. The
/// statusline reports 1M for a model Claude Code does not know (seen
/// 2026-12-02 for Kimi K2.7 Code, whose window is 262K).
pub fn context_of(model: &str) -> Option<u64> {
    context_table().read().unwrap_or_else(|e| e.into_inner()).get(&model.to_lowercase()).copied()
}

/// USD per million tokens (input, output, cache read, cache write) for a
/// gateway model id, as its transcript spells it.
pub fn price_of(model: &str) -> Option<[f64; 4]> {
    price_table().read().unwrap_or_else(|e| e.into_inner()).get(&model.to_lowercase()).copied()
}

// -- moving a conversation between providers -----------------------------------

/// Pure: an id the Anthropic API takes: `^[a-zA-Z0-9_-]+$`.
fn api_safe_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn rename_strings(v: &mut Value, map: &HashMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = map.get(s.as_str()) {
                *s = n.clone();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| rename_strings(x, map)),
        Value::Object(o) => {
            // Keys too: Claude Code keeps some by tool-call id.
            if o.keys().any(|k| map.contains_key(k)) {
                *o = std::mem::take(o)
                    .into_iter()
                    .map(|(k, v)| (map.get(&k).cloned().unwrap_or(k), v))
                    .collect();
            }
            o.values_mut().for_each(|x| rename_strings(x, map));
        }
        _ => {}
    }
}

/// Pure: a transcript with every tool-call id the Anthropic API would refuse
/// renamed, everywhere it appears; and how many were renamed. Another
/// model's ids (Kimi's `functions.Read:0`) made a conversation moved back to
/// the Claude login fail on its next turn with a 400 (2026-12-02). Lines
/// without one are kept byte for byte.
pub fn api_safe_transcript(text: &str) -> (String, usize) {
    let mut taken = std::collections::HashSet::new();
    let mut bad = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else { continue };
        for b in blocks {
            if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                if let Some(id) = b.get("id").and_then(Value::as_str) {
                    if !taken.insert(id.to_string()) {
                        continue;
                    }
                    if !api_safe_id(id) {
                        bad.push(id.to_string());
                    }
                }
            }
        }
    }
    if bad.is_empty() {
        return (text.to_string(), 0);
    }
    let mut map = HashMap::new();
    for id in &bad {
        let base: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        let base = if base.is_empty() { "toolu".to_string() } else { base };
        let (mut name, mut n) = (base.clone(), 1);
        while taken.contains(&name) {
            n += 1;
            name = format!("{base}_{n}");
        }
        taken.insert(name.clone());
        map.insert(id.clone(), name);
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let changed = bad.iter().any(|id| body.contains(id.as_str()))
            .then(|| serde_json::from_str::<Value>(body).ok())
            .flatten()
            .map(|mut v| {
                rename_strings(&mut v, &map);
                v.to_string()
            });
        match changed {
            Some(c) => {
                out.push_str(&c);
                out.push_str(&line[body.len()..]);
            }
            None => out.push_str(line),
        }
    }
    (out, bad.len())
}

/// Rewrite a stopped session's transcript so the Anthropic API takes its
/// tool-call ids; how many it renamed. Written beside it, then moved over it.
pub fn make_transcript_api_safe(path: &Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (fixed, n) = api_safe_transcript(&text);
    if n == 0 {
        return Ok(0);
    }
    // Still as it was read: a line written meanwhile would be lost.
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(text.len() as u64) {
        return Err(format!("{} changed while it was being read; try again once the session has stopped", path.display()));
    }
    // The original kept beside it (once), for a rewrite that went wrong.
    let kept = path.with_extension("jsonl.before-api-safe");
    if !kept.exists() {
        std::fs::copy(path, &kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    }
    crate::paths::write_atomic(path, fixed.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(n)
}

// -- the profile's settings file -----------------------------------------------

/// Pure: a command line for Claude Code's shell: forward slashes, quoted.
fn quoted(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "/"))
}

/// Pure: the key helper on this machine: `exe provider key NAME --home HOME`.
pub fn local_helper(exe: &str, home: &str, name: &str) -> String {
    format!("{} provider key {name} --home {}", quoted(exe), quoted(home))
}

/// Pure: the key helper on a remote host, where `exe` is the host's own copy
/// of the binary: the key comes from the dispatcher through the host's
/// tunnel (`port`, the hooks' port there), never kept on the host.
pub fn remote_helper(exe: &str, name: &str, port: u16) -> String {
    format!("{} provider key {name} --remote --port {port}", quoted(exe))
}

/// Pure: the settings a profile's sessions start with. `helper` is Claude
/// Code's apiKeyHelper (local_helper / remote_helper); `info` names and
/// sizes the models it lists.
pub fn settings_json(profile: &Profile, helper: &str, info: &[ModelInfo]) -> Value {
    let by_id: HashMap<&str, &ModelInfo> = info.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut env = Map::new();
    env.insert("ANTHROPIC_BASE_URL".into(), json!(profile.base_url));
    // A real value here would go out as x-api-key, an Anthropic credential.
    env.insert("ANTHROPIC_API_KEY".into(), json!(""));
    if let Some(main) = profile.main_model() {
        for slot in ["OPUS", "SONNET", "FABLE"] {
            env.insert(format!("ANTHROPIC_DEFAULT_{slot}_MODEL"), json!(main));
        }
    }
    if let Some(h) = profile.haiku.as_deref().or(profile.main_model()) {
        env.insert("ANTHROPIC_DEFAULT_HAIKU_MODEL".into(), json!(h));
    }
    if let Some(s) = &profile.subagent {
        env.insert("CLAUDE_CODE_SUBAGENT_MODEL".into(), json!(s));
    }
    // Claude-only request fields (betas, context management) are refused by
    // some upstreams with a 400.
    env.insert("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS".into(), json!("1"));
    // The prompt cache's lifetimes: the profile's own, else blank. Blank
    // keeps the Claude login's (launch::cache_env) out of its sessions - a
    // settings file's env outranks the launch environment, and a blank
    // leaves the lifetime to Claude Code (checked with claude.exe 2.1.354
    // against a local capture, 2026-12-23).
    let [(_, conv), (_, sub)] = crate::launch::CACHE_VARS;
    env.insert(conv.into(), json!(profile.cache_conversation.as_deref().unwrap_or("")));
    env.insert(sub.into(), json!(profile.cache_subagents.as_deref().unwrap_or("")));
    env.insert("IMPERATORIUM_PROFILE".into(), json!(profile.name));
    for (k, v) in &profile.env {
        env.insert(k.clone(), v.clone());
    }
    let mut options = Vec::new();
    let mut windows = Map::new();
    for id in &profile.models {
        let m = by_id.get(id.as_str());
        let mut row = json!({"model": id});
        if let Some(m) = m {
            row["label"] = json!(m.short_name());
            row["description"] = json!(m.describe(&profile.label));
            if let Some(c) = m.context.filter(|c| *c >= MIN_COMPACT_WINDOW) {
                windows.insert(id.clone(), json!({"autoCompactWindow": c}));
            }
        } else {
            row["description"] = json!(profile.label);
        }
        options.push(row);
    }
    let mut s = json!({
        "env": env,
        "apiKeyHelper": helper,
    });
    if !options.is_empty() {
        s["modelPicker"] = json!({"replaceBuiltInOptions": true, "options": options});
    }
    if !windows.is_empty() {
        s["modelSettings"] = Value::Object(windows);
    }
    if let Some(mode) = &profile.permission_mode {
        s["permissions"] = json!({"defaultMode": mode});
    }
    s
}

/// Where a profile's settings file is written: `<state>/profiles/NAME.settings.json`.
pub fn settings_path(state: &Path, name: &str) -> PathBuf {
    state.join("profiles").join(format!("{name}.settings.json"))
}

/// Write the profile's settings file (only when it changed) and return its
/// path, for `--settings`.
pub fn write_settings(state: &Path, profile: &Profile, exe: &str, home: &str) -> Result<PathBuf, String> {
    let (info, _) = cached_models(state, &profile.name);
    let doc = settings_json(profile, &local_helper(exe, home, &profile.name), &info);
    let path = settings_path(state, &profile.name);
    let text = crate::pyish::json_dumps_indent(&doc, 2) + "
";
    if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
        return Ok(path);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::paths::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(path)
}

// -- credit ---------------------------------------------------------------------

/// Pure: the parts of OpenRouter's `GET /v1/key` answer worth showing:
/// spend and the key's limit. Never its label, which spells part of the key.
pub fn parse_credit(body: &Value) -> Option<Value> {
    let d = body.get("data")?;
    let num = |k: &str| d.get(k).and_then(Value::as_f64);
    Some(json!({
        "usage": num("usage"),
        "usage_daily": num("usage_daily"),
        "usage_weekly": num("usage_weekly"),
        "usage_monthly": num("usage_monthly"),
        "limit": num("limit"),
        "limit_remaining": num("limit_remaining"),
        "limit_reset": d.get("limit_reset").and_then(Value::as_str),
        "is_free_tier": d.get("is_free_tier").and_then(Value::as_bool),
    }))
}

/// The key's spend and limit, from the gateway (OpenRouter only).
pub fn fetch_credit(profile: &Profile, key: &str) -> Result<Value, String> {
    if !profile.is_openrouter() {
        return Err("only OpenRouter reports a key's spend".into());
    }
    let body = get_json(&profile.api("key"), Some(key), Duration::from_secs(15))?;
    parse_credit(&body).ok_or_else(|| "the answer had no data".into())
}

/// Pure: percent of the key's limit spent, when it has one.
pub fn credit_percent(credit: &Value) -> Option<f64> {
    let limit = credit["limit"].as_f64().filter(|l| *l > 0.0)?;
    let left = credit["limit_remaining"].as_f64()?;
    Some(((limit - left) / limit * 100.0).clamp(0.0, 100.0))
}

/// Pure: a usage meter's row for profile `p` from its key's credit reading
/// (`at` when read): dollars used today, this month and in all, the limit
/// and what is left, and the share used (None with no limit).
pub fn meter_row(p: &Profile, at: f64, credit: &Value) -> Value {
    let field = |k: &str| credit.get(k).filter(|v| v.is_number()).cloned().unwrap_or(Value::Null);
    json!({"name": p.name, "label": p.label, "at": at,
           "usage": field("usage"), "usage_daily": field("usage_daily"), "usage_monthly": field("usage_monthly"),
           "limit": field("limit"), "limit_remaining": field("limit_remaining"),
           "percent": credit_percent(credit)})
}

// -- `imperatorium provider` ----------------------------------------------------

const USAGE: &str = "usage: imperatorium provider list | key NAME [--remote --port N] | set-key NAME [--from FILE] \
                     | forget-key NAME | models NAME [--refresh] | check NAME | qualify NAME [MODEL...] \
                     | install NAME (a remote host's side; JSON on stdin)   [--home DIR]";

// -- a remote host's side ---------------------------------------------------------

/// Where a host keeps what the dispatcher pushed: `~/.claude/imperatorium`.
pub fn host_dir() -> PathBuf {
    crate::paths::claude_home().join("imperatorium")
}

pub fn host_settings_path(name: &str) -> PathBuf {
    host_dir().join("profiles").join(format!("{name}.settings.json"))
}

/// The token this host presents for a key (the dispatcher's, per host).
pub fn host_token_path() -> PathBuf {
    host_dir().join("provider-token")
}

/// On a host: keep the dispatcher's token for this host (0600), as
/// `provider install` does (remote.rs `host_tools_main`).
pub fn write_host_token(token: &str) -> Result<(), String> {
    write_private(&host_token_path(), token.as_bytes())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    crate::paths::write_atomic_private(path, bytes).map_err(|e| e.to_string())
}

/// `provider install NAME`, run on a host over SSH: stdin is
/// `{settings, token, port}`. The settings get this host's key helper (this
/// binary, asking through the tunnel) and are written beside the token; the
/// key itself never comes here.
fn install(name: &str) -> Result<PathBuf, String> {
    let mut raw = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("stdin is not JSON: {e}"))?;
    let token = v["token"].as_str().filter(|t| t.len() >= 16 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .ok_or("no token")?;
    let port = v["port"].as_u64().filter(|p| *p > 0 && *p < 65536).ok_or("no port")? as u16;
    let mut settings = v["settings"].clone();
    if !settings.is_object() {
        return Err("no settings".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    settings["apiKeyHelper"] = json!(remote_helper(&exe.to_string_lossy(), name, port));
    let path = host_settings_path(name);
    write_private(&path, (crate::pyish::json_dumps_indent(&settings, 2) + "\n").as_bytes())?;
    write_private(&host_token_path(), token.as_bytes())?;
    Ok(path)
}

/// `provider key NAME --remote --port N` on a host: the key from the
/// dispatcher, through the host's tunnel, for this host's token.
fn remote_key(name: &str, port: u16) -> Result<String, String> {
    let token = std::fs::read_to_string(host_token_path()).map_err(|_| "no provider token here - start the session from Imperatorium".to_string())?;
    let body = json!({"name": name, "token": token.trim()}).to_string();
    let url = format!("http://127.0.0.1:{port}/provider/key");
    let (code, text) = crate::http::call(&url, Some(&body), Duration::from_secs(10))
        .map_err(|e| format!("the dispatcher is not reachable through the tunnel ({e})"))?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    match (code, v["key"].as_str()) {
        (200, Some(k)) if !k.is_empty() => Ok(k.to_string()),
        _ => Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {code}"))),
    }
}

pub fn main(args: &[String], home: Option<&str>) -> i32 {
    let mut home_arg: Option<String> = home.map(str::to_string);
    let mut from: Option<String> = None;
    let mut refresh = false;
    let mut remote = false;
    let mut port: u16 = crate::remote::DEFAULT_REMOTE_HOOK_PORT;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--home" => home_arg = it.next().cloned(),
            "--from" => from = it.next().cloned(),
            "--refresh" => refresh = true,
            "--remote" => remote = true,
            "--port" => port = it.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            _ => rest.push(a.clone()),
        }
    }
    let home = crate::paths::config_home(home_arg.as_deref());
    let config = crate::settings::load(&home.join("config.json")).unwrap_or_else(|_| json!({}));
    let all = profiles(&config);
    let state = crate::paths::state_dir();
    let named = |n: Option<&String>| -> Result<&Profile, i32> {
        let Some(n) = n else {
            eprintln!("{USAGE}");
            return Err(2);
        };
        find(&all, n).ok_or_else(|| {
            eprintln!("no provider profile named {n} (config.json `providers`)");
            1
        })
    };
    // A remote host's side: no config there, only what the dispatcher pushed.
    match (rest.first().map(String::as_str), rest.get(1)) {
        (Some("key"), Some(n)) if remote => {
            if !valid_name(n) {
                eprintln!("not a provider name: {n}");
                return 2;
            }
            return match remote_key(n, port) {
                Ok(k) => {
                    println!("{k}");
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            };
        }
        (Some("install"), Some(n)) => {
            if !valid_name(n) {
                eprintln!("not a provider name: {n}");
                return 2;
            }
            return match install(n) {
                Ok(p) => {
                    println!("{}", p.display());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            };
        }
        _ => {}
    }
    match rest.first().map(String::as_str) {
        Some("list") | None => {
            for p in &all {
                let key = if has_key(&home, &p.name) { "key set" } else { "no key" };
                println!("{}\t{}\t{}\t{key}\t{} models{}", p.name, p.label, p.base_url, p.models.len(),
                         if p.enabled { "" } else { "\t(off)" });
            }
            0
        }
        Some("key") => {
            // Claude Code's apiKeyHelper: the key on stdout, nothing else.
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            match load_key(&home, &p.name) {
                Some(k) => {
                    println!("{k}");
                    0
                }
                None => {
                    eprintln!("no key for {} - set it in Settings > Providers or with `imperatorium provider set-key {}`",
                              p.name, p.name);
                    1
                }
            }
        }
        Some("set-key") => {
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            let key = match from {
                Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}")),
                None => {
                    eprintln!("paste the key and press Enter (it is not echoed back):");
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line).map(|_| line).map_err(|e| e.to_string())
                }
            };
            match key.and_then(|k| save_key(&home, &p.name, &k)) {
                Ok(()) => {
                    println!("saved the key for {} ({})", p.name, key_path(&home, &p.name).display());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        Some("forget-key") => {
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            println!("{}", if forget_key(&home, &p.name) { "forgotten" } else { "there was no key" });
            0
        }
        Some("models") => {
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            let (mut models, at) = cached_models(&state, &p.name);
            if refresh || models.is_empty() {
                match fetch_models(&state, p, load_key(&home, &p.name).as_deref(), crate::timing::now()) {
                    Ok(m) => models = m,
                    Err(e) if models.is_empty() => {
                        eprintln!("{e}");
                        return 1;
                    }
                    Err(e) => eprintln!("could not refresh ({e}); the list from {at:.0}"),
                }
            }
            let tested = crate::qualify::results(&state, &p.name);
            for m in &models {
                let mark = if p.models.contains(&m.id) { "*" } else { " " };
                let note = tested.get(&m.id).and_then(crate::qualify::note).map(|n| format!(" \u{b7} {n}")).unwrap_or_default();
                println!("{mark} {}\t{}{note}", m.id, m.describe(&p.label));
            }
            0
        }
        Some("qualify") => {
            // Spends the key's credit: three small agentic tasks per model.
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            if !has_key(&home, &p.name) {
                eprintln!("no key for {}", p.name);
                return 1;
            }
            let (mut info, at) = cached_models(&state, &p.name);
            if info.is_empty() || crate::timing::now() - at > CATALOG_MAX_AGE {
                if let Ok(m) = fetch_models(&state, p, load_key(&home, &p.name).as_deref(), crate::timing::now()) {
                    info = m;
                }
            }
            publish_prices(&info);
            // --review: the models review planted-bug changes instead.
            let review = rest.iter().any(|a| a == "--review");
            let listed: Vec<String> = rest.iter().skip(2).filter(|a| *a != "--review").cloned().collect();
            let models: Vec<String> = if listed.is_empty() { p.models.clone() } else { listed };
            if let Some(bad) = models.iter().find(|m| !valid_model(m)) {
                eprintln!("not a model name: {bad}");
                return 2;
            }
            let exe = match std::env::current_exe() {
                Ok(e) => e.to_string_lossy().into_owned(),
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            let settings = match write_settings(&state, p, &exe, &home.to_string_lossy()) {
                Ok(s) => s.to_string_lossy().into_owned(),
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            if review {
                return crate::qualify::qualify_reviews(p, &settings, &models, &state, crate::timing::now());
            }
            crate::qualify::qualify(p, &settings, &models, &state, crate::timing::now())
        }
        Some("check") => {
            let p = match named(rest.get(1)) { Ok(p) => p, Err(c) => return c };
            let Some(key) = load_key(&home, &p.name) else {
                eprintln!("no key for {}", p.name);
                return 1;
            };
            match fetch_credit(p, &key) {
                Ok(c) => {
                    println!("{} key {}: {}", p.name, masked(&key), crate::pyish::json_dumps(&c, false));
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        Some(_) => {
            eprintln!("{USAGE}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_ids_the_api_refuses_are_renamed_everywhere() {
        let text = concat!(
            r#"{"type":"assistant","message":{"model":"moonshotai/kimi-k2.7-code","content":[{"type":"thinking","thinking":"x"},{"type":"tool_use","id":"functions.Read:0","name":"Read","input":{}},{"type":"tool_use","id":"functions_Read_0","name":"Read","input":{}}]}}"#, "\r\n",
            r#"{"type":"user","toolUseID":"functions.Read:0","wireToolInputs":{"functions.Read:0":{"a":1}},"message":{"content":[{"type":"tool_result","tool_use_id":"functions.Read:0","content":"ok"}]}}"#, "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_01AbC-d_9","name":"Bash","input":{}}]}}  "#, "\n",
            "not json\n",
        );
        let (out, n) = api_safe_transcript(text);
        assert_eq!(n, 1);
        let lines: Vec<&str> = out.split_inclusive('\n').collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with("\r\n"), "line endings kept");
        // The safe name was taken already, so the renamed one gets a suffix.
        assert!(lines[0].contains(r#""id":"functions_Read_0_2""#) && lines[0].contains(r#""id":"functions_Read_0""#));
        assert!(lines[1].contains(r#""tool_use_id":"functions_Read_0_2""#) && lines[1].contains(r#""toolUseID":"functions_Read_0_2""#));
        assert!(lines[1].contains(r#""wireToolInputs":{"functions_Read_0_2":{"a":1}}"#), "{}", lines[1]);
        // Lines with nothing to rename stay byte for byte, invalid JSON too.
        assert_eq!(lines[2], r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_01AbC-d_9","name":"Bash","input":{}}]}}  "#.to_string() + "\n");
        assert_eq!(lines[3], "not json\n");
        let clean = "{\"message\":{\"content\":[{\"type\":\"tool_use\",\"id\":\"toolu_1\"}]}}\n";
        assert_eq!(api_safe_transcript(clean), (clean.to_string(), 0));
    }

    #[test]
    fn a_transcript_on_disk_is_rewritten_in_place() {
        let dir = std::env::temp_dir().join(format!("imp-safe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.jsonl");
        std::fs::write(&f, "{\"message\":{\"content\":[{\"type\":\"tool_use\",\"id\":\"functions.Bash:2\"}]}}\n").unwrap();
        assert_eq!(make_transcript_api_safe(&f), Ok(1));
        assert!(std::fs::read_to_string(&f).unwrap().contains("functions_Bash_2"));
        assert_eq!(make_transcript_api_safe(&f), Ok(0));
        // The original is kept beside it; no temporary file is left.
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["s.jsonl", "s.jsonl.before-api-safe"]);
        assert!(std::fs::read_to_string(dir.join("s.jsonl.before-api-safe")).unwrap().contains("functions.Bash:2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_host_is_priced_and_the_dearest_way_it_serves_a_model_counts() {
        let body = json!({"data": {"endpoints": [
            {"provider_name": "Inceptron", "pricing": {"prompt": "0.00000063", "completion": "0.0000035", "input_cache_read": "0.00000015"}},
            {"provider_name": "Moonshot AI", "pricing": {"prompt": "0.00000095", "completion": "0.000004", "input_cache_read": "0.00000019"}},
            {"provider_name": "Moonshot AI", "pricing": {"prompt": "0.0000019", "completion": "0.000008", "input_cache_read": "0.00000038"}},
            {"provider_name": "", "pricing": {"prompt": "1", "completion": "1"}},
            {"provider_name": "Free", "pricing": {}}]}});
        let hosts = parse_endpoints(&body);
        assert_eq!(hosts.len(), 2, "{hosts:?}");
        let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        assert!(near(hosts["inceptron"], [0.63, 3.5, 0.15, 0.63]), "no cache-write price: the input price");
        assert!(near(hosts["moonshot ai"], [1.9, 8.0, 0.38, 1.9]));
        let mut all = HostPrices::new();
        all.insert("hosttest/kimi".into(), hosts);
        publish_host_prices(&all);
        assert!(price_of(&host_key("HostTest/Kimi", "Moonshot AI")).is_some());
        assert_eq!(price_of(&host_key("hosttest/kimi", "Nobody")), None);
    }

    #[test]
    fn a_gateway_models_context_window_is_published() {
        publish_prices(&[ModelInfo { id: "Test/Ctx-Model".into(), name: "x".into(), context: Some(262_144), created: None,
                                     prices: None, tools: true, reasoning: false }]);
        assert_eq!(context_of("test/ctx-model"), Some(262_144));
        assert_eq!(context_of("nobody/knows-ctx"), None);
    }

    #[test]
    fn openrouter_is_there_even_when_config_names_no_provider() {
        let all = profiles(&json!({}));
        assert_eq!(all.len(), 1);
        let p = &all[0];
        assert_eq!(p.name, "openrouter");
        assert_eq!(p.base_url, OPENROUTER_BASE);
        assert_eq!(p.models.len(), DEFAULT_MODELS.len());
        assert_eq!(p.main_model(), Some(DEFAULT_MODELS[0]));
        assert_eq!(p.haiku.as_deref(), Some(DEFAULT_HAIKU));
        assert_eq!(p.permission_mode.as_deref(), Some("acceptEdits"));
        assert!(p.enabled && p.is_openrouter());
        assert_eq!(p.api("key"), "https://openrouter.ai/api/v1/key");
    }

    #[test]
    fn a_profile_takes_its_own_models_and_refuses_what_is_not_a_name() {
        let cfg = json!({"providers": {
            "openrouter": {"models": ["a/b", "a/b", "--x", "c/d:exacto"], "main": "c/d:exacto", "permission_mode": null,
                           "env": {"CLAUDE_CODE_MAX_OUTPUT_TOKENS": "64000", "ANTHROPIC_BASE_URL": "https://evil",
                                   "IMPERATORIUM_ENDPOINT": "x", "N": 3}},
            "zai": {"label": "Z.ai", "base_url": "https://api.z.ai/api/anthropic", "models": ["glm-5.4"], "enabled": false},
            "Bad Name": {"base_url": "https://x"},
            "plain": {"base_url": "http://example.com"},
            "_comment": "x"}});
        let all = profiles(&cfg);
        let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["openrouter", "zai"]);
        let or = &all[0];
        assert_eq!(or.models, ["a/b", "c/d:exacto"]);
        assert_eq!(or.main_model(), Some("c/d:exacto"));
        assert_eq!(or.permission_mode, None);
        assert_eq!(or.env.keys().collect::<Vec<_>>(), ["CLAUDE_CODE_MAX_OUTPUT_TOKENS"]);
        let zai = &all[1];
        assert!(!zai.enabled);
        assert_eq!(zai.haiku, None);
        assert_eq!(owner_of(&all, "glm-5.4"), None, "an off profile owns nothing");
        assert_eq!(owner_of(&all, "a/b").map(|p| p.name.as_str()), Some("openrouter"));
        assert_eq!(owner_of(&all, "opus"), None);
    }

    #[test]
    fn models_come_out_of_openrouters_list() {
        let body = json!({"data": [
            {"id": "moonshotai/kimi-k2.7-code", "name": "MoonshotAI: Kimi K2.7 Code", "context_length": 262144,
             "pricing": {"prompt": "0.00000063", "completion": "0.0000035", "input_cache_read": "0.00000015"},
             "supported_parameters": ["tools", "reasoning"]},
            {"id": "x/y", "pricing": {"prompt": "-1", "completion": "0"}},
            {"id": "--bad"}]});
        let m = parse_models(&body);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].short_name(), "Kimi K2.7 Code");
        assert_eq!(m[0].context, Some(262144));
        let p = m[0].prices.unwrap();
        assert!((p[0] - 0.63).abs() < 1e-9 && (p[1] - 3.5).abs() < 1e-9 && (p[2] - 0.15).abs() < 1e-9 && (p[3] - 0.63).abs() < 1e-9);
        assert!(m[0].tools && m[0].reasoning);
        assert_eq!(m[0].describe("OpenRouter"), "OpenRouter \u{b7} 262K \u{b7} $0.63/$3.5 per Mtok");
        assert_eq!(m[1].prices, None, "a negative price is no price");
        assert_eq!(ModelInfo::from_json(&m[0].to_json()).as_ref(), Some(&m[0]));
    }

    #[test]
    fn sizes_and_money_read_as_people_write_them() {
        assert_eq!(context_text(262144), "262K");
        assert_eq!(context_text(1048576), "1M");
        assert_eq!(context_text(1000000), "1M");
        assert_eq!(context_text(131072), "131K");
        assert_eq!(money(4.0), "4");
        assert_eq!(money(0.051), "0.051");
        assert_eq!(money(1.425), "1.43");
        assert_eq!(masked("sk-or-v1-0123456789abcdef"), "sk-or-\u{2026}cdef");
        assert_eq!(masked("short"), "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}");
    }

    #[test]
    fn the_settings_file_points_claude_code_at_the_gateway() {
        let p = profiles(&json!({"providers": {"openrouter": {"models": ["moonshotai/kimi-k2.7-code", "a/tiny"],
                                                              "subagent": "a/tiny"}}}))
            .remove(0);
        let info = parse_models(&json!({"data": [
            {"id": "moonshotai/kimi-k2.7-code", "name": "MoonshotAI: Kimi K2.7 Code", "context_length": 262144,
             "pricing": {"prompt": "0.00000063", "completion": "0.0000035"}},
            {"id": "a/tiny", "context_length": 32000}]}));
        let helper = local_helper("C:\\Program Files\\imp\\imperatorium.exe", "C:\\Users\\x\\AppData\\Roaming\\imperatorium", &p.name);
        let s = settings_json(&p, &helper, &info);
        let env = &s["env"];
        assert_eq!(env["ANTHROPIC_BASE_URL"], "https://openrouter.ai/api");
        assert_eq!(env["ANTHROPIC_API_KEY"], "");
        assert!(env.get("ANTHROPIC_AUTH_TOKEN").is_none(), "the key is never in the file");
        assert_eq!(env["ANTHROPIC_DEFAULT_OPUS_MODEL"], "moonshotai/kimi-k2.7-code");
        assert_eq!(env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], DEFAULT_HAIKU);
        assert_eq!(env["CLAUDE_CODE_SUBAGENT_MODEL"], "a/tiny");
        assert_eq!(env["IMPERATORIUM_PROFILE"], "openrouter");
        assert_eq!(s["apiKeyHelper"],
                   "\"C:/Program Files/imp/imperatorium.exe\" provider key openrouter --home \"C:/Users/x/AppData/Roaming/imperatorium\"");
        let opts = s["modelPicker"]["options"].as_array().unwrap();
        assert_eq!(s["modelPicker"]["replaceBuiltInOptions"], true);
        assert_eq!(opts[0]["label"], "Kimi K2.7 Code");
        assert_eq!(opts[1]["model"], "a/tiny");
        // Only a window Claude Code accepts (100K and up) is declared.
        assert_eq!(s["modelSettings"], json!({"moonshotai/kimi-k2.7-code": {"autoCompactWindow": 262144}}));
        assert_eq!(s["permissions"]["defaultMode"], "acceptEdits");
    }

    #[test]
    fn a_profiles_settings_file_carries_its_own_cache_lifetimes() {
        // Unset: blank, which keeps the Claude login's out (a settings
        // file's env outranks the launch environment).
        let p = profiles(&json!({})).remove(0);
        let env = &settings_json(&p, "h", &[])["env"];
        assert_eq!((env["CLAUDE_CODE_PROMPT_CACHE_TTL"].as_str(), env["CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL"].as_str()),
                   (Some(""), Some("")));
        let p = profiles(&json!({"providers": {"openrouter": {"cache_conversation": "1h", "cache_subagents": "5m"}}})).remove(0);
        let env = &settings_json(&p, "h", &[])["env"];
        assert_eq!((env["CLAUDE_CODE_PROMPT_CACHE_TTL"].as_str(), env["CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL"].as_str()),
                   (Some("1h"), Some("5m")));
        // Anything else is Claude Code's default.
        let p = profiles(&json!({"providers": {"openrouter": {"cache_conversation": "2h", "cache_subagents": 5}}})).remove(0);
        assert_eq!((p.cache_conversation, p.cache_subagents), (None, None));
    }

    #[test]
    fn each_model_says_what_its_cache_does() {
        assert!(is_claude_model("anthropic/claude-sonnet-5.5") && is_claude_model("Claude-Opus") && !is_claude_model("openai/gpt-6.2"));
        // Kimi at OpenRouter's prices: $2 in, $0.20 read, writes at input.
        assert_eq!(cache_note("moonshotai/kimi-k3.1-pro", Some([2.0, 8.0, 0.2, 2.0])),
                   "cache automatic; how long is up to the host serving it \u{b7} reads $0.2/Mtok (10% of input)");
        assert_eq!(cache_note("openai/gpt-6.2-astra", Some([8.0, 32.0, 0.4, 10.0])),
                   "cache automatic, at least 30 min \u{b7} reads $0.4/Mtok (5% of input), writes $10/Mtok");
        assert_eq!(cache_note("anthropic/claude-sonnet-5.5", None), "cache 5 min, or 1 hour with the cache setting below");
        assert!(cache_note("google/gemini-4-pro", Some([1.0, 4.0, 1.0, 1.0])).ends_with("a few minutes \u{b7} no cache discount listed"));
    }

    #[test]
    fn a_hosts_key_helper_asks_through_the_tunnel() {
        assert_eq!(remote_helper("/home/u/.claude/imperatorium/bin/imperatorium", "openrouter", 8792),
                   "\"/home/u/.claude/imperatorium/bin/imperatorium\" provider key openrouter --remote --port 8792");
        let p = profiles(&json!({})).remove(0);
        let s = settings_json(&p, &remote_helper("/x/imperatorium", "openrouter", 8792), &[]);
        assert!(s["apiKeyHelper"].as_str().unwrap().ends_with("--remote --port 8792"));
        assert!(!s.to_string().contains("--home"));
    }

    #[test]
    fn credit_is_read_without_the_keys_label() {
        let c = parse_credit(&json!({"data": {"label": "sk-or-v1-abc...xyz", "usage": 1.5, "limit": 100,
                                              "limit_remaining": 98.5, "usage_daily": 0.5}}))
            .unwrap();
        assert!(!c.to_string().contains("sk-or"));
        assert_eq!(c["usage_daily"], 0.5);
        assert_eq!(credit_percent(&c), Some(1.5));
        assert_eq!(credit_percent(&json!({"limit": null, "limit_remaining": null})), None);
        // The meter's row: dollars and the share used, nothing else.
        let p = &profiles(&json!({"providers": {"openrouter": {}}}))[0];
        let row = meter_row(p, 7.0, &c);
        assert_eq!(row, json!({"name": "openrouter", "label": "OpenRouter", "at": 7.0, "usage": 1.5,
                               "usage_daily": 0.5, "usage_monthly": null, "limit": 100.0, "limit_remaining": 98.5,
                               "percent": 1.5}));
        assert_eq!(meter_row(p, 7.0, &json!({"usage": 3.0, "limit": null}))["percent"], Value::Null);
    }

    #[test]
    fn a_key_round_trips_and_is_not_kept_in_the_clear_on_windows() {
        let dir = std::env::temp_dir().join(format!("imp-prov-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(save_key(&dir, "openrouter", "has space").is_err());
        save_key(&dir, "openrouter", "  sk-or-v1-test-0123456789\n").unwrap();
        assert!(has_key(&dir, "openrouter"));
        assert_eq!(load_key(&dir, "openrouter").as_deref(), Some("sk-or-v1-test-0123456789"));
        let raw = std::fs::read(key_path(&dir, "openrouter")).unwrap();
        if cfg!(windows) {
            assert!(!String::from_utf8_lossy(&raw).contains("sk-or-v1-test"));
        }
        assert!(forget_key(&dir, "openrouter"));
        assert_eq!(load_key(&dir, "openrouter"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn published_prices_are_found_by_id() {
        publish_prices(&parse_models(&json!({"data": [
            {"id": "Test/Model-Price", "pricing": {"prompt": "0.000001", "completion": "0.000002"}}]})));
        let p = price_of("test/model-price").unwrap();
        assert!((p[0] - 1.0).abs() < 1e-9 && (p[1] - 2.0).abs() < 1e-9);
        assert_eq!(price_of("nobody/knows"), None);
    }
}
