const {test,expect}=require('./launch-fixture.cjs');

test('subscription resume grace period and signInRequired override',async({page,companyURL})=>{
  const now=Date.now();
  const ts=now-3600000;
  const lastRates={antigravity:{at:ts,recheckUntil:now+300000,snapshot:{windows:{seven_day:{used:.37}}}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,host:'Desk',machineOnline:{Desk:true},signInRequired:{}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,host:'Desk',machineOnline:{Desk:true},signInRequired:{}}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await page.clock.setFixedTime(new Date(now));
  await page.reload();
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('37%');
  await page.clock.setFixedTime(new Date(now+299000));
  await page.reload();
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('37%');
  await page.clock.setFixedTime(new Date(now+300000));
  await page.reload();
  await expect(antiRow).toContainText('Status unknown');
  await expect(antiRow.locator('.dot.online')).toBeAttached();
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,host:'Desk',machineOnline:{Desk:true},signInRequired:{antigravity:true}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},lastRates,host:'Desk',machineOnline:{Desk:true},signInRequired:{antigravity:true}}});
  });
  await page.clock.setFixedTime(new Date(now+120000));
  await page.reload();
  await expect(antiRow).toContainText('Sign-in required');
  await expect(antiRow).not.toContainText('Online');
});
