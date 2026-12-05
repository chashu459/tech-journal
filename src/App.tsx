import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

// Minimal development interface for Milestone 1. Its only job is to prove
// the Rust backend works through Tauri commands. No styling polish, no
// direct database access from the frontend — everything goes via invoke().

interface AppInfo {
  db_path: string;
  schema_version: number;
  app_data_dir: string;
}

interface Device {
  id: string;
  nickname: string;
  platform: string;
  os_version: string | null;
  status: string;
}

interface JournalEntry {
  id: string;
  device_id: string | null;
  title: string;
  entry_type: string;
  status: string;
  occurred_at: string | null;
}

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [entries, setEntries] = useState<JournalEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [deviceName, setDeviceName] = useState("");
  const [devicePlatform, setDevicePlatform] = useState("macos");
  const [entryTitle, setEntryTitle] = useState("");
  const [entryType, setEntryType] = useState("note");
  const [query, setQuery] = useState("");
  const [searchResults, setSearchResults] = useState<JournalEntry[] | null>(null);

  async function refresh() {
    try {
      setError(null);
      setInfo(await invoke<AppInfo>("app_info"));
      setDevices(await invoke<Device[]>("list_devices"));
      setEntries(await invoke<JournalEntry[]>("list_journal_entries"));
    } catch (e) {
      setError(String(e));
    }
  }

  useEffect(() => {
    refresh();
  }, []);

  async function createDevice() {
    if (!deviceName.trim()) return;
    try {
      await invoke("create_device", {
        input: {
          nickname: deviceName.trim(),
          platform: devicePlatform,
          os_version: null,
          hardware_info: null,
          device_identifier: null,
          first_observed_at: null,
          last_observed_at: null,
          status: null,
        },
      });
      setDeviceName("");
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  }

  async function createEntry() {
    if (!entryTitle.trim()) return;
    try {
      await invoke("create_journal_entry", {
        input: {
          device_id: null,
          title: entryTitle.trim(),
          entry_type: entryType,
          description: null,
          reason: null,
          procedure: null,
          outcome: null,
          source: null,
          status: null,
          occurred_at: null,
        },
      });
      setEntryTitle("");
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  }

  async function search() {
    try {
      setSearchResults(await invoke<JournalEntry[]>("search_journal_entries", { query }));
    } catch (e) {
      setError(String(e));
    }
  }

  async function seed() {
    try {
      await invoke("seed_icloud_scenario");
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <main style={{ fontFamily: "system-ui, sans-serif", maxWidth: 800, margin: "0 auto", padding: 24 }}>
      <h1>TechJournal — dev interface</h1>
      <p>Local-first only. No network, no telemetry. All data lives in SQLite via the Rust backend.</p>
      {error && <p style={{ color: "red" }}>Error: {error}</p>}
      {info && (
        <section>
          <h2>App info</h2>
          <p>Database: <code>{info.db_path}</code></p>
          <p>Schema version: {info.schema_version}</p>
          <p>Data dir: <code>{info.app_data_dir}</code></p>
        </section>
      )}

      <section>
        <h2>Devices ({devices.length})</h2>
        <ul>
          {devices.map((d) => (
            <li key={d.id}>{d.nickname} — {d.platform} ({d.status})</li>
          ))}
        </ul>
        <input value={deviceName} onChange={(e) => setDeviceName(e.target.value)} placeholder="Device nickname" />
        <select value={devicePlatform} onChange={(e) => setDevicePlatform(e.target.value)}>
          <option value="macos">macOS</option>
          <option value="windows">Windows</option>
        </select>
        <button onClick={createDevice}>Add device</button>
      </section>

      <section>
        <h2>Journal entries ({entries.length})</h2>
        <ul>
          {entries.map((e) => (
            <li key={e.id}>{e.title} — {e.entry_type} ({e.status})</li>
          ))}
        </ul>
        <input value={entryTitle} onChange={(e) => setEntryTitle(e.target.value)} placeholder="Entry title" />
        <input value={entryType} onChange={(e) => setEntryType(e.target.value)} placeholder="Type (e.g. note)" />
        <button onClick={createEntry}>Add entry</button>
      </section>

      <section>
        <h2>Search (FTS5)</h2>
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search entries…" />
        <button onClick={search}>Search</button>
        {searchResults !== null && (
          <ul>
            {searchResults.map((e) => (
              <li key={e.id}>{e.title}</li>
            ))}
            {searchResults.length === 0 && <li>No matches.</li>}
          </ul>
        )}
      </section>

      <section>
        <h2>Seed data (dev only)</h2>
        <p>Seeds the iCloud Photos / directory-junction scenario. Refuses to run unless the database is empty.</p>
        <button onClick={seed}>Seed iCloud scenario</button>
      </section>
    </main>
  );
}
