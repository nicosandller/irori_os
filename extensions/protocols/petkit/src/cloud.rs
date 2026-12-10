//! PetKit's cloud, as the PetKit app talks to it: signing in, the account's devices, a device's
//! details, and a feed. PetKit documents none of it; what's here follows what the community
//! learned from the app (`pypetkitapi`, MIT, by Jezza34000), written afresh.
//!
//! Signing in is two calls: the passport server says which regional server (the "gateway") holds
//! the account, then the gateway hands out a session. Every later call carries the session's id.
//! Answers come as `{"result": …}` or `{"error": {"code", "msg"}}`.

use std::time::Duration;

use irori_cloud::reqwest::header::HeaderValue;
use irori_cloud::reqwest::{self, StatusCode};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::settings::Account;

/// Where PetKit's passport server lives: it names the server that holds an account.
pub const PASSPORT: &str = "https://passport.petkt.com/";

/// The hosts a gateway may be on. The passport server names one; Irori sends the account's
/// password only to one of these, whatever the answer says. Matches the manifest's
/// `permissions.network`.
pub const GATEWAY_HOSTS: &[&str] = &[
    "api.petkt.com",
    "api.eu-pet.com",
    "api.petktasia.com",
    "api.petkit.com",
    "api.petkit.cn",
    "api-ru.petkit.cn",
];

/// China's accounts aren't in the passport server's list; its gateway is fixed.
const CHINA: &str = "https://api.petkit.cn/6/";

/// The app version Irori says it is. PetKit's servers want one they know.
const APP_VERSION: &str = "13.2.1";

/// What went wrong talking to PetKit, in terms of what Irori does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudError {
    /// The session is over (code 5): it expired, or the account signed in somewhere else.
    SessionExpired,
    /// PetKit refused the email and password (122, 125).
    BadLogin,
    /// The passport server lists no server for the account's country or region.
    NoRegion,
    /// The passport server named a gateway on a host Irori doesn't know.
    StrangeGateway(String),
    /// PetKit is busy (code 1, HTTP 502-504).
    Busy,
    /// HTTP 429, with how long PetKit asked to be left alone, when it said.
    TooMany(Option<Duration>),
    /// PetKit has no such device on the account (703).
    NotFound,
    /// PetKit refused it, with its words.
    Refused { code: i64, message: String },
    /// Couldn't reach PetKit, or its answer wasn't readable. For a feed, whether it went out
    /// isn't known.
    Unreachable(String),
}

impl CloudError {
    /// A sentence for a person, never repeating a credential.
    pub fn describe(&self) -> String {
        match self {
            CloudError::SessionExpired => "PetKit session expired".into(),
            CloudError::BadLogin => "PetKit rejected the email address or password".into(),
            CloudError::NoRegion => "No PetKit server exists for this country or region".into(),
            CloudError::StrangeGateway(host) => {
                format!("PetKit returned an unrecognized server ({host})")
            }
            CloudError::Busy => "PetKit server busy".into(),
            CloudError::TooMany(_) => "PetKit rate limit reached".into(),
            CloudError::NotFound => "Device not found in the PetKit account".into(),
            CloudError::Refused { code, message } if message.is_empty() => {
                format!("PetKit rejected the request (code {code})")
            }
            CloudError::Refused { code, message } => {
                format!("PetKit rejected the request: {message} (code {code})")
            }
            CloudError::Unreachable(why) => format!("PetKit unreachable: {why}"),
        }
    }
}

/// A signed-in session. Kept in the extension's store, so a restart doesn't sign in again:
/// signing in may sign out another app on the same account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    id: String,
    /// The account's server, ending in `/`.
    pub gateway: String,
    /// When PetKit said it ends, in seconds since 1970.
    pub expires_at: u64,
}

impl Session {
    pub fn new(id: impl Into<String>, gateway: impl Into<String>, expires_at: u64) -> Self {
        Self {
            id: id.into(),
            gateway: gateway.into(),
            expires_at,
        }
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &"…")
            .field("gateway", &self.gateway)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// A device on the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// PetKit's id for it, as text.
    pub id: String,
    pub name: String,
    /// PetKit's name for its kind, lower case: `feedermini`, `t3`, `t4`…
    pub device_type: String,
}

/// The account, as PetKit's servers see it.
#[derive(Debug, Clone)]
pub struct Cloud {
    http: reqwest::Client,
    passport: String,
    /// Hosts a gateway may be on; tests add their own.
    gateway_hosts: Vec<String>,
    account: Account,
}

impl Cloud {
    pub fn new(http: reqwest::Client, passport: impl Into<String>, account: Account) -> Self {
        Self {
            http,
            passport: passport.into(),
            gateway_hosts: GATEWAY_HOSTS
                .iter()
                .map(|host| (*host).to_owned())
                .collect(),
            account,
        }
    }

    /// Another passport server: a stand-in, for tests and debug builds.
    #[cfg(any(test, debug_assertions))]
    pub fn with_passport(mut self, passport: String) -> Self {
        self.passport = passport;
        self
    }

    /// Trusts one more gateway host: a stand-in's, for tests and debug builds.
    #[cfg(any(test, debug_assertions))]
    pub fn trusting(mut self, host: &str) -> Self {
        self.gateway_hosts.push(host.to_owned());
        self
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    /// Signs in: finds the account's server, then asks it for a session. Two calls.
    pub async fn sign_in(&self, now: u64) -> Result<Session, CloudError> {
        let gateway = self.gateway().await?;
        let password = hex(&Md5::digest(self.account.password.expose().as_bytes()));
        let client = json!({
            "locale": "en-US",
            "name": "irori",
            "osVersion": "14",
            "platform": "android",
            "source": "app.petkit-android",
            "version": APP_VERSION,
            "timezoneId": self.account.time_zone_name,
            "timezone": self.offset_hours(now),
        });
        let form = [
            ("oldVersion", APP_VERSION.to_owned()),
            ("client", client.to_string()),
            ("encrypt", "1".to_owned()),
            ("region", self.account.region.to_ascii_lowercase()),
            ("username", self.account.email.clone()),
            ("password", password),
        ];
        let result = self
            .call(&gateway, "user/login", &[], &form, None, now)
            .await
            .map_err(|error| match error {
                CloudError::Refused {
                    code: 122 | 125, ..
                } => CloudError::BadLogin,
                other => other,
            })?;
        let session = result.get("session").unwrap_or(&result);
        let id = text(session, "id").ok_or_else(|| unreadable("no session"))?;
        let lasts = session
            .get("expiresIn")
            .and_then(number)
            .map_or(86_400, |seconds| seconds.max(0.0) as u64);
        let created = text(session, "createdAt")
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            .and_then(|at| u64::try_from(at.as_second()).ok())
            .unwrap_or(now);
        Ok(Session::new(id, gateway, created.saturating_add(lasts)))
    }

    /// The account's server, from the passport server's list.
    async fn gateway(&self) -> Result<String, CloudError> {
        let region = self.account.region.to_ascii_lowercase();
        if region == "cn" || region == "china" {
            return Ok(CHINA.to_owned());
        }
        let result = self
            .call(&self.passport, "v1/regionservers", &[], &[], None, 0)
            .await?;
        let list = result
            .get("list")
            .and_then(Value::as_array)
            .ok_or_else(|| unreadable("no list of servers"))?;
        let gateway = list
            .iter()
            .find(|entry| {
                ["id", "name"].iter().any(|key| {
                    text(entry, key).is_some_and(|value| value.eq_ignore_ascii_case(&region))
                })
            })
            .and_then(|entry| text(entry, "gateway"))
            .ok_or(CloudError::NoRegion)?;
        let gateway = if gateway.ends_with('/') {
            gateway
        } else {
            format!("{gateway}/")
        };
        let host = host_of(&gateway);
        if !self.gateway_hosts.contains(&host) {
            return Err(CloudError::StrangeGateway(host));
        }
        Ok(gateway)
    }

    /// The account's devices: its own, and those shared to it.
    pub async fn devices(
        &self,
        session: &Session,
        now: u64,
    ) -> Result<(Vec<Listed>, u64), CloudError> {
        let groups = self
            .call(
                &session.gateway,
                "group/family/list",
                &[],
                &[],
                Some(session),
                now,
            )
            .await?;
        let mut calls = 1;
        let mut devices = Vec::new();
        for group in groups.as_array().cloned().unwrap_or_default() {
            let own: Vec<Value> = group
                .get("deviceList")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for entry in &own {
                let (Some(id), Some(device_type)) =
                    (id_of(entry, "deviceId"), text(entry, "deviceType"))
                else {
                    continue;
                };
                devices.push(Listed {
                    name: text(entry, "deviceName").unwrap_or_else(|| device_type.clone()),
                    id,
                    device_type: device_type.to_ascii_lowercase(),
                });
            }
            // A group whose devices were shared to the account lists none of them here.
            let Some(group_id) = id_of(&group, "groupId") else {
                continue;
            };
            if !own.is_empty() {
                continue;
            }
            let day = self.day(now);
            calls += 1;
            let roster = self
                .call(
                    &session.gateway,
                    "discovery/device_roster_v2",
                    &[],
                    &[("day", day), ("groupId", group_id)],
                    Some(session),
                    now,
                )
                .await?;
            for entry in roster
                .get("devices")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                let data = entry.get("data").unwrap_or(&entry);
                let (Some(id), Some(device_type)) = (
                    id_of(data, "id").or_else(|| id_of(&entry, "id")),
                    text(&entry, "type").or_else(|| text(data, "type")),
                ) else {
                    continue;
                };
                devices.push(Listed {
                    name: text(data, "name").unwrap_or_else(|| device_type.clone()),
                    id,
                    device_type: device_type.to_ascii_lowercase(),
                });
            }
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        devices.dedup_by(|a, b| a.id == b.id);
        Ok((devices, calls))
    }

    /// Everything PetKit says about one device.
    pub async fn detail(
        &self,
        session: &Session,
        listed: &Listed,
        now: u64,
    ) -> Result<Value, CloudError> {
        self.call(
            &session.gateway,
            &format!("{}/device_detail", listed.device_type),
            &[("id", listed.id.clone())],
            &[],
            Some(session),
            now,
        )
        .await
    }

    /// Dispenses `grams` from a Fresh Element Mini now: a one-off feed added to today's plan.
    pub async fn feed(
        &self,
        session: &Session,
        listed: &Listed,
        grams: u32,
        now: u64,
    ) -> Result<(), CloudError> {
        let form = [
            ("day", self.day(now)),
            ("deviceId", listed.id.clone()),
            ("name", String::new()),
            // `-1`: now, not at a time of day.
            ("time", "-1".to_owned()),
            ("amount", grams.to_string()),
        ];
        self.call(
            &session.gateway,
            &format!("{}/save_dailyfeed", listed.device_type),
            &[],
            &form,
            Some(session),
            now,
        )
        .await
        .map(drop)
    }

    /// Today in the home's time zone, as PetKit writes days: `20261205`.
    pub fn day(&self, now: u64) -> String {
        let at = jiff::Timestamp::from_second(i64::try_from(now).unwrap_or(i64::MAX))
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
            .to_zoned(self.account.time_zone.clone());
        at.strftime("%Y%m%d").to_string()
    }

    /// The home's offset from UTC in hours, as the app sends it.
    fn offset_hours(&self, now: u64) -> String {
        let at = jiff::Timestamp::from_second(i64::try_from(now).unwrap_or(i64::MAX))
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH);
        let seconds = self.account.time_zone.to_offset(at).seconds();
        format!("{:.1}", f64::from(seconds) / 3_600.0)
    }

    async fn call(
        &self,
        base: &str,
        path: &str,
        query: &[(&str, String)],
        form: &[(&str, String)],
        session: Option<&Session>,
        now: u64,
    ) -> Result<Value, CloudError> {
        let mut request = if path == "v1/regionservers" {
            self.http.get(format!("{base}{path}"))
        } else {
            self.http.post(format!("{base}{path}"))
        };
        request = request
            .header("Accept", "*/*")
            .header("Accept-Language", "en-US;q=1")
            .header("X-Api-Version", APP_VERSION)
            .header("X-Client", "android(14;irori)")
            .header("X-Locale", "en-US")
            .header("X-Img-Version", "1")
            .header("X-Hour", "24")
            .header("X-TimezoneId", self.account.time_zone_name.as_str())
            .header("X-Timezone", self.offset_hours(now));
        if let Some(session) = session {
            // Marked sensitive, so no debug output of the request can show it.
            let mut id =
                HeaderValue::from_str(&session.id).map_err(|_| CloudError::SessionExpired)?;
            id.set_sensitive(true);
            request = request
                .header("F-Session", id.clone())
                .header("X-Session", id);
        }
        if !query.is_empty() {
            request = request.query(query);
        }
        if !form.is_empty() {
            request = request.form(form);
        } else if session.is_some() {
            request = request.form(&[] as &[(&str, &str)]);
        }
        let response = request.send().await.map_err(|error| {
            CloudError::Unreachable(if error.is_timeout() {
                "it didn't answer in time".into()
            } else {
                "no connection".into()
            })
        })?;
        let status = response.status();
        match status {
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(CloudError::TooMany(irori_cloud::retry_after(
                    response.headers(),
                )));
            }
            StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT => {
                return Err(CloudError::Busy);
            }
            _ if !status.is_success() => {
                return Err(CloudError::Unreachable(format!("HTTP {}", status.as_u16())));
            }
            _ => {}
        }
        let body: Value = response
            .json()
            .await
            .map_err(|_| unreadable("its answer wasn't readable"))?;
        if let Some(error) = body.get("error") {
            let code = error
                .get("code")
                .and_then(number)
                .map_or(0, |code| code as i64);
            return Err(match code {
                1 => CloudError::Busy,
                5 => CloudError::SessionExpired,
                703 => CloudError::NotFound,
                _ => CloudError::Refused {
                    code,
                    message: text(error, "msg")
                        .unwrap_or_default()
                        .chars()
                        .take(200)
                        .collect(),
                },
            });
        }
        body.get("result")
            .cloned()
            .ok_or_else(|| unreadable("its answer had no result"))
    }
}

fn unreadable(why: &str) -> CloudError {
    CloudError::Unreachable(why.to_owned())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The host of a URL like `https://api.petkt.com/latest/`, without a port.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    host.rsplit_once(':')
        .map_or(host, |(host, _)| host)
        .to_ascii_lowercase()
}

pub fn text(entry: &Value, key: &str) -> Option<String> {
    entry
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// An id PetKit sends as a number or as text.
fn id_of(entry: &Value, key: &str) -> Option<String> {
    match entry.get(key)? {
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        _ => None,
    }
}

/// A number PetKit sends as a number or as text.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number| number.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_is_lower_case_hex() {
        assert_eq!(
            hex(&Md5::digest(b"hunter2")),
            "2ab96390c7dbe3439de74d0c9b0b1767"
        );
    }

    #[test]
    fn hosts_are_read_without_scheme_path_or_port() {
        assert_eq!(host_of("https://api.eu-pet.com/latest/"), "api.eu-pet.com");
        assert_eq!(host_of("http://127.0.0.1:4000/latest/"), "127.0.0.1");
        assert_eq!(host_of("api.petkt.com"), "api.petkt.com");
    }

    #[test]
    fn a_session_never_prints_its_id() {
        let session = Session::new("s3cr3t", "https://api.petkt.com/latest/", 1);
        assert!(!format!("{session:?}").contains("s3cr3t"));
    }
}
