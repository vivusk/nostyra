// Features the web edition does not have (capability off in the UI): core
// download, RetroAchievements, logs / bug report, ROM deletion, reveal in the file manager,
// memory card import, moving the data folder, the update checker,
// Play online (netplay).
// Queries answer "nothing"; actions reject with the desktop-only message.
import { constant, desktopOnly, type CommandTable } from "../web-command-table";

export const desktopOnlyCommands: CommandTable = {
  get_core_status: constant({ installed: true, path: null, version: null, downloading: false }),
  download_core: desktopOnly,
  achievements_capabilities: constant({ hardcoreUi: false }),
  game_achievements: desktopOnly,
  ra_account: constant(null),
  ra_login: desktopOnly,
  ra_logout: constant(undefined),
  open_logs_folder: desktopOnly,
  create_bug_report: desktopOnly,
  delete_game_rom_paths: desktopOnly,
  delete_game: desktopOnly,
  reveal_rom_in_folder: desktopOnly,
  open_system_folder: desktopOnly,
  get_memory_cards: constant([]),
  import_memory_card: desktopOnly,
  check_data_folder: desktopOnly,
  change_data_folder: desktopOnly,
  take_installer_rom_folder: constant(null),
  // Update checker: the web edition is always the deployed build (null = no status).
  get_update_status: constant(null),
  check_for_updates: desktopOnly,
  set_update_check_enabled: desktopOnly,
  skip_update_version: desktopOnly,
  open_update_release_page: desktopOnly,
  // Play online: off on the web (capability `netplay`; the UI never calls these).
  netplay_host: desktopOnly,
  netplay_join: desktopOnly,
  netplay_room_status: desktopOnly,
  quit_session: desktopOnly,
  open_netplay_privacy: desktopOnly,
  open_privacy_policy: desktopOnly,
};
