interface PlaceholderPageProps {
  title: string;
  description: string;
}

/** Clearly-marked placeholder for a later milestone. No fake data. */
export default function PlaceholderPage({ title, description }: PlaceholderPageProps) {
  return (
    <div>
      <div className="page-header">
        <div>
          <h2>{title}</h2>
          <p>{description}</p>
        </div>
      </div>
      <div className="placeholder-page">
        <h3>Coming in a later milestone — no functionality yet</h3>
        <p>This section is planned but not built. The Journal and Devices sections work now.</p>
      </div>
    </div>
  );
}
