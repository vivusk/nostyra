import { isMobile } from "../lib/platform-flags";
import { useEffect } from "react";
import { capabilities } from "../backend";
import { SettingsCategoryNav } from "../components/settings/settings-category-nav";
import { SettingsSection } from "../components/settings/settings-section-card";
import { SETTINGS_SECTIONS } from "../components/settings/settings-section-registry";
import { useCoreChoices } from "../hooks/use-core-choices";
import { useSetupState } from "../hooks/use-library-queries";
import { orderedSections, resolveSettingsCategory, settingsCategories } from "../lib/settings-categories";
import { useNavigation } from "../navigation/navigation-context";
import { readLastSettingsCategory, writeLastSettingsCategory } from "../navigation/settings-category-memory";
import { PageHeader } from "./page-header";

/** Settings: one category's sections at a time (Library, Gameplay, Online, App).
 *  The route's `category` picks it; otherwise the last one opened. */
export function SettingsPage() {
  const { route, navigate } = useNavigation();
  const { data: setup } = useSetupState();
  const { data: coreChoices } = useCoreChoices();
  // Still loading counts as "there is a choice": the remembered category must not be lost.
  const categories = settingsCategories(capabilities, isMobile(setup), coreChoices?.length === 0);
  const active = resolveSettingsCategory(
    route.page === "settings" ? route.category : null,
    readLastSettingsCategory(),
    categories,
  );
  const sections = orderedSections(
    categories.find((category) => category.id === active),
    route.page === "settings" ? route.section : undefined,
  );

  useEffect(() => writeLastSettingsCategory(active), [active]);

  return (
    <div className="@container flex flex-col gap-6 phone:gap-f21">
      <PageHeader title="Settings" />
      <div className="flex flex-col gap-6 phone:gap-f13 @3xl:flex-row @3xl:items-start">
        <SettingsCategoryNav
          categories={categories}
          active={active}
          // A new route makes ShellLayout scroll back to the top.
          onSelect={(id) => navigate({ page: "settings", category: id })}
        />
        <div className="flex min-w-0 max-w-3xl flex-1 flex-col gap-6 phone:gap-f13">
          {sections.map((id) => {
            const { title, Component } = SETTINGS_SECTIONS[id];
            return (
              <SettingsSection key={id} title={title}>
                <Component />
              </SettingsSection>
            );
          })}
        </div>
      </div>
    </div>
  );
}
