import { useState } from "react";

interface TagInputProps {
  tags: string[];
  onChange: (tags: string[]) => void;
  /** Tags already used elsewhere, offered as suggestions. */
  suggestions?: string[];
}

/**
 * Free-form tag editor: type a tag and press Enter or comma to add it.
 * Tags are plain strings; the backend creates any that do not exist yet
 * when the entry is saved.
 */
export default function TagInput({ tags, onChange, suggestions = [] }: TagInputProps) {
  const [draft, setDraft] = useState("");

  function addTag(raw: string) {
    const name = raw.trim().replace(/,$/, "").trim();
    if (!name) return;
    if (!tags.some((t) => t.toLowerCase() === name.toLowerCase())) {
      onChange([...tags, name]);
    }
    setDraft("");
  }

  function removeTag(name: string) {
    onChange(tags.filter((t) => t !== name));
  }

  const unusedSuggestions = suggestions.filter(
    (s) => !tags.some((t) => t.toLowerCase() === s.toLowerCase()),
  );

  return (
    <div>
      <div className="tag-input-row">
        {tags.map((t) => (
          <span key={t} className="tag-pill">
            {t}
            <button type="button" aria-label={`Remove tag ${t}`} onClick={() => removeTag(t)}>
              ×
            </button>
          </span>
        ))}
        <input
          value={draft}
          onChange={(e) => {
            const v = e.target.value;
            if (v.endsWith(",")) {
              addTag(v);
            } else {
              setDraft(v);
            }
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              addTag(draft);
            } else if (e.key === "Backspace" && draft === "" && tags.length > 0) {
              removeTag(tags[tags.length - 1]);
            }
          }}
          placeholder={tags.length === 0 ? "Add a tag, press Enter…" : ""}
          aria-label="Tags"
        />
      </div>
      {unusedSuggestions.length > 0 && (
        <div className="field-hint">
          Existing:{" "}
          {unusedSuggestions.slice(0, 10).map((s) => (
            <button
              key={s}
              type="button"
              className="clear-btn"
              style={{ padding: "0 2px" }}
              onClick={() => addTag(s)}
            >
              {s}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
