import type { SettingsCategory, SettingsCategoryId } from "../../lib/settings-categories";

interface SettingsCategoryNavProps {
  categories: SettingsCategory[];
  active: SettingsCategoryId;
  onSelect: (id: SettingsCategoryId) => void;
}

/** Settings categories: vertical list when the page container is wide (`@3xl`), wrapping row
 *  of tabs above the sections when narrow. Plain buttons with `aria-current`, like the main
 *  sidebar (no tablist arrow-key logic). */
export function SettingsCategoryNav({ categories, active, onSelect }: SettingsCategoryNavProps) {
  return (
    <nav
      aria-label="Settings categories"
      className="flex flex-row flex-wrap gap-2 phone:flex-nowrap phone:gap-1 phone:rounded-card phone:border phone:border-border phone:bg-surface phone:p-1 @3xl:sticky @3xl:top-0 @3xl:w-44 @3xl:shrink-0 @3xl:flex-col"
    >
      {categories.map((category) => {
        const isActive = category.id === active;
        return (
          <button
            key={category.id}
            type="button"
            aria-current={isActive ? "page" : undefined}
            onClick={() => onSelect(category.id)}
            className={`min-h-10 rounded-control border-0 px-3.5 text-left font-body text-sm font-medium phone:min-h-11 phone:min-w-0 phone:flex-auto phone:px-2 phone:text-center ${
              isActive ? "bg-nav-active text-white" : "cursor-pointer bg-transparent text-text-nav hover:bg-nav-hover hover:text-white"
            }`}
          >
            {category.label}
          </button>
        );
      })}
    </nav>
  );
}
