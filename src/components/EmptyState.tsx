import type { ReactNode } from "react";

interface EmptyStateProps {
  title: string;
  body: string;
  children?: ReactNode;
}

export default function EmptyState({ title, body, children }: EmptyStateProps) {
  return (
    <div className="empty-state">
      <h3>{title}</h3>
      <p>{body}</p>
      {children}
    </div>
  );
}
