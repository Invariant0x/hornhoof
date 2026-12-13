const {test,expect}=require('./launch-fixture.cjs');

test('last confirmed status survives reload',async({page,companyURL})=>{
  const ts=Date.now()-480000;
  const lastRates={antigravity:{at:ts,snapshot:{windows:{seven_day:{used:.37}}}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,pending:true}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,pending:true}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('37%');
  await expect(antiRow.locator('[title^="Last checked"]')).toBeAttached();
  await page.reload();
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('37%');
  await expect(antiRow.locator('[title^="Last checked"]')).toBeAttached();
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{rates:{antigravity:{windows:{seven_day:{used:.42}}}},lastRates:{},pending:false}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{rates:{antigravity:{windows:{seven_day:{used:.42}}}},lastRates:{},pending:false}});
  });
  await expect(antiRow).toContainText('42%');
  await expect(antiRow.locator('[title^="Last checked"]')).toHaveCount(0);
  await antiRow.locator('.rowbtn').click();
  await expect(page.getByRole('tabpanel').getByRole('button',{name:'Use for orchestrator'})).toBeDisabled();
});

test('expired usage sign-in keeps the saved account',async({page,companyURL})=>{
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['claude'];
    json.ready=[];
    json.limits={claude:{window:'seven_day',resetsAt:1}};
    json.terminalLogin=['claude'];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},signInRequired:{claude:true}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},signInRequired:{claude:true}}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const claudeRow=rows.filter({hasText:'Claude'});
  await expect(claudeRow).toContainText('Sign-in required');
  await expect(claudeRow).not.toContainText('Online');
  await claudeRow.locator('.rowbtn').click();
  const panel=page.getByRole('tabpanel');
  const signInBtn=panel.getByRole('button',{name:'Sign in again'});
  await expect(signInBtn).toBeEnabled();
  await expect(panel.getByRole('button',{name:'Use for orchestrator'})).toHaveCount(0);
  await page.getByRole('tab',{name:'Settings'}).click();
  await expect(panel.getByRole('button',{name:'Remove from Hornhoof'})).toBeEnabled();
  await page.getByRole('tab',{name:/Employees/}).click();
  await signInBtn.click();
  const editor=page.locator('.connection-editor');
  await expect(editor).toBeVisible();
  await expect(editor).toContainText('Claude');
});

test('offline host preserves plan',async({page,companyURL})=>{
  const ts=Date.now()-15*60000;
  const lastRates={antigravity:{at:ts,snapshot:{windows:{seven_day:{used:.37}}}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},host:'Desk',machineOnline:{Desk:false},rates:{},lastRates}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},host:'Desk',machineOnline:{Desk:false},rates:{},lastRates}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('37%');
  await expect(antiRow.locator('.dot.offline')).toBeAttached();
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},host:'Desk',machineOnline:{Desk:true},rates:{},lastRates}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},host:'Desk',machineOnline:{Desk:true},rates:{},lastRates}});
  });
  await page.reload();
  await expect(antiRow).toContainText('Status unknown');
  await expect(antiRow.locator('.dot.online')).toBeAttached();
  await expect(antiRow.locator('.status svg')).toHaveCount(0);
  await expect(antiRow.locator('.token-kind')).toHaveCount(1);
  await expect(antiRow.locator('.token-pair')).toContainText('\u2013');
  await expect(antiRow.locator('.quota-meter b')).toHaveText('37%');
  await expect(antiRow.locator('.quota-details')).toHaveCount(0);
  await expect(antiRow.locator('.quota-meter .bar')).toBeVisible();
  const layout=await antiRow.evaluate(row=>{
    const bar=row.querySelector('.quota-meter .bar').getBoundingClientRect();
    const pct=row.querySelector('.quota-meter b').getBoundingClientRect();
    return{barRight:bar.right,pctLeft:pct.left,barCY:bar.top+bar.height/2,pctCY:pct.top+pct.height/2};
  });
  expect(layout.barRight).toBeLessThan(layout.pctLeft);
  expect(Math.abs(layout.barCY-layout.pctCY)).toBeLessThan(2);
});
