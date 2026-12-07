import { expect, type Locator } from '@playwright/test';
import type { Messages } from '../src/i18n/en';

/* The tabs of a machine's open card, right under its head (#2249), in their order: Employees, open at first, then
   Resources, Plans, Settings and Connection. */
export type MachineCardTab = 'employees' | 'resources' | 'plans' | 'settings' | 'connections';
export const MACHINE_CARD_TABS: readonly MachineCardTab[] = ['employees', 'resources', 'plans', 'settings', 'connections'];

/* A tab of the card by its name. A tab says its count, or that it holds a problem, after its name, so the name is matched
   from its start. */
export const cardTab = (card: Locator, t: Messages, tab: MachineCardTab): Locator =>
  card.getByRole('tab', { name: new RegExp(`^${t.cards.tabs[tab].replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`) });

/* Opens a tab of a machine's open card and gives back its panel, once the tab is the chosen one. */
export async function openCardTab(card: Locator, t: Messages, tab: MachineCardTab): Promise<Locator> {
  const button = cardTab(card, t, tab);
  await button.click();
  await expect(button).toHaveAttribute('aria-selected', 'true');
  return card.getByRole('tabpanel');
}
