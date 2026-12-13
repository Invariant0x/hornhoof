import { useT } from '../../../../apps/web/src/i18n';
import { useRef, useState, useLayoutEffect } from 'react';
import { createPortal } from 'react-dom';

export function ConfirmDialog({ label, heading, detail, disabled, onConfirm, onCancel, portal = false }: { label: string; heading?: string; detail: string; disabled: boolean; onConfirm: () => void; onCancel: () => void; portal?: boolean }) {
  const t = useT();
  const h = heading ?? label;
  const dialogRef = useRef<HTMLDialogElement>(null);

  useLayoutEffect(() => {
    const el = dialogRef.current;
    if (!el) return;
    el.showModal();
    el.querySelector<HTMLButtonElement>('[data-cancel]')?.focus();
    return () => {
      if (el.open) el.close();
    };
  }, []);

  const handleCancel = () => {
    dialogRef.current?.close();
    onCancel();
  };

  const handleConfirm = () => {
    dialogRef.current?.close();
    onConfirm();
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
    }
  };

  const dialog = (
    <dialog
      ref={dialogRef}
      className="connection-confirm"
      aria-label={h}
      onCancel={handleCancel}
      onKeyDown={handleKeyDown}
    >
      <p>{h}</p>
      <p>{detail}</p>
      <div className="actions">
        <button
          type="button"
          className="btn ghost"
          data-cancel
          onClick={handleCancel}
        >
          {t.common.cancel}
        </button>
        <button
          type="button"
          className="btn"
          disabled={disabled}
          onClick={handleConfirm}
        >
          {label}
        </button>
      </div>
    </dialog>
  );

  if (portal) {
    return createPortal(dialog, document.body);
  }

  return dialog;
}

export function ConfirmAction({ label, heading, detail, disabled, onConfirm }: { label: string; heading?: string; detail: string; disabled: boolean; onConfirm: () => void }) {
  const [open, setOpen] = useState(false);

  const handleCancel = () => setOpen(false);
  const handleConfirm = () => {
    setOpen(false);
    onConfirm();
  };

  return (
    <>
      <button
        type="button"
        className="btn"
        disabled={disabled}
        onClick={() => setOpen(true)}
      >
        {label}
      </button>
      {open && (
        <ConfirmDialog
          label={label}
          heading={heading}
          detail={detail}
          disabled={disabled}
          onConfirm={handleConfirm}
          onCancel={handleCancel}
        />
      )}
    </>
  );
}
