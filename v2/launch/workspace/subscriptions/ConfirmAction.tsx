import { useT } from '../../../../apps/web/src/i18n';
import { useRef } from 'react';

export function ConfirmAction({ label, detail, disabled, onConfirm }: { label: string; detail: string; disabled: boolean; onConfirm: () => void }) {
  const t = useT();
  const dialogRef = useRef<HTMLDialogElement>(null);

  return (
    <>
      <button
        type="button"
        className="btn"
        disabled={disabled}
        onClick={() => {
          dialogRef.current?.showModal();
          dialogRef.current?.querySelector<HTMLButtonElement>('[data-cancel]')?.focus();
        }}
      >
        {label}
      </button>
      <dialog
        ref={dialogRef}
        className="connection-confirm"
        aria-label={label}
      >
        <p>{label}</p>
        <p>{detail}</p>
        <div className="actions">
          <button
            type="button"
            className="btn ghost"
            data-cancel
            onClick={() => dialogRef.current?.close()}
          >
            {t.common.cancel}
          </button>
          <button
            type="button"
            className="btn"
            disabled={disabled}
            onClick={() => {
              dialogRef.current?.close();
              onConfirm();
            }}
          >
            {label}
          </button>
        </div>
      </dialog>
    </>
  );
}
