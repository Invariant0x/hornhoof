const {test,expect}=require('./launch-fixture.cjs');

test('compact quota caption',async({page,companyURL})=>{
  const futureSeconds=Math.floor(Date.now()/1000)+86400;
  const rates={
    codex:{checkedAt:Date.now(),windows:{seven_day:{used:.23,resetsAt:futureSeconds}}},
    claude:{checkedAt:Date.now(),windows:{seven_day:{used:1,resetsAt:futureSeconds}}}
  };
  const lastRates={antigravity:{at:Date.now()-3*86400000,snapshot:{windows:{seven_day:{used:.1}}}}};
  const connJson={assignments:{},host:'Desk',rates,lastRates};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity','codex','claude'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:connJson});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:connJson});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const codexRow=rows.filter({hasText:'Codex'});
  const claudeRow=rows.filter({hasText:'Claude'});
  const antiRow=rows.filter({hasText:'Antigravity'});
  await expect(codexRow.locator('.quota-details')).toContainText('resets in');
  await expect(codexRow.locator('.quota-details')).not.toContainText('Last checked');
  await expect(claudeRow.locator('.quota-details')).toContainText('Limit reached');
  await expect(claudeRow.locator('.quota-details')).not.toContainText('Last checked');
  await expect(antiRow.locator('.quota-details')).toContainText('Last checked');
  await expect(antiRow.locator('.quota-details')).toContainText('3');
  for(const row of [codexRow,claudeRow,antiRow]){
    const h=await row.locator('.quota-details').evaluate(el=>el.getBoundingClientRect().height);
    expect(h).toBeLessThan(20);
  }
  const overflow=await page.locator('#company-sheet').evaluate(el=>el.scrollWidth-el.clientWidth);
  expect(overflow).toBe(0);
  for(const row of [codexRow,claudeRow,antiRow]){
    const layout=await row.evaluate(r=>{
      const bar=r.querySelector('.quota-meter .bar').getBoundingClientRect();
      const pct=r.querySelector('.quota-meter b').getBoundingClientRect();
      const det=r.querySelector('.quota-details').getBoundingClientRect();
      return{barRight:bar.right,pctLeft:pct.left,detTop:det.top,pctBottom:pct.bottom};
    });
    expect(layout.pctLeft).toBeGreaterThanOrEqual(layout.barRight);
    expect(layout.detTop).toBeGreaterThanOrEqual(layout.pctBottom-1);
  }
});
