export interface ToastData {
  id: number;
  message: string;
  kind: "success" | "error";
}

/**
 * Small toast, bottom-right, auto-dismissed by the parent after a few
 * seconds. Rendered only when a toast is set. No dependency — it is
 * a fixed-position div with `role="status"`.
 */
export default function Toast({ toast }: { toast: ToastData | null }) {
  if (!toast) return null;
  return (
    <div className={`toast toast-${toast.kind}`} role="status" aria-live="polite">
      {toast.message}
    </div>
  );
}
