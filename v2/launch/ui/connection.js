// Credentials and invitation tokens are handled only by the company that owns them.
export function companyAddress(value, invitation) {
  const input = value.trim();
  if (!input || /[\s\\]/.test(input)) return null;
  try {
    const url = new URL(input.includes('://') ? input : 'https://' + input);
    if (!['https:', 'http:'].includes(url.protocol) || !url.hostname || url.username || url.password ||
        url.origin === location.origin) return null;
    if (invitation) return /^\/invite\/[A-Za-z0-9._~-]+\/?$/.test(url.pathname) ? url.href : null;
    return url.origin + '/';
  } catch { return null; }
}
