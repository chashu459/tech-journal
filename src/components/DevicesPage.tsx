import { useState } from "react";
import { api } from "../lib/api";
import type { Device, NewDevice, UpdateDevice } from "../lib/types";
import EmptyState from "./EmptyState";

interface DevicesPageProps {
  devices: Device[];
  counts: Map<string, number>;
  onShowEntries: (deviceId: string) => void;
  onChanged: () => void;
  onSeeded: () => void;
}

function hardwareSummary(d: Device): string {
  if (d.hardware_info == null) return "—";
  if (typeof d.hardware_info === "object") {
    const entries = Object.entries(d.hardware_info as Record<string, unknown>);
    if (entries.length === 0) return "—";
    return entries.map(([k, v]) => `${k}: ${String(v)}`).join(" · ");
  }
  return String(d.hardware_info);
}

export default function DevicesPage({
  devices,
  counts,
  onShowEntries,
  onChanged,
  onSeeded,
}: DevicesPageProps) {
  const [editing, setEditing] = useState<Device | null>(null);
  const [showForm, setShowForm] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [seeding, setSeeding] = useState(false);

  async function registerCurrent() {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const d = await api.registerCurrentDevice();
      setNotice(`Registered “${d.nickname}” (${d.platform}).`);
      onChanged();
    } catch (e) {
      // On this Linux VM this is the expected outcome: the command only
      // supports macOS and Windows. The message says so.
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function retire(d: Device) {
    if (!window.confirm(`Retire “${d.nickname}”? Its history stays in the journal.`)) return;
    try {
      await api.retireDevice(d.id);
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function remove(d: Device) {
    if (
      !window.confirm(
        `Delete device “${d.nickname}”? Its journal entries are kept, with the device link removed.`,
      )
    ) {
      return;
    }
    try {
      await api.deleteDevice(d.id);
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function seed() {
    setSeeding(true);
    setError(null);
    try {
      await api.seedIcloud();
      onSeeded();
    } catch (e) {
      setError(String(e));
    } finally {
      setSeeding(false);
    }
  }

  return (
    <div>
      <div className="page-header">
        <div>
          <h2>Devices</h2>
          <p>The machines your journal entries refer to.</p>
        </div>
        <div className="btn-row">
          <button type="button" className="btn" onClick={registerCurrent} disabled={busy}>
            Register this Mac
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => {
              setEditing(null);
              setShowForm(true);
            }}
          >
            Add Device
          </button>
        </div>
      </div>

      {notice && <p className="status-line">{notice}</p>}
      {error && (
        <div className="error-box">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      {showForm && (
        <DeviceForm
          initial={editing}
          onCancel={() => {
            setShowForm(false);
            setEditing(null);
          }}
          onSaved={() => {
            setShowForm(false);
            setEditing(null);
            onChanged();
          }}
        />
      )}

      {devices.length === 0 && !showForm ? (
        <EmptyState
          title="No devices yet"
          body="Register the machine you are on, or add a device manually."
        />
      ) : (
        devices.map((d) => (
          <div key={d.id} className="device-card">
            <h4>{d.nickname}</h4>
            <p className="sub">
              {d.platform}
              {d.os_version ? ` · ${d.os_version}` : ""} · {d.status}
              {d.device_identifier ? ` · ${d.device_identifier}` : ""}
            </p>
            <p className="sub">Hardware: {hardwareSummary(d)}</p>
            <div className="meta-row">
              <span className="chip">
                {counts.get(d.id) ?? 0} {(counts.get(d.id) ?? 0) === 1 ? "entry" : "entries"}
              </span>
            </div>
            <div className="actions">
              <button type="button" className="btn" onClick={() => onShowEntries(d.id)}>
                View entries
              </button>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setEditing(d);
                  setShowForm(true);
                }}
              >
                Edit
              </button>
              {d.status !== "retired" && (
                <button type="button" className="btn" onClick={() => retire(d)}>
                  Retire
                </button>
              )}
              <button type="button" className="btn btn-danger" onClick={() => remove(d)}>
                Delete
              </button>
            </div>
          </div>
        ))
      )}

      {import.meta.env.DEV && (
        <div className="page-footer">
          <p>
            Development: the iCloud Photos example scenario can be seeded here too — it only
            runs on an empty database.
          </p>
          <button type="button" className="btn" onClick={seed} disabled={seeding}>
            {seeding ? "Seeding…" : "Seed example data (dev)"}
          </button>
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------ device form
function DeviceForm({
  initial,
  onCancel,
  onSaved,
}: {
  initial: Device | null;
  onCancel: () => void;
  onSaved: (d: Device) => void;
}) {
  const [nickname, setNickname] = useState(initial?.nickname ?? "");
  const [platform, setPlatform] = useState(initial?.platform ?? "macos");
  const [osVersion, setOsVersion] = useState(initial?.os_version ?? "");
  const [identifier, setIdentifier] = useState(initial?.device_identifier ?? "");
  const [hardwareJson, setHardwareJson] = useState(
    initial?.hardware_info != null ? JSON.stringify(initial.hardware_info, null, 2) : "",
  );
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (nickname.trim() === "") {
      setError("Nickname is required.");
      return;
    }
    let hardwareInfo: unknown = null;
    if (hardwareJson.trim() !== "") {
      try {
        hardwareInfo = JSON.parse(hardwareJson);
      } catch {
        setError("Hardware info must be valid JSON, e.g. {\"model\": \"MacBook Pro 14\"}.");
        return;
      }
    }
    setSaving(true);
    setError(null);
    try {
      if (initial) {
        const patch: UpdateDevice = {
          nickname: nickname.trim(),
          platform,
          os_version: osVersion.trim() === "" ? null : osVersion.trim(),
          hardware_info: hardwareInfo,
          device_identifier: identifier.trim() === "" ? null : identifier.trim(),
        };
        onSaved(await api.updateDevice(initial.id, patch));
      } else {
        const input: NewDevice = {
          nickname: nickname.trim(),
          platform,
          os_version: osVersion.trim() === "" ? null : osVersion.trim(),
          hardware_info: hardwareInfo,
          device_identifier: identifier.trim() === "" ? null : identifier.trim(),
          // Manual entries have no detected hostname: the raw
          // identifier is only set by registration (see
          // commands::register_current_device).
          raw_identifier: null,
          first_observed_at: null,
          last_observed_at: null,
          status: null,
        };
        onSaved(await api.createDevice(input));
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="device-form" onSubmit={submit}>
      <h3 style={{ margin: 0 }}>{initial ? "Edit device" : "Add device"}</h3>
      {error && (
        <div className="error-box">
          <p>{error}</p>
        </div>
      )}
      <div className="form-row">
        <div className="field">
          <label htmlFor="device-nickname">Nickname *</label>
          <input
            id="device-nickname"
            value={nickname}
            onChange={(e) => setNickname(e.target.value)}
            placeholder="e.g. MacBook Pro 14"
            autoFocus
          />
        </div>
        <div className="field">
          <label htmlFor="device-platform">Platform</label>
          <select id="device-platform" value={platform} onChange={(e) => setPlatform(e.target.value)}>
            <option value="macos">macOS</option>
            <option value="windows">Windows</option>
          </select>
        </div>
      </div>
      <div className="form-row">
        <div className="field">
          <label htmlFor="device-os">OS version</label>
          <input
            id="device-os"
            value={osVersion}
            onChange={(e) => setOsVersion(e.target.value)}
            placeholder="e.g. macOS 26.1"
          />
        </div>
        <div className="field">
          <label htmlFor="device-identifier">Device identifier (optional)</label>
          <input
            id="device-identifier"
            value={identifier}
            onChange={(e) => setIdentifier(e.target.value)}
            placeholder="Serial or label you use to recognise it"
          />
        </div>
      </div>
      <div className="field">
        <label htmlFor="device-hardware">Hardware info (JSON, optional)</label>
        <textarea
          id="device-hardware"
          value={hardwareJson}
          onChange={(e) => setHardwareJson(e.target.value)}
          placeholder={'{\n  "model": "MacBook Pro 14",\n  "chip": "M4 Pro"\n}'}
          spellCheck={false}
        />
        <span className="field-hint">
          Raw JSON — it is stored as-is and shown as key: value pairs. Leave blank for none.
        </span>
      </div>
      <div className="btn-row">
        <button type="submit" className="btn btn-primary" disabled={saving}>
          {saving ? "Saving…" : initial ? "Save changes" : "Add device"}
        </button>
        <button type="button" className="btn" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
