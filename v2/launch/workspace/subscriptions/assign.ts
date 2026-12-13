import { fetchWithDeadline } from '../request';

export async function assignAgent(base: string, provider: string, expectedProvider: string, signal?: AbortSignal): Promise<void> {
  const response = await fetchWithDeadline(base + '/connection', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ provider, expectedProvider }),
    signal,
  });
  if (!response.ok) {
    throw new Error(`Failed to assign agent: ${response.status}`);
  }
}
