//! One-click relay on the host's own Cloudflare account.
//!
//! The host pastes an API token (Cloudflare's "Edit Cloudflare Workers"
//! template); Abyssal uploads the relay - the same files as `relay/`,
//! built into the app - as a Worker with its Durable Object, turns on its
//! `workers.dev` address (or a custom domain on a zone in that account),
//! and checks it answers. The token is kept in the system's password store
//! (Keychain, Windows Credential Manager, Secret Service), never in a
//! settings file, so a newer Abyssal can update the relay later.
//!
//! Own account, own limits: the free Workers plan is plenty for one host's
//! parties, and nobody else's traffic counts against it.

use super::relay::test_relay;
use serde_json::{json, Value};
use std::time::Duration;

pub const API: &str = "https://api.cloudflare.com/client/v4";
/// The Worker's name in the host's account.
pub const SCRIPT: &str = "abyssal-relay";
/// Where the token is kept in the password store.
const KEYRING_SERVICE: &str = "Abyssal CDG Creator";
const KEYRING_USER: &str = "cloudflare-api-token";
/// The Durable Object migration the relay needs (wrangler.toml's `tag`).
const MIGRATION_TAG: &str = "v1";
/// The relay's compatibility date (wrangler.toml's).
const COMPAT_DATE: &str = "2026-11-01";

/// The relay's files, exactly as in `relay/src` (module name, content type,
/// text).
pub const RELAY_MODULES: &[(&str, &str, &str)] = &[
    (
        "worker.js",
        "application/javascript+module",
        include_str!("../../relay/src/worker.js"),
    ),
    (
        "phone/index.html",
        "text/plain",
        include_str!("../../relay/src/phone/index.html"),
    ),
    (
        "phone/phone.js",
        "text/plain",
        include_str!("../../relay/src/phone/phone.js"),
    ),
    (
        "phone/phone.css",
        "text/plain",
        include_str!("../../relay/src/phone/phone.css"),
    ),
    (
        "phone/remote.html",
        "text/plain",
        include_str!("../../relay/src/phone/remote.html"),
    ),
    (
        "phone/remote.js",
        "text/plain",
        include_str!("../../relay/src/phone/remote.js"),
    ),
    (
        "phone/sw.js",
        "text/plain",
        include_str!("../../relay/src/phone/sw.js"),
    ),
    (
        "phone/icon.svg",
        "text/plain",
        include_str!("../../relay/src/phone/icon.svg"),
    ),
];

// ---- the token in the password store ----------------------------------------

pub fn save_token(token: &str) -> Result<(), String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .and_then(|e| e.set_password(token))
        .map_err(|e| format!("Couldn't save the token in the system's password store ({e})."))
}

pub fn load_token() -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .and_then(|e| e.get_password())
        .ok()
}

pub fn forget_token() {
    if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
        let _ = e.delete_credential();
    }
}

// ---- the API ------------------------------------------------------------------

/// What the deploy finished with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployed {
    pub account_id: String,
    pub account_name: String,
    pub url: String,
    pub custom_domain: Option<String>,
}

struct Api {
    base: String,
    token: String,
    agent: ureq::Agent,
}

/// Cloudflare's error messages from a response, readable.
fn cf_errors(v: &Value) -> String {
    let msgs: Vec<String> = v["errors"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    let m = e["message"].as_str().unwrap_or("error");
                    match e["code"].as_u64() {
                        Some(c) => format!("{m} (code {c})"),
                        None => m.to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if msgs.is_empty() {
        "Cloudflare said no".into()
    } else {
        msgs.join("; ")
    }
}

impl Api {
    fn new(base: &str, token: &str) -> Api {
        Api {
            base: base.trim_end_matches('/').to_string(),
            token: token.trim().to_string(),
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(60)))
                .http_status_as_error(false)
                .build()
                .into(),
        }
    }

    fn finish(
        &self,
        what: &str,
        resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Value, String> {
        let mut resp = resp.map_err(|e| format!("{what}: couldn't reach Cloudflare ({e})"))?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status == 401 || status == 403 {
            return Err(format!(
                "{what}: the token was refused ({}). Check it's the \"Edit Cloudflare Workers\" kind and hasn't expired.",
                cf_errors(&v)
            ));
        }
        if v["success"] != true {
            return Err(format!("{what}: {} (HTTP {status})", cf_errors(&v)));
        }
        Ok(v)
    }

    fn get(&self, what: &str, path: &str) -> Result<Value, String> {
        let r = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("Authorization", &format!("Bearer {}", self.token))
            .call();
        self.finish(what, r)
    }

    fn send_json(
        &self,
        what: &str,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", self.token);
        let body = body.to_string();
        let r = match method {
            "POST" => self
                .agent
                .post(url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(body),
            _ => self
                .agent
                .put(url)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(body),
        };
        self.finish(what, r)
    }

    fn put_multipart(
        &self,
        what: &str,
        path: &str,
        parts: &[(String, String, String)],
    ) -> Result<Value, String> {
        let boundary = format!(
            "----abyssal{}",
            super::e2e::random_b64(12).replace(['-', '_'], "x")
        );
        let mut body = String::new();
        for (name, ctype, content) in parts {
            body.push_str(&format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: {ctype}\r\n\r\n{content}\r\n"
            ));
        }
        body.push_str(&format!("--{boundary}--\r\n"));
        let r = self
            .agent
            .put(format!("{}{path}", self.base))
            .header("Authorization", &format!("Bearer {}", self.token))
            .header(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .send(body);
        self.finish(what, r)
    }
}

/// Uploads (or updates) the relay and returns its address. `progress` is
/// told each step. `custom_domain`: e.g. `karaoke.example.com`, on a zone in
/// the same Cloudflare account. Blocking: run it off the UI thread.
pub fn deploy(
    api_base: &str,
    token: &str,
    custom_domain: Option<&str>,
    progress: &dyn Fn(&str),
) -> Result<Deployed, String> {
    deploy_checked(
        api_base,
        token,
        custom_domain,
        progress,
        &test_relay,
        Duration::from_secs(5),
    )
}

/// [`deploy`], with the final "does it answer?" check given (tests can't
/// reach a real workers.dev address).
fn deploy_checked(
    api_base: &str,
    token: &str,
    custom_domain: Option<&str>,
    progress: &dyn Fn(&str),
    check: &dyn Fn(&str) -> Result<String, String>,
    retry_every: Duration,
) -> Result<Deployed, String> {
    let api = Api::new(api_base, token);

    progress("Finding your Cloudflare account…");
    let accounts = api.get("Finding your account", "/accounts?per_page=50")?;
    let account = accounts["result"]
        .as_array()
        .and_then(|a| a.first())
        .ok_or("The token doesn't give access to any Cloudflare account.")?;
    let account_id = account["id"].as_str().unwrap_or_default().to_string();
    let account_name = account["name"].as_str().unwrap_or_default().to_string();
    if account_id.is_empty() || !account_id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Cloudflare sent an account ID this app doesn't understand.".into());
    }
    let acct = format!("/accounts/{account_id}");

    // A first upload creates the Durable Object class; an update must not
    // ask for it again.
    progress("Checking for an earlier relay…");
    let scripts = api.get("Listing your Workers", &format!("{acct}/workers/scripts"))?;
    let existing_tag = scripts["result"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["id"] == SCRIPT))
        .map(|s| s["migration_tag"].as_str().unwrap_or("").to_string());
    let mut metadata = json!({
        "main_module": "worker.js",
        "compatibility_date": COMPAT_DATE,
        "bindings": [
            {"type": "durable_object_namespace", "name": "ROOMS", "class_name": "Room"}
        ],
    });
    if existing_tag.as_deref() != Some(MIGRATION_TAG) {
        metadata["migrations"] = json!({
            "new_tag": MIGRATION_TAG,
            "new_sqlite_classes": ["Room"],
        });
    }

    progress(if existing_tag.is_some() {
        "Updating the relay…"
    } else {
        "Uploading the relay…"
    });
    let upload = |metadata: &Value| {
        let mut parts = vec![(
            "metadata".to_string(),
            "application/json".to_string(),
            metadata.to_string(),
        )];
        for (name, ctype, text) in RELAY_MODULES {
            parts.push((name.to_string(), ctype.to_string(), text.to_string()));
        }
        api.put_multipart(
            "Uploading the relay",
            &format!("{acct}/workers/scripts/{SCRIPT}"),
            &parts,
        )
    };
    if let Err(e) = upload(&metadata) {
        // If Cloudflare disagrees about whether the Durable Object class
        // already exists, try once the other way.
        if !e.to_ascii_lowercase().contains("migration") {
            return Err(e);
        }
        if metadata.get("migrations").is_some() {
            metadata
                .as_object_mut()
                .expect("object")
                .remove("migrations");
        } else {
            metadata["migrations"] = json!({
                "new_tag": MIGRATION_TAG,
                "new_sqlite_classes": ["Room"],
            });
        }
        upload(&metadata).map_err(|_| e)?;
    }

    let url = if let Some(host) = custom_domain.map(str::trim).filter(|h| !h.is_empty()) {
        let host = host
            .trim_start_matches("https://")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        if !host.contains('.')
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(format!("\"{host}\" isn't a domain name."));
        }
        progress(&format!("Connecting {host}…"));
        // The zone is the domain itself or one of its parents.
        let labels: Vec<&str> = host.split('.').collect();
        let mut zone = None;
        for i in 0..labels.len().saturating_sub(1) {
            let name = labels[i..].join(".");
            let z = api.get(
                "Finding the domain",
                &format!("/zones?name={name}&account.id={account_id}"),
            )?;
            if let Some(id) = z["result"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|z| z["id"].as_str())
            {
                zone = Some(id.to_string());
                break;
            }
        }
        let zone_id = zone.ok_or_else(|| {
            format!("{host} isn't on this Cloudflare account (or the token can't see its zone: add \"Zone: Read\" to the token).")
        })?;
        api.send_json(
            "Connecting the domain",
            "PUT",
            &format!("{acct}/workers/domains"),
            &json!({"hostname": host, "service": SCRIPT, "zone_id": zone_id, "environment": "production"}),
        )?;
        format!("https://{host}")
    } else {
        progress("Turning on its workers.dev address…");
        api.send_json(
            "Turning on workers.dev",
            "POST",
            &format!("{acct}/workers/scripts/{SCRIPT}/subdomain"),
            &json!({"enabled": true, "previews_enabled": false}),
        )?;
        let sub = api
            .get("Finding your workers.dev name", &format!("{acct}/workers/subdomain"))
            .map_err(|e| format!("{e}. If you've never used Workers, open Workers & Pages in the Cloudflare dashboard once to pick your workers.dev name, then try again."))?;
        let sub = sub["result"]["subdomain"]
            .as_str()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .ok_or("Your account has no workers.dev name yet: open Workers & Pages in the Cloudflare dashboard once to pick one, then try again.")?;
        format!("https://{SCRIPT}.{sub}.workers.dev")
    };

    progress("Checking it answers…");
    // A new address can take a minute to start working.
    let mut last = String::new();
    for i in 0..12 {
        match check(&url) {
            Ok(_) => {
                return Ok(Deployed {
                    account_id,
                    account_name,
                    url,
                    custom_domain: custom_domain
                        .map(|d| d.trim().to_string())
                        .filter(|d| !d.is_empty()),
                })
            }
            Err(e) => last = e,
        }
        if i < 11 {
            std::thread::sleep(retry_every);
        }
    }
    Err(format!(
        "The relay was set up at {url}, but it isn't answering yet ({last}). New addresses can take a few minutes: try \"Test connection\" in a little while."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Requests the pretend API got: method, path, body.
    type Log = Arc<Mutex<Vec<(String, String, String)>>>;

    /// A pretend Cloudflare API: records requests, answers from `route`.
    fn mock(
        route: impl Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static,
    ) -> (String, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let log2 = log.clone();
        let route = Arc::new(route);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let route = route.clone();
                let log2 = log2.clone();
                // One thread per connection, like a real server (a client
                // holding one open mustn't stall the others).
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.is_empty() {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let mut len = 0;
                    let mut auth = String::new();
                    loop {
                        let mut h = String::new();
                        reader.read_line(&mut h).unwrap();
                        let h = h.trim_end();
                        if h.is_empty() {
                            break;
                        }
                        let lower = h.to_ascii_lowercase();
                        if let Some(v) = lower.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                        if lower.starts_with("authorization:") {
                            auth = h[14..].trim().to_string();
                        }
                    }
                    let mut body = vec![0; len];
                    reader.read_exact(&mut body).unwrap();
                    let body = String::from_utf8_lossy(&body).to_string();
                    assert_eq!(auth, "Bearer TOKEN", "every call sends the token");
                    let (status, answer) = route(&method, &path, &body);
                    log2.lock().unwrap().push((method, path, body));
                    let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                });
            }
        });
        (base, log)
    }

    fn ok(result: Value) -> (u16, String) {
        (
            200,
            json!({"success": true, "errors": [], "result": result}).to_string(),
        )
    }

    #[test]
    fn a_first_deploy_uploads_the_relay_with_its_durable_object_and_turns_on_workers_dev() {
        let (base, log) = mock(|method, path, _| match (method, path) {
            ("GET", "/accounts?per_page=50") => {
                ok(json!([{"id": "abc123", "name": "Sam's account"}]))
            }
            ("GET", "/accounts/abc123/workers/scripts") => ok(json!([{"id": "something-else"}])),
            ("PUT", "/accounts/abc123/workers/scripts/abyssal-relay") => {
                ok(json!({"id": "abyssal-relay"}))
            }
            ("POST", "/accounts/abc123/workers/scripts/abyssal-relay/subdomain") => {
                ok(json!({"enabled": true}))
            }
            ("GET", "/accounts/abc123/workers/subdomain") => ok(json!({"subdomain": "sams"})),
            _ => (
                404,
                json!({"success": false, "errors": [{"code": 7003, "message": "no route"}]})
                    .to_string(),
            ),
        });
        let steps = Mutex::new(Vec::new());
        let checked = Mutex::new(Vec::new());
        let done = deploy_checked(
            &base,
            "TOKEN",
            None,
            &|p| steps.lock().unwrap().push(p.to_string()),
            &|url| {
                checked.lock().unwrap().push(url.to_string());
                Ok("fine".into())
            },
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(
            done,
            Deployed {
                account_id: "abc123".into(),
                account_name: "Sam's account".into(),
                url: "https://abyssal-relay.sams.workers.dev".into(),
                custom_domain: None,
            }
        );
        assert_eq!(*checked.lock().unwrap(), vec![done.url.clone()]);
        let log = log.lock().unwrap();
        let upload = log
            .iter()
            .find(|(m, p, _)| m == "PUT" && p.ends_with("/scripts/abyssal-relay"))
            .expect("uploaded");
        let body = &upload.2;
        assert!(body.contains(r#""main_module":"worker.js""#));
        assert!(
            body.contains(r#""new_sqlite_classes":["Room"]"#),
            "first deploy creates the class"
        );
        assert!(body.contains(r#""class_name":"Room""#));
        for (name, ctype, _) in RELAY_MODULES {
            assert!(
                body.contains(&format!(
                    "name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: {ctype}"
                )),
                "{name}"
            );
        }
        assert!(body.contains("export class Room extends DurableObject"));
        assert!(log.iter().any(|(m, p, b)| m == "POST"
            && p.ends_with("/subdomain")
            && b.contains(r#""enabled":true"#)));
        assert!(steps
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("Checking it answers")));
    }

    #[test]
    fn an_update_doesnt_recreate_the_durable_object_and_errors_are_readable() {
        let (base, log) = mock(|method, path, _| {
            match (method, path) {
            ("GET", "/accounts?per_page=50") => ok(json!([{"id": "abc123", "name": "A"}])),
            ("GET", "/accounts/abc123/workers/scripts") => {
                ok(json!([{"id": "abyssal-relay", "migration_tag": "v1"}]))
            }
            ("PUT", _) => ok(json!({})),
            ("POST", _) => ok(json!({})),
            ("GET", "/accounts/abc123/workers/subdomain") => (
                400,
                json!({"success": false, "errors": [{"code": 10007, "message": "workers.dev subdomain not found"}]}).to_string(),
            ),
            _ => (404, "{}".into()),
        }
        });
        let no = |_: &str| -> Result<String, String> { Err("not yet".into()) };
        let err = deploy_checked(&base, "TOKEN", None, &|_| {}, &no, Duration::ZERO).unwrap_err();
        assert!(
            err.contains("workers.dev subdomain not found (code 10007)"),
            "{err}"
        );
        assert!(err.contains("open Workers & Pages"), "{err}");
        let log = log.lock().unwrap();
        let upload = log.iter().find(|(m, _, _)| m == "PUT").unwrap();
        assert!(
            !upload.2.contains("new_sqlite_classes"),
            "an update keeps the existing class"
        );

        // A refused token.
        let (base, _) = mock(|_, _, _| {
            (403, json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error"}]}).to_string())
        });
        let err = deploy_checked(&base, "TOKEN", None, &|_| {}, &no, Duration::ZERO).unwrap_err();
        assert!(err.contains("token was refused"), "{err}");
    }

    #[test]
    fn a_migration_mismatch_is_retried_the_other_way() {
        let tries = Arc::new(Mutex::new(0));
        let t2 = tries.clone();
        let (base, log) = mock(move |method, path, body| match (method, path) {
            ("GET", "/accounts?per_page=50") => ok(json!([{"id": "abc123", "name": "A"}])),
            // The list doesn't say which migration the script has.
            ("GET", "/accounts/abc123/workers/scripts") => ok(json!([{"id": "abyssal-relay"}])),
            ("PUT", "/accounts/abc123/workers/scripts/abyssal-relay") => {
                *t2.lock().unwrap() += 1;
                if body.contains("new_sqlite_classes") {
                    (400, json!({"success": false, "errors": [{"code": 10079, "message": "migration tag precondition failed"}]}).to_string())
                } else {
                    ok(json!({}))
                }
            }
            ("POST", _) => ok(json!({})),
            ("GET", "/accounts/abc123/workers/subdomain") => ok(json!({"subdomain": "a"})),
            _ => (404, "{}".into()),
        });
        let yes = |_: &str| -> Result<String, String> { Ok("fine".into()) };
        let done = deploy_checked(&base, "TOKEN", None, &|_| {}, &yes, Duration::ZERO).unwrap();
        assert_eq!(done.url, "https://abyssal-relay.a.workers.dev");
        assert_eq!(*tries.lock().unwrap(), 2);
        drop(log);
    }

    #[test]
    fn a_custom_domain_is_attached_on_its_zone() {
        let (base, log) = mock(|method, path, _| match (method, path) {
            ("GET", "/accounts?per_page=50") => ok(json!([{"id": "abc123", "name": "A"}])),
            ("GET", "/accounts/abc123/workers/scripts") => ok(json!([])),
            ("GET", p) if p.starts_with("/zones?name=karaoke.example.com") => ok(json!([])),
            ("GET", p) if p.starts_with("/zones?name=example.com") => ok(json!([{"id": "zone9"}])),
            ("PUT", _) => ok(json!({})),
            _ => (404, "{}".into()),
        });
        let no = |_: &str| -> Result<String, String> { Err("not yet".into()) };
        let err = deploy_checked(
            &base,
            "TOKEN",
            Some("Karaoke.Example.com"),
            &|_| {},
            &no,
            Duration::ZERO,
        )
        .unwrap_err();
        assert!(
            err.contains("set up at https://karaoke.example.com"),
            "{err}"
        );
        let log = log.lock().unwrap().clone();
        let attach = log
            .iter()
            .find(|(m, p, _)| m == "PUT" && p == "/accounts/abc123/workers/domains")
            .expect("domain attached");
        let v: Value = serde_json::from_str(&attach.2).unwrap();
        assert_eq!(v["hostname"], "karaoke.example.com");
        assert_eq!(v["zone_id"], "zone9");
        assert_eq!(v["service"], "abyssal-relay");
        assert!(deploy_checked(
            &base,
            "TOKEN",
            Some("not a domain"),
            &|_| {},
            &no,
            Duration::ZERO
        )
        .is_err());
    }

    #[test]
    fn the_built_in_relay_matches_the_repo() {
        // The deploy uploads what the app was built with; relay/ is the
        // same files (include_str! reads them at build time).
        for (name, _, text) in RELAY_MODULES {
            let on_disk = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("relay/src")
                    .join(name),
            )
            .unwrap();
            assert_eq!(&on_disk, text, "{name}");
        }
        let toml = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("relay/wrangler.toml"),
        )
        .unwrap();
        assert!(toml.contains(&format!("compatibility_date = \"{COMPAT_DATE}\"")));
        assert!(toml.contains(&format!("tag = \"{MIGRATION_TAG}\"")));
    }
}
