//! Rows that only some cores have: options of the core and the lid of a console that folds.

use config_layers::ResolvedConfig;
use system_catalog::{NOSTYRA_N64, NOSTYRA_NDS};

use super::menu_labels::{footer_hint, option_value};
use super::menu_option_values::{OptionItem, OptionValues};
use super::menu_types::{MenuAction, NavEvent, RootItem, Screen, SlotSummary, SLOT_COUNT};
use super::pause_menu_state::PauseMenuState;
use super::pause_menu_state_tests::press;
use NavEvent::{Confirm, Down, Left, Right, Up};

fn menu(options: OptionValues) -> PauseMenuState {
    PauseMenuState::new(vec![SlotSummary::default(); SLOT_COUNT], options, 0)
}

fn options_of_the_n64() -> OptionValues {
    let mut config = ResolvedConfig::default();
    let pak = ("nostyra_n64_pak1".into(), "controller pak".into());
    config.core_options.extend([pak]);
    OptionValues::from_config(&config, None, None).with_core_options(NOSTYRA_N64.player_options)
}

#[test]
fn core_options_stand_between_the_settings_and_the_actions() {
    let mut m = menu(options_of_the_n64());
    let items = m.options().items();
    let at = items.iter().position(|i| matches!(i, OptionItem::Core(_)));
    assert_eq!(at, Some(4));
    assert_eq!(items[6], OptionItem::SaveForGame);
    assert_eq!(press(&mut m, &[Up, Up, Confirm]), None);
    assert_eq!(m.screen(), Screen::Options);
    press(&mut m, &[Down, Down, Down, Down]);
    let shown = |m: &PauseMenuState| option_value(items[4], m.options()).0.unwrap_or_default();
    assert_eq!(shown(&m), "< Memory card >", "as configured");
    assert!(
        footer_hint(&m).contains("next start"),
        "{}",
        footer_hint(&m)
    );
    let OptionItem::Core(pak) = items[4] else {
        unreachable!()
    };
    let set = |value| Some(MenuAction::SetCoreOption(pak, value));
    assert_eq!(m.handle(Right), set("rumble pak"));
    assert_eq!(shown(&m), "< Rumble >");
    assert_eq!(m.handle(Confirm), set("automatic"), "around the end");
    assert_eq!(m.handle(Left), set("rumble pak"));
}

#[test]
fn a_live_option_has_no_note() {
    let options = OptionValues::from_config(&ResolvedConfig::default(), None, None)
        .with_core_options(NOSTYRA_NDS.player_options);
    assert_eq!(options.row_note(options.items()[4]), None);
}

#[test]
fn only_a_console_that_folds_has_the_lid() {
    let mut m = menu(OptionValues::from_config(
        &ResolvedConfig::default(),
        None,
        None,
    ));
    assert!(!m.root_items().contains(&RootItem::Lid));
    for (closed, label) in [(false, "Close the lid"), (true, "Open the lid")] {
        m.set_lid(Some(closed));
        assert_eq!(m.root_row(RootItem::Lid), (label.into(), None, true));
    }
    let at = m.root_items().iter().position(|i| *i == RootItem::Lid);
    let mut presses = vec![Down; at.unwrap_or_default()];
    presses.push(Confirm);
    assert_eq!(press(&mut m, &presses), Some(MenuAction::ToggleLid));
    m.set_netplay(Some(("Host".into(), true)));
    assert!(!m.root_items().contains(&RootItem::Lid), "not online");
}
