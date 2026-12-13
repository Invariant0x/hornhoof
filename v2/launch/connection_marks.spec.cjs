const {test,expect}=require('./launch-fixture.cjs');

test('connection marks align',async({page,companyURL})=>{
  await page.setViewportSize({width:1440,height:900});

  await page.request.post(companyURL + 'api/company', {
    data: { name: 'Studio', world: 'cyberpunk', template: 'startup' }
  });

  await page.route('**/api/plans', async route => {
    const response = await route.fetch();
    const json = await response.json();
    json.connected = ['claude','antigravity','codex','custom_api','local_model'];
    json.ready = ['custom_api','local_model'];
    await route.fulfill({ response, json });
  });

  await page.route('**/api/team/connections', async route => {
    await route.fulfill({
      json: {
        host: 'Desk',
        assignments: {}
      }
    });
  });

  await page.goto(companyURL + '#plans');

  const rows = page.locator('#company-sheet tr.rm');
  await expect(rows).toHaveCount(5);

  await expect(rows.locator('.nmg svg')).toHaveCount(5);
  await expect(rows.locator('.nmg .connection-mark')).toHaveCount(2);
  await expect(rows.locator('.token-kind svg')).toHaveCount(5);
  await expect(rows.locator('.status svg')).toHaveCount(0);

  await expect(page.locator('#company-sheet .chipf .connection-mark svg')).toHaveCount(2);

  const firstX = await rows.first().locator('.nm-l b').evaluate(el => el.getBoundingClientRect().x);
  for (let i = 0; i < 5; i++) {
    const x = await rows.nth(i).locator('.nm-l b').evaluate(el => el.getBoundingClientRect().x);
    expect(Math.abs(x - firstX)).toBeLessThanOrEqual(1);
  }

  const svgWidth = await rows.first().locator('.nmg svg').evaluate(el => el.getBoundingClientRect().width);
  expect(svgWidth).toBe(13);
});
