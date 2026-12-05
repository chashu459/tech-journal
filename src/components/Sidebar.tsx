import type { Device } from "../lib/types";

export type Section =
  | "journal"
  | "devices"
  | "experiments"
  | "activity"
  | "configurations"
  | "software"
  | "knowledge"
  | "settings";

export const SECTION_LABELS: Record<Section, string> = {
  journal: "Journal",
  devices: "Devices",
  experiments: "Experiments",
  activity: "Activity",
  configurations: "Configurations",
  software: "Software",
  knowledge: "Knowledge",
  settings: "Settings",
};

interface SidebarProps {
  section: Section;
  onNavigate: (section: Section) => void;
  onNewEntry: () => void;
  devices: Device[];
  deviceFilter: string;
  onDeviceFilter: (deviceId: string) => void;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  dbPath: string;
  /** True when command collection is enabled and not paused. */
  collectionActive: boolean;
}

const WORKING: Section[] = ["journal", "experiments", "devices", "activity", "settings"];
const PLACEHOLDERS: Section[] = ["configurations", "software", "knowledge"];

export default function Sidebar({
  section,
  onNavigate,
  onNewEntry,
  devices,
  deviceFilter,
  onDeviceFilter,
  theme,
  onToggleTheme,
  dbPath,
  collectionActive,
}: SidebarProps) {
  return (
    <aside className="sidebar">
      <h1>
        Tech<span>Journal</span>
      </h1>
      <button type="button" className="new-entry-btn" onClick={onNewEntry}>
        + New Entry
      </button>
      <nav className="nav" aria-label="Sections">
        <div className="nav-label">Journal</div>
        {WORKING.map((s) => (
          <button
            key={s}
            type="button"
            className={`nav-item${section === s ? " active" : ""}`}
            onClick={() => onNavigate(s)}
            aria-current={section === s ? "page" : undefined}
          >
            {SECTION_LABELS[s]}
            {s === "activity" && collectionActive && (
              <span className="collecting-dot" title="Command collection is active" />
            )}
          </button>
        ))}
        <div className="nav-label">Later milestones</div>
        {PLACEHOLDERS.map((s) => (
          <button
            key={s}
            type="button"
            className={`nav-item${section === s ? " active" : ""}`}
            onClick={() => onNavigate(s)}
            aria-current={section === s ? "page" : undefined}
          >
            {SECTION_LABELS[s]}
          </button>
        ))}
      </nav>
      <div className="device-filter">
        <label htmlFor="sidebar-device-filter">Device filter</label>
        <select
          id="sidebar-device-filter"
          value={deviceFilter}
          onChange={(e) => onDeviceFilter(e.target.value)}
        >
          <option value="">All Devices</option>
          {devices.map((d) => (
            <option key={d.id} value={d.id}>
              {d.nickname}
            </option>
          ))}
        </select>
      </div>
      <div className="sidebar-footer">
        <button type="button" className="theme-toggle" onClick={onToggleTheme}>
          Theme: {theme === "dark" ? "Dark — switch to Light" : "Light — switch to Dark"}
        </button>
        {dbPath && <div className="db-path">{dbPath}</div>}
      </div>
    </aside>
  );
}
