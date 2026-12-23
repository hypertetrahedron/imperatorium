//! Provider profiles in the dispatcher (crate::providers): which profile a
//! start runs on, its `--settings` file, the gateway's model list and
//! prices, the key's credit, Settings > Providers, and moving a running
//! session to a model another provider serves.

use super::*;
use crate::providers::{self as prov, Profile};

/// How often the key's spend is asked (OpenRouter updates it about a
/// minute behind).
pub(super) const CREDIT_EVERY: f64 = 300.0;

/// What the dispatcher knows of each profile beyond config.json: the key's
/// last credit reading and the budget thresholds already announced.
#[derive(Default)]
pub(super) struct ProviderLive {
    /// Each remote host's token for `/provider/key`, as kept on disk.
    host_tokens: Option<Map<String, Value>>,
    credit: HashMap<String, (f64, Value)>,
    errors: HashMap<String, String>,
    announced: HashMap<String, Vec<f64>>,
}

/// Whether the background session `id` failed within its first seconds,
/// as `claude agents` says; false once it is up, or when nobody can tell.
fn bg_failed(id: Option<&str>) -> bool {
    bg_settled(id).is_some_and(|a| a.get("state").and_then(Value::as_str) == Some("failed"))
}

/// Background session `id` as `claude agents` lists it once it has settled
/// (failed, idle, working or blocked), waiting up to 10 s.
fn bg_settled(id: Option<&str>) -> Option<Value> {
    let id = id.filter(|i| !i.is_empty())?;
    // Ten seconds, shortened in tests (to no less than one: a stand-in
    // `claude agents` that lists it is still read), never lengthened.
    let wait = crate::timing::secs(10.0).clamp(1.0, 10.0);
    let until = std::time::Instant::now() + std::time::Duration::from_secs_f64(wait);
    while std::time::Instant::now() < until {
        let found = crate::registry::agents(std::time::Duration::from_secs(10))
            .into_iter()
            .find(|a| a.get("id").and_then(Value::as_str) == Some(id));
        match found.as_ref().and_then(|a| a.get("state")).and_then(Value::as_str) {
            Some("failed" | "idle" | "working" | "blocked") => return found,
            _ => std::thread::sleep(std::time::Duration::from_millis(700)),
        }
    }
    None
}

/// Pure: a model's description and, when it was put through `provider
/// qualify`, how that went.
fn with_note(desc: String, tested: Option<&Value>) -> String {
    match tested.and_then(crate::qualify::note) {
        Some(n) => format!("{desc} \u{b7} {n}"),
        None => desc,
    }
}

/// Pure: two secrets equal, compared without stopping at the first
/// difference.
pub(super) fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Pure: the model a transcript's tail last answered with, if any.
fn last_model(tail: &str) -> Option<String> {
    tail.lines().rev().find_map(|l| {
        if !l.contains("\"assistant\"") {
            return None;
        }
        let v: Value = serde_json::from_str(l).ok()?;
        (v["type"] == "assistant")
            .then(|| v["message"]["model"].as_str().map(str::to_string))
            .flatten()
            .filter(|m| !m.starts_with('<'))
    })
}

impl Shared {
    pub(super) fn profiles(&self) -> Vec<Profile> {
        prov::profiles(&self.config())
    }

    /// Where keys and config.json are.
    pub(super) fn key_home(&self) -> PathBuf {
        paths::config_home(self.home.as_deref())
    }

    /// The profile's `--settings` file, written fresh: its path, or why the
    /// profile cannot start a session.
    pub(super) fn profile_settings(&self, name: &str) -> Result<String, String> {
        let all = self.profiles();
        let p = prov::find(&all, name).ok_or_else(|| format!("no provider named {name}"))?;
        if !p.enabled {
            return Err(format!("{} is turned off (Settings > Providers)", p.label));
        }
        if !prov::has_key(&self.key_home(), &p.name) {
            return Err(format!("{} has no API key yet - add it in Settings > Providers", p.label));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let path = prov::write_settings(&self.state_dir(), p, &exe.to_string_lossy(), &self.key_home().to_string_lossy())?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// A profile's settings file, rewritten after Settings changes the
    /// profile, when one was written before: Claude Code's own `/model`
    /// reads its `modelPicker`, and it was rewritten only at the next launch
    /// (a model added in Settings was missing there, 2026-12-06).
    fn refresh_profile_settings(&self, name: &str) {
        let state = self.state_dir();
        if !prov::settings_path(&state, name).exists() {
            return;
        }
        let all = self.profiles();
        let (Some(p), Ok(exe)) = (prov::find(&all, name), std::env::current_exe()) else {
            return;
        };
        if let Err(e) = prov::write_settings(&state, p, &exe.to_string_lossy(), &self.key_home().to_string_lossy()) {
            eprintln!("imperatorium: provider {name}: settings file not rewritten: {e}");
        }
    }

    /// A session's profile: as recorded (SessionStart or the launch), else
    /// read off the model its transcript last used. None: the login.
    pub(super) fn session_profile(&self, sid: &str) -> Option<String> {
        if let Some(rec) = self.store.profile(sid) {
            return Some(rec).filter(|r| !r.is_empty());
        }
        let path = crate::sessionstat::transcript_path(sid)?;
        let (tail, _, _) = crate::taskout::tail(std::path::Path::new(&path), 512 * 1024);
        let model = last_model(&tail)?;
        let all = self.profiles();
        if let Some(p) = prov::owner_of(&all, &model) {
            return Some(p.name.clone());
        }
        // A model the list no longer offers, but one OpenRouter serves.
        let (known, _) = prov::cached_models(&self.state_dir(), prov::OPENROUTER);
        known.iter().any(|m| m.id == model).then(|| prov::OPENROUTER.to_string())
    }

    /// Which profile a start runs on. `provider` from the request: "" or
    /// "claude" is the login, a name that profile. Else a model only a
    /// profile serves picks it; a model it does not serve (an alias, a
    /// Claude id) means the login. With no model either, a resume or fork
    /// stays where `parent` was.
    pub(super) fn choose_profile(&self, provider: Option<&Value>, model: Option<&str>, parent: Option<&str>) -> Option<String> {
        if let Some(v) = provider.filter(|v| !v.is_null()) {
            let name = crate::pyish::py_str(v);
            return Some(name).filter(|n| !n.is_empty() && n != "claude");
        }
        if let Some(m) = model.filter(|m| !m.is_empty() && *m != "default") {
            return prov::owner_of(&self.profiles(), m).map(|p| p.name.clone());
        }
        parent.and_then(|p| self.session_profile(p))
    }

    /// `options` gains the profile's settings file (launch::settings_of).
    pub(super) fn with_profile(&self, options: &mut Map<String, Value>, profile: Option<&str>) -> Result<(), String> {
        options.shift_remove("settings");
        if let Some(name) = profile {
            options.insert("settings".into(), json!(self.profile_settings(name)?));
        }
        Ok(())
    }

    /// What a plan limit's alert adds when a provider could take the work:
    /// "switch with /model to OpenRouter's models". None with no profile
    /// that can start a session.
    pub(super) fn overflow_hint(&self) -> Option<String> {
        let home = self.key_home();
        let labels: Vec<String> = self
            .profiles()
            .into_iter()
            .filter(|p| p.enabled && !p.models.is_empty() && prov::has_key(&home, &p.name))
            .map(|p| p.label)
            .collect();
        (!labels.is_empty()).then(|| format!("a session can carry on with {}'s models: pick one with /model", labels.join(" or ")))
    }

    // -- remote hosts: the key handed out through the tunnel --------------

    fn host_tokens_path(&self) -> PathBuf {
        self.state_dir().join("provider-host-tokens.json")
    }

    /// The token `host` presents for a key: random, made on first use and
    /// kept in the state folder, so it survives a restart and the copy
    /// already on the host stays good.
    pub(super) fn host_token(&self, host: &str) -> Result<String, String> {
        let mut live = self.providers_live.lk();
        if live.host_tokens.is_none() {
            let read = std::fs::read_to_string(self.host_tokens_path())
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            live.host_tokens = Some(read);
        }
        let tokens = live.host_tokens.as_mut().expect("just filled");
        if let Some(t) = tokens.get(host).and_then(Value::as_str) {
            return Ok(t.to_string());
        }
        let t = super::token_urlsafe(32);
        tokens.insert(host.to_string(), json!(t));
        let text = crate::pyish::json_dumps_indent(&Value::Object(tokens.clone()), 2);
        crate::paths::write_atomic(&self.host_tokens_path(), text.as_bytes()).map_err(|e| e.to_string())?;
        Ok(t)
    }

    /// POST /provider/key on `host`'s hook-only listener: the profile's key,
    /// for the token this dispatcher gave that host and no other. The host
    /// is the listener's, never the payload's.
    pub(super) fn provider_key_for_host(&self, p: &Map<String, Value>, host: &str) -> Value {
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        let given = p.get("token").and_then(Value::as_str).unwrap_or("");
        let known = {
            let _ = self.host_token(host); // loads the file
            let live = self.providers_live.lk();
            live.host_tokens.as_ref().and_then(|t| t.get(host)).and_then(Value::as_str).map(str::to_string)
        };
        if !known.as_deref().is_some_and(|k| same_secret(k, given)) {
            let store = &self.store;
            store.add_event_json(json!({"kind": "provider_key_refused", "host": host,
                                        "summary": format!("{host} asked for the {name} key with a wrong token")}));
            return json!({"error": "wrong token for this host"});
        }
        let all = self.profiles();
        let Some(profile) = prov::find(&all, name).filter(|p| p.enabled) else {
            return json!({"error": format!("no provider named {name} is on")});
        };
        match prov::load_key(&self.key_home(), &profile.name) {
            Some(k) => json!({"key": k}),
            None => json!({"error": format!("{} has no key", profile.label)}),
        }
    }

    /// The settings a profile's sessions on a host start with: the host's
    /// own binary fills in the key helper (`provider install`).
    pub(super) fn remote_profile_settings(&self, name: &str) -> Result<Value, String> {
        let all = self.profiles();
        let p = prov::find(&all, name).ok_or_else(|| format!("no provider named {name}"))?;
        if !p.enabled {
            return Err(format!("{} is turned off (Settings > Providers)", p.label));
        }
        if !prov::has_key(&self.key_home(), &p.name) {
            return Err(format!("{} has no API key yet - add it in Settings > Providers", p.label));
        }
        let (info, _) = prov::cached_models(&self.state_dir(), &p.name);
        Ok(prov::settings_json(p, "", &info))
    }

    /// The label a row's badge shows for its profile.
    pub(super) fn profile_label(&self, name: &str) -> String {
        prov::find(&self.profiles(), name).map(|p| p.label.clone()).unwrap_or_else(|| name.to_string())
    }

    // -- the gateway's models and the key's credit --------------------------

    /// Prices from the cached lists, for the spend ledger, at start.
    pub(super) fn publish_cached_prices(&self) {
        for p in self.profiles() {
            prov::publish_prices(&prov::cached_models(&self.state_dir(), &p.name).0);
            prov::publish_host_prices(&prov::cached_endpoints(&self.state_dir(), &p.name));
        }
    }

    /// One pass for every profile with a key: its model list when a day old
    /// (or `force`), and its credit. Announces a budget threshold crossed.
    pub(super) fn poll_providers(&self, force: bool) {
        let now = Self::now();
        let home = self.key_home();
        // Only a profile with a key is asked anything, and only then are the
        // window's streams woken.
        let mut asked = false;
        for p in self.profiles().into_iter().filter(|p| p.enabled) {
            let Some(key) = prov::load_key(&home, &p.name) else { continue };
            asked = true;
            let (_, at) = prov::cached_models(&self.state_dir(), &p.name);
            if force || now - at > prov::CATALOG_MAX_AGE {
                match prov::fetch_models(&self.state_dir(), &p, Some(&key), now) {
                    Ok(models) => {
                        prov::publish_prices(&models);
                        prov::publish_host_prices(&prov::fetch_endpoints(&self.state_dir(), &p, Some(&key)));
                        self.providers_live.lk().errors.remove(&p.name);
                    }
                    Err(e) => {
                        self.providers_live.lk().errors.insert(p.name.clone(), format!("model list: {e}"));
                    }
                }
            }
            if !p.is_openrouter() {
                continue;
            }
            match prov::fetch_credit(&p, &key) {
                Ok(c) => {
                    let crossed = {
                        let mut live = self.providers_live.lk();
                        live.credit.insert(p.name.clone(), (now, c.clone()));
                        live.errors.remove(&p.name);
                        self.crossed(&mut live, &p.name, &c)
                    };
                    if let Some(used) = crossed {
                        self.budget_crossed(&json!({"window": format!("{} credit", p.label), "used": used}));
                    }
                }
                Err(e) => {
                    self.providers_live.lk().errors.insert(p.name.clone(), e);
                }
            }
        }
        if asked {
            self.invalidate();
        }
    }

    /// The highest budget threshold the key's spend has newly passed.
    fn crossed(&self, live: &mut ProviderLive, name: &str, credit: &Value) -> Option<f64> {
        let used = prov::credit_percent(credit)?;
        let thresholds: Vec<f64> = self
            .config()
            .get("budget")
            .and_then(|b| b.get("thresholds"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_else(|| crate::usage::DEFAULT_THRESHOLDS.to_vec());
        let done = live.announced.entry(name.to_string()).or_default();
        // A key topped up (spend back under a threshold) may announce again.
        done.retain(|t| used >= *t);
        let fresh: Vec<f64> = thresholds.into_iter().filter(|t| used >= *t && !done.contains(t)).collect();
        let top = fresh.iter().cloned().fold(None, |a: Option<f64>, t| Some(a.map_or(t, |x| x.max(t))));
        done.extend(fresh);
        top.map(|_| used)
    }

    // -- what the window asks ------------------------------------------------

    /// The profiles' models for the window's pickers, beside Claude Code's
    /// own catalog: only those that can start a session (on, with a key).
    pub(super) fn provider_catalog(&self) -> Value {
        let home = self.key_home();
        let out: Vec<Value> = self
            .profiles()
            .into_iter()
            .filter(|p| p.enabled && prov::has_key(&home, &p.name))
            .map(|p| {
                let (info, _) = prov::cached_models(&self.state_dir(), &p.name);
                let tested = crate::qualify::results(&self.state_dir(), &p.name);
                let by: HashMap<&str, &prov::ModelInfo> = info.iter().map(|m| (m.id.as_str(), m)).collect();
                let models: Vec<Value> = p
                    .models
                    .iter()
                    .map(|id| match by.get(id.as_str()) {
                        Some(m) => json!({"value": id, "displayName": m.short_name(),
                                          "description": with_note(m.describe(&p.label), tested.get(id)),
                                          "provider": p.name, "context": m.context}),
                        None => json!({"value": id, "displayName": id, "description": p.label, "provider": p.name}),
                    })
                    .collect();
                json!({"name": p.name, "label": p.label, "models": models, "permission_mode": p.permission_mode})
            })
            .collect();
        Value::Array(out)
    }

    /// The usage meters' provider rows (GET /api/usage `providers`): each
    /// enabled profile with a key and a credit reading - what its key has
    /// used and its limit, in dollars, and when it was read.
    pub(super) fn provider_meters(&self) -> Value {
        let home = self.key_home();
        let live = self.providers_live.lk();
        let rows: Vec<Value> = self
            .profiles()
            .into_iter()
            .filter(|p| p.enabled && prov::has_key(&home, &p.name))
            .filter_map(|p| live.credit.get(&p.name).map(|(at, c)| prov::meter_row(&p, *at, c)))
            .collect();
        Value::Array(rows)
    }

    /// GET /api/providers: each profile for Settings > Providers. The key
    /// is shown masked, never whole.
    pub(super) fn api_providers(&self) -> Value {
        let home = self.key_home();
        let live = self.providers_live.lk();
        let list: Vec<Value> = self
            .profiles()
            .into_iter()
            .map(|p| {
                let key = prov::load_key(&home, &p.name);
                let (info, at) = prov::cached_models(&self.state_dir(), &p.name);
                let tested = crate::qualify::results(&self.state_dir(), &p.name);
                let by: HashMap<&str, &prov::ModelInfo> = info.iter().map(|m| (m.id.as_str(), m)).collect();
                let models: Vec<Value> = p
                    .models
                    .iter()
                    .map(|id| match by.get(id.as_str()) {
                        Some(m) => {
                            let mut v = m.to_json();
                            v["description"] = json!(with_note(m.describe(&p.label), tested.get(id)));
                            v["cache"] = json!(prov::cache_note(id, m.prices));
                            v["listed"] = json!(true);
                            v["tested"] = tested.get(id).map(|t| json!({"passed": t["passed"], "total": t["total"],
                                                                         "at": t["at"], "cost": t["cost"]}))
                                .unwrap_or(Value::Null);
                            v
                        }
                        None => json!({"id": id, "name": id, "listed": false, "cache": prov::cache_note(id, None)}),
                    })
                    .collect();
                let credit = live.credit.get(&p.name);
                json!({"name": p.name, "label": p.label, "enabled": p.enabled, "base_url": p.base_url,
                       "openrouter": p.is_openrouter(),
                       "key": key.is_some(), "key_masked": key.as_deref().map(prov::masked),
                       "models": models, "main": p.main_model(), "haiku": p.haiku, "subagent": p.subagent,
                       "permission_mode": p.permission_mode,
                       "cache_conversation": p.cache_conversation, "cache_subagents": p.cache_subagents,
                       "claude_models": p.models.iter().any(|m| prov::is_claude_model(m)),
                       "catalog_at": if at > 0.0 { json!(at) } else { Value::Null }, "catalog_count": info.len(),
                       "credit": credit.map(|c| c.1.clone()), "credit_at": credit.map(|c| c.0),
                       "credit_percent": credit.and_then(|c| prov::credit_percent(&c.1)),
                       "error": live.errors.get(&p.name)})
            })
            .collect();
        json!({"ok": true, "providers": list, "permission_modes": crate::launch::PERMISSION_MODES})
    }

    /// GET /api/providers/catalog?name=&q=: the gateway's whole list (tools
    /// only), searched, for adding a model to a profile.
    pub(super) fn api_provider_catalog(&self, name: &str, q: &str) -> Value {
        let (info, at) = prov::cached_models(&self.state_dir(), name);
        let all = self.profiles();
        let Some(p) = prov::find(&all, name) else {
            return json!({"ok": false, "error": format!("no provider named {name}")});
        };
        let q = q.trim().to_lowercase();
        let hits: Vec<Value> = info
            .iter()
            .filter(|m| m.tools)
            .filter(|m| q.is_empty() || m.id.to_lowercase().contains(&q) || m.name.to_lowercase().contains(&q))
            .take(200)
            .map(|m| {
                let mut v = m.to_json();
                v["description"] = json!(m.describe(&p.label));
                v["listed"] = json!(p.models.contains(&m.id));
                v
            })
            .collect();
        json!({"ok": true, "models": hits, "total": info.len(), "catalog_at": at})
    }

    /// POST /api/providers/key {name, key} or {name, forget: true}.
    pub(super) fn post_provider_key(&self, p: &Map<String, Value>) -> Value {
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        let all = self.profiles();
        let Some(profile) = prov::find(&all, name) else {
            return json!({"ok": false, "error": format!("no provider named {name}")});
        };
        let home = self.key_home();
        if truthy(p.get("forget")) {
            prov::forget_key(&home, name);
            self.providers_live.lk().credit.remove(name);
            self.invalidate();
            return json!({"ok": true, "forgotten": true});
        }
        let key = p.get("key").and_then(Value::as_str).unwrap_or("").trim().to_string();
        // Tried before it is kept: a key the gateway refuses is not saved.
        if profile.is_openrouter() {
            if let Err(e) = prov::fetch_credit(profile, &key) {
                return json!({"ok": false, "error": format!("OpenRouter did not accept that key: {e}")});
            }
        }
        if let Err(e) = prov::save_key(&home, name, &key) {
            return json!({"ok": false, "error": e});
        }
        self.poll_providers(true);
        json!({"ok": true, "key_masked": prov::masked(&key)})
    }

    /// POST /api/providers/refresh {name}: the model list and credit now.
    pub(super) fn post_provider_refresh(&self) -> Value {
        self.poll_providers(true);
        let live = self.providers_live.lk();
        json!({"ok": live.errors.is_empty(), "errors": live.errors.clone()})
    }

    /// POST /api/providers/save {name, enabled?, models?, main?, haiku?,
    /// subagent?, permission_mode?}: config.json's `providers.<name>`.
    pub(super) fn post_provider_save(&self, p: &Map<String, Value>) -> Value {
        let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if !prov::valid_name(&name) {
            return json!({"ok": false, "error": "not a provider name"});
        }
        let mut errors = Vec::new();
        let model_ok = |v: &Value| v.is_null() || v.as_str().is_some_and(|m| m.is_empty() || prov::valid_model(m));
        let mut changes = Map::new();
        if let Some(v) = p.get("enabled") {
            match v.as_bool() {
                Some(b) => {
                    changes.insert("enabled".into(), json!(b));
                }
                None => errors.push("enabled must be true or false".to_string()),
            }
        }
        if let Some(v) = p.get("models") {
            match v.as_array() {
                Some(a) if a.iter().all(|m| m.as_str().is_some_and(prov::valid_model)) && a.len() <= 60 => {
                    changes.insert("models".into(), v.clone());
                }
                _ => errors.push("models must be a list of model ids".to_string()),
            }
        }
        for k in ["main", "haiku", "subagent"] {
            if let Some(v) = p.get(k) {
                if model_ok(v) {
                    let v = if v.as_str() == Some("") { Value::Null } else { v.clone() };
                    changes.insert(k.into(), v);
                } else {
                    errors.push(format!("{k} is not a model id"));
                }
            }
        }
        if let Some(v) = p.get("permission_mode") {
            if v.is_null() || v.as_str().is_some_and(|m| crate::launch::PERMISSION_MODES.contains(&m)) {
                changes.insert("permission_mode".into(), v.clone());
            } else {
                errors.push("not a permission mode".to_string());
            }
        }
        for k in ["cache_conversation", "cache_subagents"] {
            if let Some(v) = p.get(k) {
                if v.is_null() || v.as_str() == Some("") {
                    changes.insert(k.into(), Value::Null);
                } else if let Some(t) = crate::launch::cache_ttl(Some(v)) {
                    changes.insert(k.into(), json!(t));
                } else {
                    errors.push(format!("{k} must be 5m or 1h"));
                }
            }
        }
        if !errors.is_empty() {
            return json!({"ok": false, "error": errors.join("; ")});
        }
        let path = paths::config_home(self.home.as_deref()).join("config.json");
        {
            let _held = self.settings_lock.lk();
            let mut cfg = match settings::load(&path) {
                Ok(c) => c,
                Err(e) => return json!({"ok": false, "error": format!("config.json cannot be read: {e}")}),
            };
            let Some(root) = cfg.as_object_mut() else {
                return json!({"ok": false, "error": "config.json is not an object"});
            };
            let providers = root.entry("providers").or_insert_with(|| json!({}));
            if !providers.is_object() {
                *providers = json!({});
            }
            let entry = providers.as_object_mut().unwrap().entry(name.clone()).or_insert_with(|| json!({}));
            if !entry.is_object() {
                *entry = json!({});
            }
            let e = entry.as_object_mut().unwrap();
            for (k, v) in changes {
                e.insert(k, v);
            }
            if let Err(e) = settings::save(&path, &cfg) {
                return json!({"ok": false, "error": format!("config.json cannot be written: {e}")});
            }
            let mut live = self.config_live.wr();
            let applied = Arc::make_mut(&mut live);
            if let Some(o) = applied.as_object_mut() {
                o.insert("providers".into(), cfg["providers"].clone());
            }
        }
        self.refresh_profile_settings(&name);
        self.invalidate();
        self.api_providers()
    }

    /// POST /api/session/switch {session_id, model, provider?,
    /// permission_mode?}: move an idle local session to a model another
    /// provider serves, or into another permission mode. It is closed and
    /// resumed by id with that provider's settings, where it ran (a tab or
    /// the background); the conversation carries over
    /// (docs/openrouter-spike.md). It keeps its mode and effort unless
    /// `permission_mode` names another. Within one provider and one mode the
    /// window sends `/model` instead.
    pub(super) fn switch_session(&self, store: &crate::store::Store, p: &Map<String, Value>) -> Value {
        let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("").to_string();
        let model = p.get("model").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if !model.is_empty() && model != "default" && !prov::valid_model(&model) {
            return json!({"ok": false, "error": format!("not a model name: {model}")});
        }
        let asked = p.get("permission_mode").and_then(Value::as_str).filter(|m| !m.is_empty());
        if let Some(m) = asked.filter(|m| !crate::launch::PERMISSION_MODES.contains(m)) {
            return json!({"ok": false, "error": format!("unknown permission mode: {m}")});
        }
        let Some(row) = self.row(&sid) else {
            return json!({"ok": false, "error": "no such session"});
        };
        if truthy(row.get("remote")) {
            return json!({"ok": false, "error": "a session on another machine cannot change provider yet"});
        }
        if !truthy(row.get("pid")) {
            return json!({"ok": false, "error": dispatch::NOT_RUNNING});
        }
        if row.get("status").and_then(Value::as_str) == Some("busy") {
            return json!({"ok": false, "error": "it is working - stop its turn or wait for it to finish, then switch"});
        }
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or(&sid).to_string();
        let key = row.get("key").and_then(Value::as_str).unwrap_or(&sid).to_string();
        let current = self.session_profile(&sid);
        // No provider and no model: a change of mode, where it runs now.
        let target = if p.get("provider").is_none() && model.is_empty() {
            current.clone()
        } else {
            self.choose_profile(p.get("provider"), Some(&model), None)
        };
        let was = self.seen(&key).mode;
        let new_mode = asked.is_some_and(|m| was.as_deref() != Some(m));
        if target == current && !new_mode {
            return json!({"ok": false, "same_provider": true,
                          "error": "that model is on the same provider - use /model"});
        }
        let mut options = Map::new();
        if let Err(e) = self.with_profile(&mut options, target.as_deref()) {
            return json!({"ok": false, "error": e});
        }
        // It carries on in its own mode and effort, or the one picked.
        let background = dispatch::bg_id(&row).is_some();
        if let Err(e) = self.choose_mode(&mut options, crate::spawn::Kind::Resume, background, asked, Some(&key),
                                         target.as_deref()) {
            return json!({"ok": false, "error": e});
        }
        if !model.is_empty() && model != "default" {
            options.insert("resume_model".into(), json!(model));
        } else if model.is_empty() {
            // A change of mode alone keeps the model it runs on now: its
            // statusline's, else the one its transcript ends on - on a
            // profile only one the profile serves (keep_model), on the login
            // only a Claude model. Else a profile session came back on the
            // profile's main model (live check, 2026-12-03: DeepSeek -> GLM).
            let now = self.usage.session(&key).and_then(|u| u.get("model_id").and_then(Value::as_str).map(str::to_string));
            match now.filter(|m| prov::valid_model(m)) {
                Some(m) => {
                    options.insert("resume_model".into(), json!(m));
                }
                None if target.is_some() => self.keep_model(&mut options, &sid, target.as_deref()),
                None => {
                    let path = crate::sessionstat::transcript_path(&sid);
                    let tail = path.map(|p| crate::taskout::tail(&p, 512 * 1024).0).unwrap_or_default();
                    if let Some(m) = last_model(&tail).filter(|m| m.starts_with("claude-") && prov::valid_model(m)) {
                        options.insert("resume_model".into(), json!(m));
                    }
                }
            }
        }
        let mode = options.get("permission_mode").and_then(Value::as_str).map(str::to_string);
        // Resumed in the background it waits for the next prompt.
        options.insert("idle".into(), json!(true));
        let cwd = row.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
        let where_ = if dispatch::bg_id(&row).is_some() { "background" } else { "window" };
        let pid = row.get("pid").and_then(Value::as_u64).map(|p| p as u32);
        let closed = self.close_session(store, Some(&sid));
        if closed.get("ok") != Some(&json!(true)) {
            return json!({"ok": false, "error": format!("could not close it to switch: {}",
                closed.get("error").map(crate::pyish::py_str).unwrap_or_default())});
        }
        // Resumed while the old process is still there, Claude Code takes it
        // for running and starts a copy - which then failed (2026-12-02).
        if let Some(pid) = pid {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while crate::proc::pid_alive(pid) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if where_ == "background" {
                // Its background service winds down after the stop; a copy
                // started into that fails (seen 2026-12-02, 2.1.334).
                std::thread::sleep(std::time::Duration::from_secs(4));
            }
        }
        // Its process has gone: nothing has the transcript open.
        let renamed = api_safe(&sid);
        let launch = || crate::launch::resume(&sid, Some(&cwd), where_, false, None, &options);
        let mut got = match launch() {
            Ok(g) => g,
            Err(e) => {
                return json!({"ok": false, "closed": true,
                              "error": format!("it closed, but did not start again ({e}) - Resume it from History")})
            }
        };
        // A background copy that failed at once is started again, once.
        if where_ == "background" && bg_failed(got.get("id").and_then(Value::as_str)) {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if let Ok(again) = launch() {
                got = again;
            }
        }
        let label = target.as_deref().map(|t| self.profile_label(t)).unwrap_or_else(|| "Claude".into());
        let in_mode = mode.as_deref().map(|m| format!(" in {}", crate::launch::mode_word(m))).unwrap_or_default();
        let to = match (model.as_str(), options.get("resume_model").and_then(Value::as_str)) {
            ("", Some(m)) => m.to_string(),
            ("", None) | ("default", _) => "its default".to_string(),
            (m, _) => m.to_string(),
        };
        store.add_event_json(json!({"kind": "switch", "session_id": sid, "cwd": cwd, "renamed_tool_ids": renamed,
                                    "summary": format!("to {to} on {label}{in_mode}")}));
        self.invalidate();
        // A background session keeps the options it started with, so with
        // another provider's settings `claude --bg --resume` starts a copy
        // of it under a new id (Claude Code 2.1.334): the conversation
        // carries on there, the original stays stopped.
        let copy = got.get("id").and_then(Value::as_str).filter(|id| where_ == "background" && !sid.starts_with(*id));
        // The provider is the one the conversation carries on in: the copy's,
        // while the original keeps its own - resumed from History it goes
        // back where its transcript ends (2026-12-02: recorded on the
        // original, it was resumed on the login with Kimi's model).
        match copy {
            Some(id) => self.record_background(Some(id), target.as_deref()),
            None => {
                let store = &self.store;
                store.set_profile_always(&sid, target.as_deref());
            }
        }
        // A restart can stop at a dialog in its terminal: the new mode's
        // opt-in, or (unpredictable) the resume menu (preflight.rs).
        let expect = crate::preflight::hints_json(&crate::preflight::for_start(&cwd, mode.as_deref()));
        json!({"ok": true, "session_id": sid, "where": where_, "provider": target, "provider_label": label,
               "model": model, "permission_mode": mode, "was_mode": was, "expect": expect,
               "command": got.get("command").cloned().unwrap_or(Value::Null),
               "bg_id": got.get("id").cloned().unwrap_or(Value::Null), "copy": copy, "renamed_tool_ids": renamed})
    }

    /// Before a session that is not running is resumed or forked: another
    /// model's tool-call ids renamed in its transcript, which the Anthropic
    /// API would refuse with a 400 on the next turn (2026-12-02: Kimi's
    /// `functions.Read:0`, resumed on the Claude login). A running session's
    /// transcript is its own to write, and it carries on where it was.
    pub(super) fn api_safe_when_stopped(&self, sid: &str) -> usize {
        if self.row(sid).is_some_and(|r| truthy(r.get("pid"))) {
            return 0;
        }
        api_safe(sid)
    }

    /// A resume or fork onto a profile that names no model carries on with
    /// the model its transcript ends on, when the profile serves it: else
    /// Claude Code takes the profile's main model (seen 2026-12-02: a Kimi
    /// session resumed on GLM). On the login Claude Code chooses, as ever.
    pub(super) fn keep_model(&self, options: &mut Map<String, Value>, sid: &str, profile: Option<&str>) {
        let Some(name) = profile else { return };
        if options.contains_key("resume_model") {
            return;
        }
        let Some(path) = crate::sessionstat::transcript_path(sid) else { return };
        let (tail, _, _) = crate::taskout::tail(std::path::Path::new(&path), 512 * 1024);
        let Some(model) = last_model(&tail).filter(|m| prov::valid_model(m)) else { return };
        let all = self.profiles();
        let serves = match prov::owner_of(&all, &model) {
            Some(p) => p.name == name,
            None => name == prov::OPENROUTER
                && prov::cached_models(&self.state_dir(), name).0.iter().any(|m| m.id == model),
        };
        if serves {
            options.insert("resume_model".into(), json!(model));
        }
    }

    /// The provider of a background start, recorded under its own session
    /// id once Claude Code lists it: a resume or fork with flags runs as a
    /// copy under a new id, whose SessionStart does not report in under it
    /// (2026-12-02), so its tile showed no provider.
    pub(super) fn record_background(&self, bg_id: Option<&str>, profile: Option<&str>) {
        let store = &self.store;
        let sid = bg_settled(bg_id).and_then(|a| a.get("sessionId").and_then(Value::as_str).map(str::to_string));
        if let Some(sid) = sid {
            store.set_profile_always(&sid, profile);
        }
    }

    /// The profile for a start the window asked for (`provider`, `model`),
    /// put into `options`. Its starting mode is `choose_mode`'s to apply.
    pub(super) fn start_profile(
        &self,
        options: &mut Map<String, Value>,
        p: &Map<String, Value>,
        parent: Option<&str>,
    ) -> Result<Option<String>, String> {
        let model = p.get("model").and_then(Value::as_str);
        let chosen = self.choose_profile(p.get("provider"), model, parent);
        self.with_profile(options, chosen.as_deref())?;
        Ok(chosen)
    }
}

/// `sid`'s transcript made API-safe (providers::make_transcript_api_safe);
/// how many ids it renamed.
fn api_safe(sid: &str) -> usize {
    match crate::sessionstat::transcript_path(sid).map(|f| prov::make_transcript_api_safe(&f)) {
        Some(Ok(n)) => n,
        Some(Err(e)) => {
            eprintln!("imperatorium: {sid}: transcript tool ids not checked: {e}");
            0
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_compare_whole() {
        assert!(same_secret("abc", "abc"));
        assert!(!same_secret("abc", "abd") && !same_secret("abc", "ab") && !same_secret("", "x"));
    }

    #[test]
    fn the_last_model_is_read_off_a_transcripts_tail() {
        let tail = [
            r#"{"type":"assistant","message":{"model":"claude-haiku-5-5"}}"#,
            r#"{"type":"user","message":{"content":"x"}}"#,
            r#"{"type":"assistant","message":{"model":"moonshotai/kimi-k2.7-code"}}"#,
            r#"{"type":"assistant","message":{"model":"<synthetic>"}}"#,
            r#"{"type":"system"}"#,
        ]
        .join("\n");
        assert_eq!(last_model(&tail).as_deref(), Some("moonshotai/kimi-k2.7-code"));
        assert_eq!(last_model("not json\n{\"type\":\"user\"}"), None);
    }
}
