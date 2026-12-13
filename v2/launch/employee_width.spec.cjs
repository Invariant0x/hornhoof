const {test,expect}=require('./launch-fixture.cjs');

async function mockPlans(page) {
  await page.route('**/api/plans', async route => {
    const response = await route.fetch();
    const json = await response.json();
    json.connected = ['local_model'];
    json.ready = ['local_model'];
    await route.fulfill({ response, json });
  });
}

async function mockConnections(page, count) {
  const assignments = { local_model: [] };
  for (let i = 0; i < count; i++) {
    assignments.local_model.push({
      id: 'emp-' + i,
      name: 'worker-' + i,
      department: 'operations',
      model: 'studio-model',
      effort: 'medium',
      busy: false
    });
  }
  await page.route('**/api/team/connections', async route => {
    await route.fulfill({ json: { host: 'Desk', assignments } });
  });
}

async function setup(page, companyURL, count) {
  await page.request.post(companyURL + 'api/company', {
    data: { name: 'Studio', world: 'cyberpunk', template: 'startup' }
  });
  await mockPlans(page);
  await mockConnections(page, count);
  await page.goto(companyURL + '#plans');
  await page.click('#company-sheet tr.rm .rowbtn');
}

async function checkWidths(page, expected) {
  const tiles = page.locator('.emp-tile');
  await expect(tiles).toHaveCount(expected);
  for (let i = 0; i < expected; i++) {
    const box = await tiles.nth(i).boundingBox();
    expect(Math.round(box.width)).toBe(280);
  }
}

async function checkNoOverflow(page) {
  const ok = await page.evaluate(() =>
    document.documentElement.scrollWidth <= document.documentElement.clientWidth
  );
  expect(ok).toBe(true);
}

test('employee tiles are 280px wide at 1440 viewport', async ({page, companyURL}) => {
  await page.setViewportSize({ width: 1440, height: 900 });

  await setup(page, companyURL, 1);
  await checkWidths(page, 1);
  await checkNoOverflow(page);

  await page.unroute('**/api/team/connections');
  await mockConnections(page, 2);
  await page.reload();
  await page.click('#company-sheet tr.rm .rowbtn');
  await checkWidths(page, 2);
  await checkNoOverflow(page);

  await page.unroute('**/api/team/connections');
  await mockConnections(page, 10);
  await page.reload();
  await page.click('#company-sheet tr.rm .rowbtn');
  await checkWidths(page, 10);
  await checkNoOverflow(page);

  const tiles = page.locator('.emp-tile');
  const firstBox = await tiles.nth(0).boundingBox();
  const lastBox = await tiles.nth(9).boundingBox();
  expect(lastBox.y).toBeGreaterThan(firstBox.y);
});

test('no sheet overflow at 320px viewport', async ({page, companyURL}) => {
  await page.setViewportSize({ width: 320, height: 568 });

  await setup(page, companyURL, 10);
  await checkNoOverflow(page);

  const tiles = page.locator('.emp-tile');
  await expect(tiles).toHaveCount(10);
});
