import type { ComponentPropsWithRef, ReactNode } from 'react';
import { useT } from '../i18n';
import { AddPicture } from './AddPicture';
import { SEND_ICON } from './agent-window-icons';

type Field = Pick<
  ComponentPropsWithRef<'textarea'>,
  'id' | 'value' | 'ref' | 'placeholder' | 'disabled' | 'onChange' | 'maxLength'
> & { id: string };

type Props = {
  id?: string;
  field: Field;
  pictureId: string;
  onFiles?: (files: File[]) => void;
  canSend: boolean;
  send(): Promise<void>;
  children?: ReactNode;
};

/* The agent program owns delivery. Both windows share the same controls and keyboard behavior. */
export function ChatComposer({ id, field, pictureId, onFiles, canSend, send, children }: Props) {
  const t = useT();
  return (
    <form
      id={id}
      className="t-in chat-in"
      onSubmit={(e) => {
        e.preventDefault();
        void send();
      }}
    >
      {children}
      <label className="sr" htmlFor={field.id}>
        {field.placeholder}
      </label>
      <textarea
        {...field}
        rows={1}
        onKeyDown={(e) => {
          if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing) return;
          e.preventDefault();
          void send();
        }}
      />
      <AddPicture id={pictureId} disabled={field.disabled} onFiles={onFiles} />
      <button
        className="chat-send"
        type="submit"
        aria-label={t.window.chat.send}
        title={t.window.chat.send}
        disabled={!canSend}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d={SEND_ICON} />
        </svg>
      </button>
    </form>
  );
}
