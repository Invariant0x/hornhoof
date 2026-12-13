import { fetchWithDeadline } from '../request';

export type EndpointChoice = { model: string; version: string };

export function choiceLabel(name: string, endpoint?: EndpointChoice): string {
  if (endpoint && endpoint.model && endpoint.model !== name) {
    return name + ' \u00b7 ' + endpoint.model;
  }
  return name;
}

export async function assignAgent(base: string, provider: string, expectedProvider: string, signal?: AbortSignal, targetVersion?: string): Promise<void> {
  const response = await fetchWithDeadline(base + '/connection', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ provider, expectedProvider, targetVersion }),
    signal,
  });
  if (!response.ok) {
    throw new Error(`Failed to assign agent: ${response.status}`);
  }
}
