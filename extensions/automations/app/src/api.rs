//! The engine's methods, typed (`docs/specs/flows.md` §8).

use irori_flow_types::Flow;
use irori_flow_types::api::{
    ActiveRun, Backtest, FlowDetail, FlowSummary, Live, Problem, RunSummary, Saved, TestRequest,
    Timeline, VersionEntry,
};
use irori_flow_types::trace::{NearMiss, RunRecord};
use irori_types::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::bridge;

async fn call<T: DeserializeOwned>(method: &str, params: Value) -> Result<T, String> {
    bridge().rpc(method, params).await
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FileProblem {
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Listing {
    pub flows: Vec<FlowSummary>,
    #[serde(default)]
    pub file_problems: Vec<FileProblem>,
    /// Whether Home Assistant's devices are in this home, so flows say they are Irori's.
    #[serde(default)]
    pub home_assistant: bool,
}

/// One of Home Assistant's own automations, as the engine lists them for bringing over.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HaAutomation {
    pub entity_id: String,
    pub name: String,
    /// Whether it's switched on in Home Assistant.
    pub on: bool,
    /// Whether Home Assistant keeps a setup of it that can be read (one written in YAML without
    /// an `id` has none).
    #[serde(default)]
    pub readable: bool,
    /// The flow brought over from it, if it was.
    #[serde(default)]
    pub flow: Option<String>,
}

/// One of Home Assistant's automations Irori switched off, because its flow is on in Irori.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SwitchedOff {
    pub entity_id: String,
    pub name: String,
    /// The flow that's on in its place; absent when it's waiting to be switched back on.
    #[serde(default)]
    pub flow: Option<String>,
    /// Waiting to be switched back on: its flow is off or gone, Home Assistant hasn't yet.
    #[serde(default)]
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HaAutomations {
    pub automations: Vec<HaAutomation>,
    #[serde(default)]
    pub switched_off: Vec<SwitchedOff>,
}

/// Home Assistant's own automations, and those Irori switched off. Reading them changes
/// nothing in Home Assistant.
pub async fn ha_automations() -> Result<HaAutomations, String> {
    call("home_assistant.automations", json!({})).await
}

/// Switches one Irori switched off back on in Home Assistant, turning its flow off first.
pub async fn ha_restore(entity_id: &str) -> Result<Value, String> {
    call("home_assistant.restore", json!({ "entity_id": entity_id })).await
}

/// Takes one off the list without touching Home Assistant: for one switched on there by hand.
pub async fn ha_forget(entity_id: &str) -> Result<Value, String> {
    call("home_assistant.forget", json!({ "entity_id": entity_id })).await
}

/// Turns on a flow brought over from Home Assistant, once the owner read the warning: its
/// automation there is switched off first. The flow stays off if Home Assistant doesn't.
pub async fn enable_handing_over(id: &str) -> Result<Value, String> {
    call(
        "flows.enable",
        json!({ "id": id, "enabled": true, "hand_over": true }),
    )
    .await
}

/// What Home Assistant still has to do after a flow was turned off or deleted, if anything.
pub fn still_waiting(answer: &Value) -> Option<String> {
    answer["home_assistant_waiting"].as_str().map(str::to_owned)
}

/// Whether turning a flow off left its Home Assistant automation as it was, because Irori
/// hadn't switched it off: the owner had, or took it off the list.
pub fn left_alone(answer: &Value) -> bool {
    answer["home_assistant_switched_on"] == Value::Bool(false) && still_waiting(answer).is_none()
}

/// What bringing one over did: the flow it made (or had made before), or why it can't come
/// over, and then nothing was made.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BroughtOver {
    #[serde(default)]
    pub flow: Option<String>,
    #[serde(default)]
    pub already: bool,
    #[serde(default)]
    pub untranslatable: Vec<String>,
}

pub async fn bring_over(entity_id: &str) -> Result<BroughtOver, String> {
    call(
        "home_assistant.bring_over",
        json!({ "entity_id": entity_id }),
    )
    .await
}

pub async fn list() -> Result<Listing, String> {
    call("flows.list", json!({})).await
}

pub async fn get(id: &str) -> Result<FlowDetail, String> {
    call("flows.get", json!({ "id": id })).await
}

pub async fn validate(flow: &Flow) -> Result<Vec<Problem>, String> {
    call("flows.validate", json!({ "flow": flow })).await
}

pub async fn save(flow: &Flow) -> Result<Saved, String> {
    call("flows.save", json!({ "flow": flow })).await
}

pub async fn enable(id: &str, enabled: bool) -> Result<Value, String> {
    call("flows.enable", json!({ "id": id, "enabled": enabled })).await
}

pub async fn delete(id: &str) -> Result<Value, String> {
    call("flows.delete", json!({ "id": id })).await
}

pub async fn versions(id: &str) -> Result<Vec<VersionEntry>, String> {
    call("versions.list", json!({ "id": id })).await
}

pub async fn version(id: &str, version: &str) -> Result<VersionEntry, String> {
    call("versions.get", json!({ "id": id, "version": version })).await
}

pub async fn restore(id: &str, version: &str) -> Result<Saved, String> {
    call("versions.restore", json!({ "id": id, "version": version })).await
}

pub async fn runs(id: &str) -> Result<Vec<RunSummary>, String> {
    call("runs.list", json!({ "id": id })).await
}

pub async fn run(id: &str, run_id: &str) -> Result<RunRecord, String> {
    call("runs.get", json!({ "id": id, "run_id": run_id })).await
}

pub async fn active(id: &str) -> Result<Vec<ActiveRun>, String> {
    call("runs.active", json!({ "id": id })).await
}

pub async fn cancel(run_id: &str) -> Result<bool, String> {
    call("runs.cancel", json!({ "run_id": run_id })).await
}

pub async fn near_misses(id: &str) -> Result<Vec<NearMiss>, String> {
    call("nearmiss.list", json!({ "id": id })).await
}

pub async fn timeline(id: &str, from: Timestamp, to: Timestamp) -> Result<Timeline, String> {
    call("timeline", json!({ "id": id, "from": from, "to": to })).await
}

pub async fn test(request: &TestRequest) -> Result<RunRecord, String> {
    call(
        "test",
        serde_json::to_value(request).map_err(|e| e.to_string())?,
    )
    .await
}

/// How a test of this flow was last set up, as the page left it (`null` if never).
pub async fn test_settings(id: &str) -> Result<Value, String> {
    call("tests.get", json!({ "id": id })).await
}

pub async fn save_test_settings(id: &str, settings: &Value) -> Result<Value, String> {
    call("tests.save", json!({ "id": id, "settings": settings })).await
}

pub async fn backtest(id: &str, draft: Option<&Flow>) -> Result<Backtest, String> {
    call("backtest", json!({ "id": id, "flow": draft })).await
}

/// What happened in the flow since `after`, for the canvas to play (`None`: just start watching).
pub async fn live(id: &str, after: Option<Timestamp>) -> Result<Live, String> {
    call("live", json!({ "id": id, "after": after })).await
}
