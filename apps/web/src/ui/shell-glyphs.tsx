export const SHELL_SECTIONS = ['map', 'tasks', 'people', 'subscriptions', 'machines'] as const;
export type ShellSection = (typeof SHELL_SECTIONS)[number];

function MapIcon({ egypt }: { egypt: boolean }) {
  if (egypt) {
    return (
      <svg viewBox="0 0 16 16" aria-hidden="true" data-icon-set="egypt">
        <path d="M2 13h12M3.5 10.5h9M5 8h6M6.5 5.5h3M8 3.5l6 9.5H2z" />
        <circle cx="12.5" cy="3.5" r="1.4" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path className="c" d="M7 2.5h8.5L17 4v4.5H8.5L7 7z" />
      <path d="M12 8.5V11.5M5.75 15v-1.5l2-2h8.5l2 2V15" />
      <path d="M2 15h6l1.5 1.5v5H3.5L2 20zM14.5 15h6l1.5 1.5v5h-6L14.5 20z" />
    </svg>
  );
}

function ListIcon({ egypt }: { egypt: boolean }) {
  if (egypt) {
    return (
      <svg viewBox="0 0 16 16" aria-hidden="true" data-icon-set="egypt">
        <path d="M4 3h9a1.5 1.5 0 0 1 0 3H4a1.5 1.5 0 0 1 0-3zM4 6v7.5a1 1 0 0 0 1 1h7V6M6.5 8.5h3.5M6.5 11h3.5" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect className="cf" x="2.5" y="4.5" width="3" height="3" />
      <rect className="cf" x="2.5" y="10.5" width="3" height="3" />
      <rect className="cf" x="2.5" y="16.5" width="3" height="3" />
      <path d="M9 6H21.5M9 12H21.5M9 18H21.5" />
    </svg>
  );
}

function PeopleIcon({ egypt }: { egypt: boolean }) {
  if (egypt) {
    return (
      <svg viewBox="0 0 16 16" aria-hidden="true" data-icon-set="egypt">
        <circle cx="8" cy="4.2" r="2" />
        <path d="M5 6.8h6l1 2.2H4zM3.5 13.5l1.5-4.5h6l1.5 4.5z" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M7.5 4.5h3L12 6v3l-1.5 1.5h-3L6 9V6z" />
      <path d="M2.5 21v-3.5L5 15h8l2.5 2.5V21" />
      <path className="c" d="M15 4.5h1.5L18 6v3l-1.5 1.5H15M18 15h1l2.5 2.5V21" />
    </svg>
  );
}

function PlugIcon({ egypt }: { egypt: boolean }) {
  if (egypt) {
    return (
      <svg viewBox="0 0 16 16" aria-hidden="true" data-icon-set="egypt">
        <ellipse cx="8" cy="5.5" rx="3.5" ry="2.2" />
        <path d="M4.5 6.5C3.5 8 4 12.5 8 12.5s4.5-4.5 3.5-6M6.5 5.5h3" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M8.5 2.5V7M15.5 2.5V7" />
      <path d="M5 7h14v5l-3.5 3.5h-7L5 12z" />
      <path className="c" d="M12 15.5V21.5" />
    </svg>
  );
}

function MachineIcon({ egypt }: { egypt: boolean }) {
  if (egypt) {
    return (
      <svg viewBox="0 0 16 16" aria-hidden="true" data-icon-set="egypt">
        <circle cx="8" cy="8" r="5.5" />
        <circle cx="8" cy="8" r="1.6" />
        <path d="M8 2.5v3.9M8 9.6v3.9M2.5 8h3.9M9.6 8h3.9M4.1 4.1l2.8 2.8M9.1 9.1l2.8 2.8" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M2.5 4H20l1.5 1.5V16h-19z" />
      <path className="c" d="M12 16V20.5M7 20.5H17" />
    </svg>
  );
}

const glyphs = { map: MapIcon, tasks: ListIcon, people: PeopleIcon, subscriptions: PlugIcon, machines: MachineIcon };
export function SectionGlyph({ section, egypt }: { section: ShellSection; egypt: boolean }) {
  const Glyph = glyphs[section];
  return <Glyph egypt={egypt} />;
}
