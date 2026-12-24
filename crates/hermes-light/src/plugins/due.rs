//! What waits for a restart on the server, for each agent. The app does not see a restart that someone else makes, so
//! a line stays until something proves it or the user says so.

use super::cut;
use crate::i18n::{t, ta};
use hermes_client::plugins::Plugin;
use std::collections::BTreeMap;

/// An agent, and one of its plugins or the source of an install.
pub type Slot = (String, String);

/// What a restart of the gateway would do with a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Load it: the running gateway could not.
    Start,
    /// End it: a gateway cannot unload what it once loaded.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub name: String,
    pub gateway: Option<Wait>,
    /// The process that this app talks to lacks packages of the plugin. Nobody can restart it from here.
    pub backend: bool,
    /// Packages that are loaded only when a process starts.
    pub missing: Vec<String>,
}

impl Due {
    /// Whether it still holds for the plugin as the list has it now.
    fn holds(&self, plugin: Option<&Plugin>) -> bool {
        plugin.is_some_and(Plugin::is_enabled) == (self.gateway != Some(Wait::Stop))
    }

    /// What a restart is needed for.
    pub fn text(&self) -> String {
        if self.gateway == Some(Wait::Stop) {
            return t("plug.still_runs").into();
        }
        let place = match (self.gateway, self.backend) {
            (Some(_), true) => "plug.the_both",
            (None, true) => "plug.the_backend",
            (_, false) => "plug.the_gateway",
        };
        let text = ta("plug.restart_needed", t(place));
        if self.missing.is_empty() {
            return text;
        }
        format!("{text} {}", ta("plug.restart_loads", cut(&self.missing).join(", ")))
    }
}

#[derive(Default)]
pub struct AllDue {
    slots: BTreeMap<Slot, Due>,
    /// Names the run of the process that the app talks to.
    run: Option<String>,
}

impl AllDue {
    pub fn get(&self, slot: &Slot) -> Option<&Due> {
        self.slots.get(slot)
    }

    pub fn set(&mut self, slot: Slot, due: Option<Due>) {
        match due {
            Some(due) => drop(self.slots.insert(slot, due)),
            None => drop(self.slots.remove(&slot)),
        }
    }

    pub fn of<'a>(&'a self, profile: &'a str) -> impl Iterator<Item = &'a Due> {
        self.slots.iter().filter(move |((owner, _), _)| owner == profile).map(|(_, due)| due)
    }

    /// The list of an agent as it is now: a plugin can be switched somewhere else.
    pub fn follow(&mut self, profile: &str, plugins: &[Plugin]) {
        self.slots.retain(|(owner, id), due| owner != profile || due.holds(plugins.iter().find(|p| p.id() == id)));
    }

    /// The gateway of these agents has started anew. Gives back what changed.
    pub fn gateway_restarted(&mut self, profiles: &[String]) -> Vec<Slot> {
        self.change(|owner, due| profiles.contains(owner) && due.gateway.take().is_some())
    }

    /// The process that the app talks to names its run in every greeting. Another name proves that it started anew.
    pub fn greeted(&mut self, run: &str) -> Vec<Slot> {
        let before = self.run.replace(run.to_owned());
        if before.is_none_or(|before| before == run) {
            return Vec::new();
        }
        self.change(|_, due| std::mem::take(&mut due.backend))
    }

    fn change(&mut self, mut change: impl FnMut(&String, &mut Due) -> bool) -> Vec<Slot> {
        let mut changed = Vec::new();
        self.slots.retain(|slot, due| {
            if change(&slot.0, due) {
                changed.push(slot.clone());
            }
            due.gateway.is_some() || due.backend
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_client::plugins::Status;
    use std::prelude::v1::test;

    fn due(gateway: Option<Wait>, backend: bool) -> Due {
        Due { name: "a".into(), gateway, backend, missing: vec![] }
    }

    fn slot(agent: &str, id: &str) -> Slot {
        (agent.into(), id.into())
    }

    #[test]
    fn what_is_switched_off_runs_until_a_restart() {
        let on = Plugin { status: Status::Enabled, ..Plugin::default() };
        let off = Plugin::default();
        let (start, stop) = (due(Some(Wait::Start), false), due(Some(Wait::Stop), false));
        assert!(stop.holds(Some(&off)) && !stop.holds(Some(&on)));
        assert!(start.holds(Some(&on)) && !start.holds(Some(&off)));
        assert!(due(None, true).holds(Some(&on)) && !due(None, true).holds(Some(&off)));
        // Uninstalled: its files are gone, its code is not.
        assert!(stop.holds(None) && !start.holds(None));
    }

    #[test]
    fn a_line_stays_until_its_process_has_started_anew() {
        let mut all = AllDue::default();
        assert!(all.greeted("one").is_empty());
        all.set(slot("home", "both"), Some(due(Some(Wait::Start), true)));
        all.set(slot("home", "backend"), Some(due(None, true)));
        all.set(slot("work", "gateway"), Some(due(Some(Wait::Stop), false)));

        // The connection came back to the same process, which has loaded nothing new.
        assert!(all.greeted("one").is_empty());
        assert_eq!((all.of("home").count(), all.of("work").count()), (2, 1));

        // The gateway of one agent restarts. The other process still lacks the packages.
        assert_eq!(all.gateway_restarted(&["home".into()]), [slot("home", "both")]);
        assert_eq!(all.get(&slot("home", "both")), Some(&due(None, true)));
        assert_eq!(all.of("work").count(), 1);

        assert_eq!(all.greeted("two"), [slot("home", "backend"), slot("home", "both")]);
        assert_eq!((all.of("home").count(), all.of("work").count()), (0, 1));
    }

    #[test]
    fn a_line_names_what_has_to_start_anew() {
        crate::i18n::set_language(crate::i18n::Language::English);
        assert_eq!(due(Some(Wait::Start), false).text(), "Works only after a restart of the gateway.");
        let both = Due { missing: vec!["plantlib".into()], ..due(Some(Wait::Start), true) };
        assert_eq!(
            both.text(),
            "Works only after a restart of the gateway and the Hermes process that this app talks to. \
             These packages are loaded then: plantlib"
        );
        assert!(due(Some(Wait::Stop), false).text().contains("runs on"));
    }
}
