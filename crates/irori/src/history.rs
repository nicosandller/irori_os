//! The last day of state changes, for the Devices page's per-entity table.
//!
//! The changes themselves live in `irori-recorder`, in the home's `irori.db`, so they are still
//! there after a restart. This module is the small front the server already had: it listens to
//! the core, asks the recorder for the last day when the page does, and for everything since a
//! timestamp when an engine does. An entity that leaves the home takes its history with it.

use std::collections::HashSet;
use std::path::Path;
#[cfg(test)]
use std::sync::Arc;

use irori_core::{Core, Event};
use irori_types::units::Conversion;
use irori_types::{Capabilities, Entity, EntityId, EntityState, StateClass, Timestamp};
use jiff::ToSpan as _;
use tokio::runtime::RuntimeFlavor;
use tokio::sync::broadcast;

/// How far back the page looks. The database keeps longer; the page asks for a day.
const PAGE_WINDOW_HOURS: i64 = 24;

/// The diary the page and the engines read.
#[derive(Clone, Debug)]
pub struct History {
    recorder: irori_recorder::Recorder,
    /// Holds a throwaway directory open for tests that do not name a file. Dropped with the
    /// last clone, which is after the recorder thread has stopped.
    #[cfg(test)]
    _kept: Option<Arc<tempfile::TempDir>>,
}

impl History {
    /// Opens the diary in `path` (the home's `irori.db`) and keeps `retention` of it.
    pub fn open(path: &Path, retention: irori_recorder::Retention) -> anyhow::Result<Self> {
        // The history tables are made by the file's migrations, like every other table.
        drop(crate::db::connect(path)?);
        Ok(Self {
            recorder: irori_recorder::Recorder::open_keeping(path, retention)?,
            #[cfg(test)]
            _kept: None,
        })
    }

    /// A diary in a directory that lives as long as this value does. For tests.
    #[cfg(test)]
    pub(crate) fn temporary() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory for history");
        let path = dir.path().join("irori.db");
        drop(crate::db::connect(&path).expect("a temporary database"));
        Self {
            recorder: irori_recorder::Recorder::open_keeping(
                &path,
                irori_recorder::Retention::default(),
            )
            .expect("a temporary recorder"),
            _kept: Some(Arc::new(dir)),
        }
    }

    /// Remembers a change that is kept as itself, not summarized. The recorder drops it if its
    /// queue is full, rather than making the event loop wait.
    pub fn record(&self, entity_id: EntityId, state: EntityState) {
        self.record_with(entity_id, state, None);
    }

    /// [`Self::record`] for a sensor that measures or counts. `class` is what earns the
    /// five-minute and hourly summaries; without one, the change is kept as itself.
    pub fn record_with(&self, entity_id: EntityId, state: EntityState, class: Option<StateClass>) {
        debug_assert_eq!(entity_id, state.entity_id);
        self.recorder.append_with(state, class);
    }

    /// Converts what's stored for an entity whose device speaks another unit than the model
    /// keeps, the first time it's asked and never again ([`irori_recorder::Recorder::convert_once`]).
    pub fn convert_once(&self, entity_id: &EntityId, conversion: Conversion, before: Timestamp) {
        self.recorder.convert_once(
            entity_id,
            conversion.native_unit(),
            conversion.linear(),
            before,
        );
    }

    /// Marks a sensor for summaries before its next change, so history already on disk can be
    /// rolled up. The first class is the one that sticks.
    pub fn notice(&self, entity_id: &EntityId, class: StateClass) {
        self.recorder.notice(entity_id, class);
    }

    /// Changes how long history is kept, on the running recorder. The wait is the same as a
    /// read: a compile of the window about to be deleted must not hold a runtime worker.
    pub fn configure(&self, retention: irori_recorder::Retention) -> bool {
        let recorder = self.recorder.clone();
        off_the_runtime(move || recorder.configure(retention))
    }

    /// Hourly summaries from `since`, oldest first. Empty for an entity that is not summarized,
    /// and for a range that has no finished hour yet.
    pub fn summaries(
        &self,
        entity_id: &EntityId,
        since: Timestamp,
    ) -> Vec<irori_recorder::SummaryPoint> {
        let recorder = self.recorder.clone();
        let entity_id = entity_id.clone();
        off_the_runtime(move || recorder.summaries(&entity_id, since))
    }

    /// Drops everything recorded for an entity: it has left the home, and a device removed from
    /// the home takes its history with it (`docs/specs/config.md` §3.2). Were it added again, its
    /// table starts from then.
    pub fn forget(&self, entity_id: &EntityId) {
        self.recorder.forget(entity_id);
    }

    /// Changes from the last day, oldest first. Empty when the entity has not changed in that
    /// day, including when the database has older rows the page does not ask for.
    /// `truncated` says the oldest of the day were left out, past [`irori_recorder::MAX_RETURNED`].
    pub fn last_day(&self, entity_id: &EntityId) -> irori_recorder::Changes {
        let recorder = self.recorder.clone();
        let entity_id = entity_id.clone();
        off_the_runtime(move || recorder.changes_since(&entity_id, day_ago()))
    }

    /// How many state changes were dropped since this start because the recorder was behind.
    pub fn dropped(&self) -> u64 {
        self.recorder.dropped()
    }

    /// Whether the database can be read and the last write succeeded.
    pub fn check(&self) -> bool {
        let recorder = self.recorder.clone();
        off_the_runtime(move || recorder.check())
    }
}

impl irori_core::HistorySource for History {
    fn changes(&self, entity_id: &EntityId, since: Timestamp) -> Vec<EntityState> {
        let recorder = self.recorder.clone();
        let entity_id = entity_id.clone();
        off_the_runtime(move || recorder.since(&entity_id, since))
    }

    fn began(&self, entity_id: &EntityId, hourly: bool) -> Option<Timestamp> {
        let recorder = self.recorder.clone();
        let entity_id = entity_id.clone();
        off_the_runtime(move || recorder.began(&entity_id, hourly))
    }

    fn forget(&self, entity_id: &EntityId) {
        self.recorder.forget(entity_id);
    }
}

/// A history read waits on the writer thread. On the multi-thread runtime that wait must not
/// keep a worker, or a backed-up diary stalls the task that feeds it. A current-thread runtime
/// (the tests) has nowhere else to run the wait, and the writer does not need that runtime.
fn off_the_runtime<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

/// The statistic class of a sensor that measures or counts. Anything else is kept as raw
/// changes only.
fn class_of(entity: &Entity) -> Option<StateClass> {
    match &entity.capabilities {
        Capabilities::Sensor(sensor) => match sensor.state_class {
            Some(
                class @ (StateClass::Measurement | StateClass::Total | StateClass::TotalIncreasing),
            ) => Some(class),
            _ => None,
        },
        _ => None,
    }
}

/// How a state's value was converted from what its device says, when its protocol says it was:
/// a temperature kept in °C from a sensor or a setting that speaks °F.
fn conversion_of(core: &Core, state: &EntityState) -> Option<Conversion> {
    let unit = state
        .attributes
        .iter()
        .find(|(key, _)| key.as_str() == Conversion::NATIVE_UNIT)
        .and_then(|(_, unit)| unit.as_str())?;
    let class = match core.entity(&state.entity_id)?.capabilities {
        Capabilities::Sensor(sensor) => sensor.device_class,
        Capabilities::Number(number) => number.device_class,
        _ => None,
    };
    Conversion::of(class, Some(unit))
}

fn class_in(core: &Core, entity_id: &EntityId) -> Option<StateClass> {
    core.entity(entity_id).as_ref().and_then(class_of)
}

pub(crate) fn day_ago() -> Timestamp {
    Timestamp::from_jiff(
        jiff::Timestamp::now()
            .checked_sub(PAGE_WINDOW_HOURS.hours())
            .expect("a day ago is a representable timestamp"),
    )
}

/// The attribute a button's history row has: it was pressed. Nothing else a button's history
/// holds has it, and a button has no state of its own to be mistaken for.
pub const PRESSED: &str = "pressed";

/// A press, as a row of the button's history.
fn pressed(entity_id: EntityId, context: irori_types::Context) -> EntityState {
    let now = Timestamp::from_jiff(jiff::Timestamp::now());
    let mut attributes = irori_types::Attributes::new();
    if let Ok(key) = irori_types::AttributeKey::try_from(PRESSED) {
        attributes.insert(key, serde_json::Value::Bool(true));
    }
    EntityState {
        entity_id,
        availability: irori_types::Availability::Available,
        state: None,
        attributes,
        last_changed: now,
        last_updated: now,
        last_reported: now,
        context,
    }
}

/// Feeds [`History`] from the core's events, for the life of the server. The channel closing is
/// the runtime shutting down. A listener that falls behind skips ahead to now: a missed change
/// is a gap, which is better than grinding through the backlog. Falling behind never deletes
/// anything: at startup the home is still filling in, so "not in the home right now" is not
/// "removed". A removal does not depend on this task: the core tells history directly as the
/// entity leaves (`HistorySource::forget`). The `EntityRemoved` here is a second pass, which
/// also clears a change for that entity that was still on the bus when it was removed.
pub async fn record(core: Core, history: History, mut events: broadcast::Receiver<Event>) {
    // Entities whose stored readings have been asked to be converted since Irori started. The
    // recorder remembers for good; this only saves asking it with every reading.
    let mut converted: HashSet<EntityId> = HashSet::new();
    loop {
        match events.recv().await {
            Ok(Event::StateChanged {
                entity_id,
                new_state,
                ..
            }) => {
                // Readings kept before Irori converted this sensor are in its device's unit.
                // They're converted before the first reading in the model's unit joins them.
                if !converted.contains(&entity_id)
                    && let Some(conversion) = conversion_of(&core, &new_state)
                {
                    history.convert_once(&entity_id, conversion, new_state.last_updated);
                    converted.insert(entity_id.clone());
                }
                match class_in(&core, &entity_id) {
                    Some(class) => history.record_with(entity_id, *new_state, Some(class)),
                    None => history.record(entity_id, *new_state),
                }
            }
            Ok(Event::EntityAdded { entity } | Event::EntityUpdated { entity }) => {
                if let Some(class) = class_of(&entity) {
                    history.notice(&entity.id, class);
                }
            }
            Ok(Event::EntityRemoved { entity_id }) => history.forget(&entity_id),
            // A button has no state to keep, so each press is kept as a row of its own: when,
            // and who asked (its context). Pages draw its day from these.
            Ok(Event::ServiceCalled {
                entity_id,
                service:
                    irori_types::ServiceName::ButtonPress | irori_types::ServiceName::SceneTurnOn,
                context,
            }) => history.record(entity_id.clone(), pressed(entity_id, context)),
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                tracing::warn!(missed, "history fell behind; {missed} events missed");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use irori_core::HistorySource as _;
    use irori_types::{Availability, Context, Origin, State, SwitchState};

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a valid timestamp")
    }

    fn now() -> Timestamp {
        Timestamp::from_jiff(jiff::Timestamp::now())
    }

    /// The core tells Irori's own history was cut by its length: the recorder's cut and the
    /// most a joined answer holds must be the same number.
    #[test]
    fn the_recorder_cuts_where_borrowed_history_does() {
        assert_eq!(
            irori_recorder::MAX_RETURNED,
            irori_protocol::history::MAX_PAST_CHANGES
        );
    }

    fn later(base: Timestamp, millis: i64) -> Timestamp {
        Timestamp::from_jiff(
            base.as_jiff()
                .checked_add(millis.milliseconds())
                .expect("the test timestamp stays in range"),
        )
    }

    fn state(name: &str, on: bool, at: Timestamp) -> EntityState {
        EntityState {
            entity_id: name.parse().expect("a valid entity id"),
            availability: Availability::Available,
            state: Some(State::Switch(SwitchState { on })),
            attributes: Default::default(),
            last_changed: at,
            last_updated: at,
            last_reported: at,
            context: Context {
                id: "01K5B2Q9A1B2C3D4E5F6G7H8J9"
                    .parse()
                    .expect("a valid context id"),
                parent_id: None,
                origin: Origin::System,
            },
        }
    }

    fn plug() -> EntityId {
        "switch.plug".parse().expect("a valid entity id")
    }

    #[test]
    fn changes_come_back_oldest_first() {
        let history = History::temporary();
        let first = now();
        history.record(plug(), state("switch.plug", true, first));
        history.record(plug(), state("switch.plug", false, later(first, 1)));
        let seen = history.last_day(&plug()).states;
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].state, Some(State::Switch(SwitchState { on: true })));
        assert_eq!(
            seen[1].state,
            Some(State::Switch(SwitchState { on: false }))
        );
    }

    #[test]
    fn an_entitys_history_is_its_own() {
        let history = History::temporary();
        let when = now();
        history.record(plug(), state("switch.plug", true, when));
        history.record(
            "switch.other".parse().expect("a valid entity id"),
            state("switch.other", false, later(when, 1)),
        );
        assert_eq!(history.last_day(&plug()).states.len(), 1);
    }

    #[test]
    fn unknown_entities_have_no_history() {
        let history = History::temporary();
        history.record(plug(), state("switch.plug", true, now()));
        assert!(
            history
                .last_day(&"switch.somewhere_else".parse().expect("a valid entity id"))
                .states
                .is_empty()
        );
    }

    #[test]
    fn the_page_asks_for_a_day_and_an_engine_can_ask_for_longer() {
        let history = History::temporary();
        let three_days_ago = Timestamp::from_jiff(
            jiff::Timestamp::now()
                .checked_sub((3 * PAGE_WINDOW_HOURS).hours())
                .expect("three days ago is in range"),
        );
        history.record(plug(), state("switch.plug", true, three_days_ago));
        history.record(plug(), state("switch.plug", false, now()));
        assert_eq!(
            history.last_day(&plug()).states.len(),
            1,
            "the page is the last day"
        );
        assert_eq!(
            history.changes(&plug(), at("2020-01-01T00:00:00Z")).len(),
            2,
            "an engine's since reaches the older row the page does not show"
        );
    }

    #[test]
    fn a_change_is_still_there_after_the_file_is_reopened() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("irori.db");
        let when = now();
        {
            let history = History::open(&path, irori_recorder::Retention::default())
                .expect("the diary opens");
            history.record(plug(), state("switch.plug", true, when));
            assert_eq!(history.last_day(&plug()).states.len(), 1);
        }
        let history =
            History::open(&path, irori_recorder::Retention::default()).expect("the diary reopens");
        let seen = history.last_day(&plug()).states;
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].last_updated, when);
        assert!(history.check());
    }

    /// At startup the home is still empty while a burst of events can overflow the bus. Falling
    /// behind then must not read "not in the home" as "removed" and delete everything.
    #[tokio::test]
    async fn falling_behind_keeps_the_history_already_recorded() {
        let history = History::temporary();
        let earlier = now();
        history.record(plug(), state("switch.plug", true, earlier));
        let core = Core::new(Arc::new(irori_core::SystemClock));
        assert!(core.entities().is_empty(), "the home has not filled in yet");
        let (sender, events) = broadcast::channel(2);
        for index in 0..5 {
            let new_state = state("switch.other", index % 2 == 0, later(earlier, index + 1));
            sender
                .send(Event::StateChanged {
                    entity_id: new_state.entity_id.clone(),
                    old_state: None,
                    new_state: Box::new(new_state),
                })
                .expect("the receiver is still open");
        }
        drop(sender);
        // The first receive is the lag; the close then ends the task.
        record(core, history.clone(), events).await;
        let kept = history.changes(&plug(), at("1970-01-01T00:00:00Z"));
        assert_eq!(kept.len(), 1, "the row from before the lag is still there");
        assert_eq!(kept[0].last_updated, earlier);
        // The channel kept its last two events; the task carried on and recorded them.
        let other: EntityId = "switch.other".parse().expect("a valid entity id");
        let after = history.changes(&other, at("1970-01-01T00:00:00Z"));
        assert_eq!(after.len(), 2, "the changes after the lag are recorded");
        assert_eq!(after[0].last_updated, later(earlier, 4));
    }
}
