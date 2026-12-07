import { createPrivateKey, createSign } from 'node:crypto';
import { ApiError } from '../../errors.js';

export type StoredGoogleSecret =
  | { kind: 'service_account'; clientEmail: string; privateKey: string }
  | { kind: 'oauth'; account: string; clientId: string; clientSecret: string; refreshToken: string };

export type GoogleKey = StoredGoogleSecret & { shareEmail: string | null };

export type SheetCell = string | number | boolean | null;
export type SheetSpec = { name?: string; headers?: string[]; rows: SheetCell[][] };
export type CreatedSpreadsheet = { spreadsheetId: string; url: string } | { problem: string };
export type SpreadsheetCreator = (key: GoogleKey, input: { title: string; sheets: SheetSpec[] }) => Promise<CreatedSpreadsheet>;

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const GOOGLE_SCOPES = 'https://www.googleapis.com/auth/spreadsheets https://www.googleapis.com/auth/drive.file';

const invalidGoogle = (message: string) => new ApiError(400, 'validation', message, 'google_sheets_invalid');

export function checkShareEmail(raw: string | null | undefined): string | null {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) return null;
  if (trimmed.length > 254 || !EMAIL.test(trimmed)) {
    throw invalidGoogle('Enter a valid email address to share new spreadsheets with, or leave it empty.');
  }
  return trimmed;
}

const strField = (obj: Record<string, unknown>, key: string): string => (typeof obj[key] === 'string' ? obj[key].trim() : '');

function verifyPemKey(privateKey: string): void {
  try {
    createPrivateKey(privateKey);
  } catch {
    throw invalidGoogle('The private_key in the Google service account JSON could not be read.');
  }
}

function serviceAccountLast4(obj: Record<string, unknown>, privateKey: string): string {
  const keyId = strField(obj, 'private_key_id');
  const fallback = privateKey.replace(/-----[^-]+-----/g, '').replace(/[^A-Za-z0-9]/g, '');
  return (keyId.length >= 4 ? keyId.slice(-4) : fallback.slice(-4)) || '0000';
}

function parseServiceAccount(obj: Record<string, unknown>): { secret: StoredGoogleSecret; account: string; keyLast4: string } {
  const clientEmail = strField(obj, 'client_email');
  const privateKey = strField(obj, 'private_key');
  if (!EMAIL.test(clientEmail) || !privateKey) {
    throw invalidGoogle('Service account JSON must contain client_email and private_key.');
  }
  verifyPemKey(privateKey);
  return {
    secret: { kind: 'service_account', clientEmail, privateKey },
    account: clientEmail,
    keyLast4: serviceAccountLast4(obj, privateKey),
  };
}

function parseOauth(obj: Record<string, unknown>): { secret: StoredGoogleSecret; account: string; keyLast4: string } {
  const clientId = strField(obj, 'client_id');
  const clientSecret = strField(obj, 'client_secret');
  const refreshToken = strField(obj, 'refresh_token');
  if (!clientId || !clientSecret || !refreshToken) {
    throw invalidGoogle('Paste a Google service account JSON or OAuth JSON with client_id, client_secret and refresh_token.');
  }
  const account = (strField(obj, 'account') || clientId).slice(0, 120);
  const keyLast4 = refreshToken.slice(-4).padStart(4, '0');
  return { secret: { kind: 'oauth', account, clientId, clientSecret, refreshToken }, account, keyLast4 };
}

function parseJsonObject(raw: string): Record<string, unknown> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw invalidGoogle('Paste valid JSON credentials for Google Sheets.');
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw invalidGoogle('Google credentials must be a JSON object.');
  }
  return parsed as Record<string, unknown>;
}

function isServiceAccountObject(obj: Record<string, unknown>): boolean {
  return obj.type === 'service_account' || ('client_email' in obj && 'private_key' in obj);
}

export function parseGoogleCredentials(raw: string): { secret: StoredGoogleSecret; account: string; keyLast4: string } {
  const obj = parseJsonObject(raw);
  return isServiceAccountObject(obj) ? parseServiceAccount(obj) : parseOauth(obj);
}

function signServiceAccountAssertion(clientEmail: string, privateKey: string, tokenUrl: string): string {
  const now = Math.floor(Date.now() / 1000);
  const header = Buffer.from(JSON.stringify({ alg: 'RS256', typ: 'JWT' })).toString('base64url');
  const payload = Buffer.from(
    JSON.stringify({ iss: clientEmail, scope: GOOGLE_SCOPES, aud: tokenUrl, iat: now, exp: now + 3600 }),
  ).toString('base64url');
  const sign = createSign('RSA-SHA256');
  sign.update(`${header}.${payload}`);
  sign.end();
  return `${header}.${payload}.${sign.sign(privateKey).toString('base64url')}`;
}

function tokenFormBody(key: GoogleKey, tokenUrl: string): URLSearchParams {
  if (key.kind === 'service_account') {
    return new URLSearchParams({
      grant_type: 'urn:ietf:params:oauth:grant-type:jwt-bearer',
      assertion: signServiceAccountAssertion(key.clientEmail, key.privateKey, tokenUrl),
    });
  }
  return new URLSearchParams({
    grant_type: 'refresh_token',
    client_id: key.clientId,
    client_secret: key.clientSecret,
    refresh_token: key.refreshToken,
  });
}

async function fetchAccessToken(tokenUrl: string, key: GoogleKey, signal: AbortSignal): Promise<string> {
  const res = await fetch(tokenUrl, {
    method: 'POST',
    headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: tokenFormBody(key, tokenUrl).toString(),
    redirect: 'manual',
    signal,
  });
  const data = (await res.json().catch(() => null)) as { access_token?: string; error?: string } | null;
  if (!res.ok || !data?.access_token) {
    const detail = data?.error ? ` (${data.error})` : '';
    throw new Error(`Google token exchange answered ${res.status}${detail}.`);
  }
  return data.access_token;
}

function googleCellValue(value: SheetCell) {
  if (typeof value === 'number' && Number.isFinite(value)) return { numberValue: value };
  if (typeof value === 'boolean') return { boolValue: value };
  return { stringValue: value == null ? '' : String(value) };
}

function googleCell(value: SheetCell, bold = false) {
  const userEnteredValue = googleCellValue(value);
  return bold ? { userEnteredValue, userEnteredFormat: { textFormat: { bold: true } } } : { userEnteredValue };
}

function buildSheetPayload(spec: SheetSpec, index: number) {
  const rowData = [
    ...(spec.headers?.length ? [{ values: spec.headers.map(h => googleCell(h, true)) }] : []),
    ...spec.rows.map(row => ({ values: row.map(c => googleCell(c, false)) })),
  ];
  const title = (spec.name?.trim() || `Sheet${index + 1}`).slice(0, 100);
  return { properties: { title }, data: [{ startRow: 0, startColumn: 0, rowData }] };
}

async function postSpreadsheet(
  sheetsUrl: string,
  authHeaders: Record<string, string>,
  input: { title: string; sheets: SheetSpec[] },
  signal: AbortSignal,
): Promise<{ spreadsheetId: string; spreadsheetUrl?: string } | { problem: string }> {
  const res = await fetch(`${sheetsUrl}/v4/spreadsheets`, {
    method: 'POST',
    headers: authHeaders,
    body: JSON.stringify({
      properties: { title: input.title.trim().slice(0, 200) },
      sheets: input.sheets.map(buildSheetPayload),
    }),
    redirect: 'manual',
    signal,
  });
  const created = (await res.json().catch(() => null)) as { spreadsheetId?: string; spreadsheetUrl?: string } | null;
  if (!res.ok || !created?.spreadsheetId) {
    return { problem: `Google Sheets answered ${res.status} when creating the spreadsheet.` };
  }
  return { spreadsheetId: created.spreadsheetId, spreadsheetUrl: created.spreadsheetUrl };
}

async function shareSpreadsheet(
  driveUrl: string,
  authHeaders: Record<string, string>,
  id: string,
  shareEmail: string | null,
  signal: AbortSignal,
): Promise<string | null> {
  if (!shareEmail) return null;
  const shareRes = await fetch(`${driveUrl}/drive/v3/files/${encodeURIComponent(id)}/permissions`, {
    method: 'POST',
    headers: authHeaders,
    body: JSON.stringify({ type: 'user', role: 'writer', emailAddress: shareEmail }),
    redirect: 'manual',
    signal,
  });
  return shareRes.ok ? null : `Google Drive answered ${shareRes.status} when sharing the spreadsheet.`;
}

function spreadsheetLink(id: string, rawUrl?: string): string {
  return rawUrl?.startsWith('https://docs.google.com/') ? rawUrl : `https://docs.google.com/spreadsheets/d/${encodeURIComponent(id)}/edit`;
}

export function createOnGoogleSheets(tokenUrl: string, sheetsUrl: string, driveUrl: string, timeoutMs = 30_000): SpreadsheetCreator {
  return async (key, input) => {
    const signal = AbortSignal.timeout(timeoutMs);
    try {
      const accessToken = await fetchAccessToken(tokenUrl, key, signal);
      const authHeaders = { authorization: `Bearer ${accessToken}`, 'content-type': 'application/json' };
      const created = await postSpreadsheet(sheetsUrl, authHeaders, input, signal);
      if ('problem' in created) return created;
      const shareError = await shareSpreadsheet(driveUrl, authHeaders, created.spreadsheetId, key.shareEmail, signal);
      if (shareError) return { problem: shareError };
      return { spreadsheetId: created.spreadsheetId, url: spreadsheetLink(created.spreadsheetId, created.spreadsheetUrl) };
    } catch (err) {
      return { problem: err instanceof Error ? err.message : 'Google Sheets could not be reached.' };
    }
  };
}
