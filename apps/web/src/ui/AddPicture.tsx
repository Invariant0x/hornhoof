import { useT } from '../i18n';

/* Choosing pictures and other files with a button, for a phone or a keyboard, where nothing is dragged. */
export function AddPicture({ id, disabled, onFiles }: { id: string; disabled?: boolean; onFiles?(files: File[]): void }) {
  const t = useT();
  return (
    <label className="t-add" htmlFor={id} title={t.window.addPicture}>
      <span className="sr">{t.window.addPicture}</span>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M20 11.5l-7.8 7.8a5 5 0 0 1-7.1-7.1l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4l7.8-7.8" />
      </svg>
      <input
        id={id}
        className="sr"
        type="file"
        multiple
        disabled={disabled || !onFiles}
        onChange={e => {
          onFiles?.(Array.from(e.target.files ?? []));
          e.target.value = '';
        }}
      />
    </label>
  );
}
