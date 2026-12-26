//! Options of the core that change while it runs: the rows of the pause menu
//! (`CoreSpec::player_options`) and the lid of a console that folds (`CoreSpec::lid`).

use config_layers::CoreOptions;

use super::EmulationApp;
use crate::runner_core_options::player_value;

impl EmulationApp<'_> {
    /// Tells the core about its live options that differ from `old`. The others count from
    /// the next start.
    pub(super) fn apply_core_options(&mut self, old: &CoreOptions) {
        for option in self.core.player_options.iter().filter(|o| o.live) {
            let value = player_value(option, &self.config.core_options);
            if value != player_value(option, old) {
                self.session.set_core_option(option.key, value);
            }
        }
    }

    /// Folds or opens the console, for a core that knows a lid. A game that sleeps while it
    /// is folded shows that by itself.
    pub(super) fn toggle_lid(&mut self) {
        let Some(lid) = self.core.lid else {
            return;
        };
        self.lid_closed = !self.lid_closed;
        self.session
            .set_core_option(lid.key, lid.value(self.lid_closed));
        tracing::info!(closed = self.lid_closed, "lid");
        let status = if self.lid_closed {
            "Lid closed"
        } else {
            "Lid open"
        };
        self.show_status(status.to_string(), status.to_string());
    }
}
