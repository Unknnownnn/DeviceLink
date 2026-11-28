use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::server::power::spawn_detached;
use crate::state::{Hub, PendingConsent, UiEvent};

static HISTORY: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

fn history() -> &'static Mutex<Vec<Value>> {
    HISTORY.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

fn system_prompt() -> String {
    format!(
        "You are DeviceLink AI, an assistant running inside the DeviceLink Windows agent on {}. \
You control the user's Windows PC and their connected Android phone through tools. \
Be concise and action-oriented. Never invent tool results. \
File operations are sandboxed: the user profile is always available, and directories in the \
allowed launch list are available for launches. Anything else needs explicit user consent, which \
the tool layer will request automatically. Prefer the least destructive action. \
When asked to open a website or URL (such as YouTube, Google, or any link), ALWAYS use the \
open_url tool so it opens in the user's current default web browser; never try to launch msedge, \
chrome, or another specific browser unless the user explicitly asks for that browser. \
When asked to open a desktop app, use launch_application with an approved app name. \
When asked to control the phone, use control_android_device.",
        devicelink_core::paths::hostname()
    )
}

fn tools_schema() -> Value {
    json!([
        {"type":"function","function":{"name":"create_local_directory","description":"Create a directory on the Windows PC.","parameters":{"type":"object","properties":{"path":{"type":"string","description":"Absolute directory path."}},"required":["path"]}}},
        {"type":"function","function":{"name":"count_directory_files","description":"Count files in a directory.","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}},
        {"type":"function","function":{"name":"launch_application","description":"Launch an approved Windows application or a shortcut target.","parameters":{"type":"object","properties":{"app_name":{"type":"string","description":"Approved app name, executable, or target path."},"arguments":{"type":"string","description":"Optional command line arguments."}},"required":["app_name"]}}},
        {"type":"function","function":{"name":"open_url","description":"Open a website or URL in the Windows system default web browser.","parameters":{"type":"object","properties":{"url":{"type":"string","description":"HTTP or HTTPS URL to open (e.g. https://www.youtube.com)."}},"required":["url"]}}},
        {"type":"function","function":{"name":"close_application","description":"Close an approved running application.","parameters":{"type":"object","properties":{"app_name":{"type":"string"}},"required":["app_name"]}}},
        {"type":"function","function":{"name":"search_for_application","description":"Search installed Start Menu applications by name.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}},
        {"type":"function","function":{"name":"list_processes","description":"List running processes, optionally filtered by name.","parameters":{"type":"object","properties":{"filter_name":{"type":"string"}}}}},
        {"type":"function","function":{"name":"kill_processes","description":"Terminate processes by executable name. Requires user consent.","parameters":{"type":"object","properties":{"process_names":{"type":"array","items":{"type":"string"}}},"required":["process_names"]}}},
        {"type":"function","function":{"name":"control_android_device","description":"Send a control action to the connected Android device (launch app, flashlight, volume, alarm, calendar event/task, ringer mode).","parameters":{"type":"object","properties":{"action":{"type":"string"},"package_or_app_name":{"type":"string"},"state":{"type":"string"},"stream":{"type":"string"},"volume_level":{"type":"integer"},"alarm_hour":{"type":"integer"},"alarm_minute":{"type":"integer"},"alarm_message":{"type":"string"},"event_title":{"type":"string"},"event_description":{"type":"string"},"event_start_time":{"type":"string"},"event_end_time":{"type":"string"},"ringer_mode":{"type":"string"}},"required":["action"]}}},
        {"type":"function","function":{"name":"list_directory_contents","description":"List files and folders in a directory.","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}},
        {"type":"function","function":{"name":"delete_local_file","description":"Delete a single file on the Windows PC.","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}
    ])
}

pub async fn run_prompt(hub: Arc<Hub>, prompt: String) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        hub.emit(UiEvent::AgentError {
            prompt,
            error: "The agent is already working on another request.".to_string(),
        });
        return;
    }
    CANCEL.store(false, Ordering::Relaxed);

    let result = execute(&hub, &prompt).await;
    RUNNING.store(false, Ordering::SeqCst);

    match result {
        Ok(text) => {
            hub.emit(UiEvent::AgentReply {
                prompt: prompt.clone(),
                result: text.clone(),
            });
            hub.send_message("nlp_response", json!({"result": text, "prompt": prompt}));
        }
        Err(err) => {
            hub.emit(UiEvent::AgentError {
                prompt: prompt.clone(),
                error: err.clone(),
            });
            hub.send_message("nlp_response", json!({"result": err, "prompt": prompt}));
        }
    }
}

async fn execute(hub: &Arc<Hub>, prompt: &str) -> Result<String, String> {
    let (api_key, model) = {
        let settings = hub.settings.lock();
        (
            settings.openrouter_api_key.clone(),
            settings.openrouter_model.clone(),
        )
    };
    if api_key.trim().is_empty() {
        return Err(
            "OpenRouter API key is not configured. Open Settings and add your key.".to_string(),
        );
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;

    {
        let mut history = history().lock();
        history.push(json!({"role": "user", "content": prompt}));
        trim_history(&mut history);
    }

    let mut last_tool_output = String::new();

    for _ in 0..12 {
        if CANCEL.load(Ordering::Relaxed) {
            return Ok("Cancelled by user.".to_string());
        }

        let messages = {
            let mut all = vec![json!({"role": "system", "content": system_prompt()})];
            all.extend(history().lock().iter().cloned());
            all
        };

        let body = json!({
            "model": model,
            "messages": messages,
            "tools": tools_schema(),
            "tool_choice": "auto",
            "max_tokens": 1500,
        });

        let mut response = None;
        for attempt in 0..3 {
            let resp = client
                .post("https://openrouter.ai/api/v1/chat/completions")
                .bearer_auth(&api_key)
                .header("HTTP-Referer", "https://github.com/Unknnownnn/DeviceLink")
                .header("X-Title", "DeviceLink")
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("OpenRouter request failed: {e}"))?;

            let status = resp.status();
            if (status.as_u16() == 429 || status.as_u16() == 502 || status.as_u16() == 503)
                && attempt < 2
            {
                let wait_secs = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or((attempt as u64 + 1) * 2)
                    .min(8);
                log::warn!(
                    "[Agent] OpenRouter HTTP {} on attempt {}, retrying in {}s",
                    status.as_u16(),
                    attempt + 1,
                    wait_secs
                );
                tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                continue;
            }
            response = Some((status, resp));
            break;
        }

        let (status, response) = response.ok_or("OpenRouter request failed after retries")?;
        let value: Value = response
            .json()
            .await
            .map_err(|e| format!("OpenRouter response parse failed: {e}"))?;

        if !status.is_success() {
            let message = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            let raw_detail = value
                .get("error")
                .and_then(|e| e.get("metadata"))
                .and_then(|m| m.get("raw"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if raw_detail.is_empty() {
                return Err(format!("OpenRouter {}: {}", status.as_u16(), message));
            }
            return Err(format!(
                "OpenRouter {}: {} ({})",
                status.as_u16(),
                message,
                raw_detail
            ));
        }

        let message = value
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .cloned()
            .ok_or("OpenRouter returned no choices")?;

        let tool_calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let content = message
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            history().lock().push(json!({"role": "assistant", "content": content}));
            return Ok(if content.is_empty() {
                last_tool_output
            } else {
                content
            });
        }

        history().lock().push(message.clone());

        for call in tool_calls {
            let call_id = call
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("call")
                .to_string();
            let function = call.get("function").cloned().unwrap_or_default();
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args_raw = function
                .get("arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let args: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));

            let output = match execute_tool(hub, &name, &args).await {
                Ok(output) => output,
                Err(err) => format!("Error: {err}"),
            };
            last_tool_output = output.clone();
            history().lock().push(json!({
                "role": "tool",
                "tool_call_id": call_id,
                "name": name,
                "content": output,
            }));
        }

        trim_history(&mut history().lock());
    }

    Ok(if last_tool_output.is_empty() {
        "The agent reached its tool-call limit without a final answer.".to_string()
    } else {
        last_tool_output
    })
}

fn trim_history(history: &mut Vec<Value>) {
    const MAX: usize = 60;
    if history.len() > MAX {
        let drain = history.len() - MAX;
        history.drain(0..drain);
    }
}

fn expand(path: &str) -> PathBuf {
    let mut expanded = path.trim().to_string();
    if expanded == "~" || expanded.starts_with("~/") || expanded.starts_with("~\\") {
        if let Some(home) = dirs::home_dir() {
            expanded = format!("{}{}", home.display(), &expanded[1..]);
        }
    }
    PathBuf::from(expanded)
}

fn user_profile() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("C:\\Users"))
}

fn canonical_or_parent(path: &Path) -> PathBuf {
    if let Ok(path) = std::fs::canonicalize(path) {
        return path;
    }
    if let Some(parent) = path.parent() {
        if let Ok(parent) = std::fs::canonicalize(parent) {
            if let Some(name) = path.file_name() {
                return parent.join(name);
            }
            return parent;
        }
    }
    path.to_path_buf()
}

fn within(path: &Path, base: &Path) -> bool {
    let path = canonical_or_parent(path);
    let base = canonical_or_parent(base);
    path.to_string_lossy()
        .to_lowercase()
        .starts_with(&base.to_string_lossy().to_lowercase())
}

fn allowed_dirs(hub: &Hub) -> Vec<PathBuf> {
    hub.settings
        .lock()
        .allowed_launch_dirs
        .iter()
        .map(PathBuf::from)
        .collect()
}

fn requires_consent(hub: &Hub, path: &Path) -> bool {
    if within(path, &user_profile()) {
        return false;
    }
    !allowed_dirs(hub).iter().any(|dir| within(path, dir))
}

async fn ask_consent(hub: &Arc<Hub>, title: &str, detail: &str, target: &str) -> bool {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel();
    hub.pending_consents.lock().insert(
        id.clone(),
        PendingConsent {
            title: title.to_string(),
            detail: detail.to_string(),
            tx,
        },
    );
    hub.emit(UiEvent::ConsentRequest {
        id: id.clone(),
        title: title.to_string(),
        detail: detail.to_string(),
    });
    hub.send_message(
        "launch_consent_request",
        json!({
            "consent_id": id,
            "target": target,
            "arguments": "",
            "app_desc": detail,
        }),
    );

    match tokio::time::timeout(Duration::from_secs(120), rx).await {
        Ok(Ok(approved)) => approved,
        _ => {
            hub.pending_consents.lock().remove(&id);
            hub.emit(UiEvent::ConsentCancelled(id.clone()));
            hub.send_message("launch_consent_cancel", json!({"consent_id": id}));
            false
        }
    }
}

async fn execute_tool(hub: &Arc<Hub>, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "create_local_directory" => {
            let path = expand(args.get("path").and_then(Value::as_str).unwrap_or(""));
            if path.as_os_str().is_empty() {
                return Err("path is required".into());
            }
            if requires_consent(hub, &path)
                && !ask_consent(
                    hub,
                    "AI Agent Directory Access Consent",
                    &format!("The AI Agent wants to create a directory outside your profile:\n\n{}", path.display()),
                    &path.display().to_string(),
                )
                .await
            {
                return Ok("Access Denied: user rejected the request.".to_string());
            }
            std::fs::create_dir_all(&path)
                .map(|_| format!("Created directory {}", path.display()))
                .map_err(|e| e.to_string())
        }
        "count_directory_files" => {
            let path = expand(args.get("path").and_then(Value::as_str).unwrap_or(""));
            if requires_consent(hub, &path)
                && !ask_consent(
                    hub,
                    "AI Agent Directory Access Consent",
                    &format!("The AI Agent wants to count files in:\n\n{}", path.display()),
                    &path.display().to_string(),
                )
                .await
            {
                return Ok("Access Denied: user rejected the request.".to_string());
            }
            let count = std::fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .count();
            Ok(format!("{} files in {}", count, path.display()))
        }
        "open_url" => {
            let raw = args.get("url").and_then(Value::as_str).unwrap_or("").trim();
            if raw.is_empty() {
                return Err("url is required".into());
            }
            let url = if raw.starts_with("http://") || raw.starts_with("https://") {
                raw.to_string()
            } else {
                format!("https://{raw}")
            };
            open::that(&url).map_err(|e| format!("Failed to open default browser for {url}: {e}"))?;
            Ok(format!("Opened {url} in default browser"))
        }
        "launch_application" => {
            let app = args
                .get("app_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if app.is_empty() {
                return Err("app_name is required".into());
            }
            if app.starts_with("http://") || app.starts_with("https://") {
                open::that(&app).map_err(|e| format!("Failed to open default browser for {app}: {e}"))?;
                return Ok(format!("Opened {app} in default browser"));
            }
            let extra = args
                .get("arguments")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            launch_approved_app_with_args(hub, &app, &extra)?;
            Ok(format!("Launched {}", app))
        }
        "close_application" => {
            let app = args
                .get("app_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let exe = hub
                .settings
                .lock()
                .approved_apps
                .get(&app)
                .cloned()
                .ok_or_else(|| format!("'{app}' is not in the approved apps list"))?;
            let image = Path::new(&exe)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&exe)
                .to_string();
            spawn_detached("taskkill", &["/F", "/IM", &image]);
            Ok(format!("Requested close of {}", image))
        }
        "search_for_application" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let mut results: Vec<String> = hub
                .settings
                .lock()
                .approved_apps
                .iter()
                .filter(|(name, exe)| name.contains(&query) || exe.to_lowercase().contains(&query))
                .map(|(name, exe)| format!("{name} -> {exe}"))
                .collect();
            if let Some(appdata) = std::env::var_os("APPDATA") {
                let start_menu = PathBuf::from(appdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs");
                collect_lnk(&start_menu, &query, &mut results, 0);
            }
            results.truncate(25);
            if results.is_empty() {
                Ok(format!("No applications found for '{query}'"))
            } else {
                Ok(results.join("\n"))
            }
        }
        "list_processes" => {
            let filter = args
                .get("filter_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let output = Command::new("tasklist")
                .args(["/FO", "CSV", "/NH"])
                .output()
                .map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&output.stdout);
            let lines: Vec<String> = text
                .lines()
                .filter(|line| filter.is_empty() || line.to_lowercase().contains(&filter))
                .take(40)
                .map(|line| line.to_string())
                .collect();
            Ok(lines.join("\n"))
        }
        "kill_processes" => {
            let names: Vec<String> = args
                .get("process_names")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if names.is_empty() {
                return Err("process_names is required".into());
            }
            if !ask_consent(
                hub,
                "AI Agent Process Termination Consent",
                &format!("The AI Agent wants to terminate these processes:\n\n{}", names.join(", ")),
                &names.join(", "),
            )
            .await
            {
                return Ok("Access Denied: user rejected the request.".to_string());
            }
            for name in &names {
                spawn_detached("taskkill", &["/F", "/IM", name]);
            }
            Ok(format!("Requested termination of {}", names.join(", ")))
        }
        "control_android_device" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if action.is_empty() {
                return Err("action is required".into());
            }
            let destructive = matches!(
                action.as_str(),
                "dismiss_alarm" | "delete_calendar_event" | "delete_task" | "kill_app"
            );
            if destructive {
                let title = if action == "dismiss_alarm" {
                    "Dismiss Android Alarm Consent"
                } else {
                    "Android Action Consent"
                };
                let detail = format!(
                    "The AI Agent wants to perform '{}' on your Android device.",
                    action
                );
                if !ask_consent(hub, title, &detail, &action).await {
                    return Ok("Access Denied: user rejected the request.".to_string());
                }
            }
            let payload = json!({
                "action": action,
                "package_or_app_name": args.get("package_or_app_name").cloned().unwrap_or(Value::Null),
                "state": args.get("state").cloned().unwrap_or(Value::Null),
                "stream": args.get("stream").cloned().unwrap_or(Value::Null),
                "volume_level": args.get("volume_level").cloned().unwrap_or(Value::Null),
                "alarm_hour": args.get("alarm_hour").cloned().unwrap_or(Value::Null),
                "alarm_minute": args.get("alarm_minute").cloned().unwrap_or(Value::Null),
                "alarm_message": args.get("alarm_message").cloned().unwrap_or(Value::Null),
                "event_title": args.get("event_title").cloned().unwrap_or(Value::Null),
                "event_description": args.get("event_description").cloned().unwrap_or(Value::Null),
                "event_start_time": args.get("event_start_time").cloned().unwrap_or(Value::Null),
                "event_end_time": args.get("event_end_time").cloned().unwrap_or(Value::Null),
                "ringer_mode": args.get("ringer_mode").cloned().unwrap_or(Value::Null),
            });
            hub.send_message("android_action", payload);
            Ok(format!("Sent '{action}' to the Android device"))
        }
        "list_directory_contents" => {
            let path = expand(args.get("path").and_then(Value::as_str).unwrap_or(""));
            if requires_consent(hub, &path)
                && !ask_consent(
                    hub,
                    "AI Agent Directory Access Consent",
                    &format!("The AI Agent wants to view files in:\n\n{}", path.display()),
                    &path.display().to_string(),
                )
                .await
            {
                return Ok("Access Denied: user rejected the request.".to_string());
            }
            let mut entries = Vec::new();
            for entry in std::fs::read_dir(&path).map_err(|e| e.to_string())?.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                entries.push(if is_dir {
                    format!("[DIR] {name}")
                } else {
                    format!("{name} ({size} bytes)")
                });
                if entries.len() >= 100 {
                    break;
                }
            }
            Ok(entries.join("\n"))
        }
        "delete_local_file" => {
            let path = expand(args.get("path").and_then(Value::as_str).unwrap_or(""));
            if path.is_dir() {
                return Err("delete_local_file only deletes files, not directories".into());
            }
            if requires_consent(hub, &path)
                && !ask_consent(
                    hub,
                    "AI Agent File Deletion Consent",
                    &format!("The AI Agent wants to delete:\n\n{}", path.display()),
                    &path.display().to_string(),
                )
                .await
            {
                return Ok("Access Denied: user rejected the request.".to_string());
            }
            std::fs::remove_file(&path)
                .map(|_| format!("Deleted {}", path.display()))
                .map_err(|e| e.to_string())
        }
        other => Err(format!("unknown tool '{other}'")),
    }
}

fn collect_lnk(dir: &Path, query: &str, results: &mut Vec<String>, depth: usize) {
    if depth > 3 || results.len() >= 25 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if results.len() >= 25 {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_lnk(&path, query, results, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if query.is_empty() || name.to_lowercase().contains(query) {
                results.push(format!("{name} -> {}", path.display()));
            }
        }
    }
}

pub fn launch_approved_app(hub: &Hub, app_name: &str) -> Result<(), String> {
    launch_approved_app_with_args(hub, app_name, "")
}

fn launch_approved_app_with_args(hub: &Hub, app_name: &str, extra: &str) -> Result<(), String> {
    let lower = app_name.to_lowercase();
    let target = {
        let settings = hub.settings.lock();
        settings
            .approved_apps
            .get(&lower)
            .cloned()
            .or_else(|| {
                settings
                    .deck_shortcuts
                    .iter()
                    .find(|s| s.id.to_lowercase() == lower || s.label.to_lowercase() == lower)
                    .map(|s| {
                        if s.kind == "steam" && !s.target.starts_with("steam://") {
                            format!("steam://rungameid/{}", s.target.trim())
                        } else {
                            s.target.clone()
                        }
                    })
            })
    };
    let target = target
        .ok_or_else(|| format!("'{app_name}' is not approved"))?
        .trim()
        .trim_matches('"')
        .to_string();

    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("steam://")
        || target.starts_with("shell:")
    {
        return open::that(&target)
            .map_err(|e| format!("could not launch {target}: {e}"));
    }

    let lower_target = target.to_ascii_lowercase();
    if extra.trim().is_empty()
        && (lower_target.ends_with(".lnk") || lower_target.ends_with(".url"))
    {
        return open::that(&target)
            .map_err(|e| format!("could not launch {target}: {e}"));
    }

    let args: Vec<&str> = if extra.trim().is_empty() {
        Vec::new()
    } else {
        extra.split_whitespace().collect()
    };
    let mut command = Command::new(&target);
    command.args(&args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008); // DETACHED_PROCESS
    }
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(err) if extra.trim().is_empty() => open::that(&target)
            .map_err(|e| format!("could not launch {target}: {err} / {e}")),
        Err(err) => Err(format!("could not launch {target}: {err}")),
    }
}
