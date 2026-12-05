import { useState } from "react";
import { api } from "../lib/api";
import type { Device, ExperimentSession, NewExperimentSession } from "../lib/types";

interface SessionEditorProps {
  /** Null for a new session; the existing session when editing. */
  initial: ExperimentSession | null;
  devices: Device[];
  onSaved: (session: ExperimentSession) => void;
  onCancel: () => void;
}

/**
 * Straightforward create/edit form: title, description, primary
 * device. Nothing else is editable here — status and outcome are
 * lifecycle actions on the detail view, not form fields, so closing
 * a session is a deliberate choice with its own interaction.
 */
export default function SessionEditor({ initial, devices, onSaved, onCancel }: SessionEditorProps) {
  const [title, setTitle] = useState(initial?.title ?? "");
  const [description, setDescription] = useState(initial?.description ?? "");
  const [deviceId, setDeviceId] = useState(initial?.device_id ?? "");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function save() {
    if (title.trim() === "") {
      setError("Title is required.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      let saved: ExperimentSession;
      if (initial === null) {
        const input: NewExperimentSession = {
          device_id: deviceId === "" ? null : deviceId,
          title: title.trim(),
          objective: null,
          description: description.trim() === "" ? null : description.trim(),
          status: null,
          started_at: null,
          completed_at: null,
          outcome: null,
        };
        saved = await api.createSession(input);
      } else {
        saved = await api.updateSession(initial.id, {
          title: title.trim(),
          description: description.trim() === "" ? "" : description.trim(),
          ...(deviceId === "" ? { clear_device_id: true } : { device_id: deviceId }),
        });
      }
      onSaved(saved);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="quick-entry-card">
      <form
        className="quick-entry-form"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <h2>{initial ? "Edit session" : "New session"}</h2>
        <p className="card-subtitle">
          {initial
            ? "Title, description, and primary device. Status and outcome are changed from the session view."
            : "What are you trying to accomplish? Entries can be added once the session exists."}
        </p>

        {error && (
          <div className="error-box">
            <p>{error}</p>
            <button type="button" className="btn" onClick={() => setError(null)}>
              Dismiss
            </button>
          </div>
        )}

        <div className="qe-field">
          <label htmlFor="session-title">Title</label>
          <input
            id="session-title"
            className="title-input"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="e.g. Troubleshoot OMV storage issue"
            autoFocus
          />
        </div>

        <div className="qe-field">
          <label htmlFor="session-description">Description</label>
          <textarea
            id="session-description"
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="What are you trying to accomplish?"
            rows={3}
          />
        </div>

        <div className="qe-field">
          <label htmlFor="session-device">Primary device</label>
          <select id="session-device" value={deviceId} onChange={(e) => setDeviceId(e.target.value)}>
            <option value="">No primary device</option>
            {devices.map((d) => (
              <option key={d.id} value={d.id}>
                {d.nickname} ({d.platform})
              </option>
            ))}
          </select>
          <span className="field-hint">
            The primary device is the main machine for this work — entries in the session can
            still belong to other devices.
          </span>
        </div>

        <div className="qe-actions">
          <div className="btn-row">
            <button type="button" className="btn btn-quiet" onClick={onCancel}>
              Cancel
            </button>
          </div>
          <button type="submit" className="btn-save-entry" disabled={saving || title.trim() === ""}>
            {saving ? "Saving…" : initial ? "Save changes" : "Create session"}
          </button>
        </div>
      </form>
    </div>
  );
}
