import { fetchWithDeadline } from '../request';

export async function assignOrchestrator(provider: string, signal: AbortSignal): Promise<void> {
  const response = await fetchWithDeadline('/api/agents/orchestrator/connection', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ provider }),
    signal,
  });
  if (!response.ok) {
    throw new Error(`Failed to assign orchestrator: ${response.status}`);
  }
}
