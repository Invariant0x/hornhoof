import { render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { Settings } from '../src/screens/Settings';
import { ME, mockApi } from './api-mock';

it('connects a server by URL after the owner chooses its operations and agents', async () => {
  const path = '/api/company/mcp-servers';
  const calls = mockApi({
    [`GET ${path}`]: [200, { servers: [], agents: [{ id: 'a1', name: 'Marketing' }] }],
    [`POST ${path}/preview`]: [200, { tools: [{ name: 'orders', description: 'Read orders' }] }],
    [`PUT ${path}/crm`]: [200, { name: 'crm' }],
  });
  render(<Settings me={ME} group="integrations" onClose={() => {}} />);
  const card = within(await screen.findByRole('article', { name: 'MCP servers' }));
  await userEvent.click(await card.findByRole('button', { name: 'Connect a server' }));
  await userEvent.type(card.getByLabelText('Connection name'), 'crm');
  await userEvent.type(card.getByLabelText('Server URL'), 'https://example.com/mcp');
  await userEvent.click(card.getByRole('button', { name: 'Find operations' }));
  await userEvent.click(await card.findByLabelText('Marketing'));
  await userEvent.selectOptions(card.getByLabelText('orders'), 'read');
  await userEvent.click(card.getByRole('button', { name: 'Save connection' }));
  await waitFor(() =>
    expect(calls).toContainEqual(
      expect.objectContaining({ method: 'PUT', path: path + '/crm', body: expect.objectContaining({ agentIds: ['a1'], operations: { orders: 'read' } }) }),
    ),
  );
});
