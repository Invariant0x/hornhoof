/**
 * The value of a secret field is handed over once: the field is emptied first, so it is never kept in the page
 * after it was sent. Nothing is handed over for an empty value; `true` says that it was.
 */
export function submitSecret(value: string, clear: () => void, onSubmit: (value: string) => void): boolean {
  const secret = value.trim();
  if (!secret) return false;
  clear();
  onSubmit(secret);
  return true;
}
