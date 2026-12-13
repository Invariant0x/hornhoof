const {test,expect}=require('./launch-fixture.cjs');

test('cyberpunk startup plan usage windows',async({page,companyURL})=>{
  const rates={
    codex:{windows:{seven_day:{used:.17},five_hour:{used:.34}}},
    claude:{windows:{seven_day:{used:1}},blocked:true}
  };
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['codex','claude','antigravity','local_model'];
    json.ready=['local_model'];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{rates}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const codexRow=rows.filter({hasText:'Codex'});
  await expect(codexRow).toContainText('Online');
  await expect(codexRow).toContainText('17%');
  await expect(codexRow).not.toContainText('34%');
  const claudeRow=rows.filter({hasText:'Claude'});
  await expect(claudeRow).toContainText('Online');
  await expect(claudeRow).toContainText('100%');
  const localRow=rows.filter({hasText:'Local model'});
  await expect(localRow).toContainText('Online');
  await expect(localRow).not.toContainText('%');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await expect(antiRow).toContainText('Signed in');
  await codexRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Usage'}).click();
  const panel=page.getByRole('tabpanel');
  await expect(panel).toContainText('34%');
  await expect(panel).toContainText('17%');
});

test('antigravity model groups usage',async({page,companyURL})=>{
  const rates={
    antigravity:{
      windows:{seven_day:{used:1}},
      groups:[
        {name:'Other Models',blocked:true,windows:{seven_day:{used:1}}},
        {name:'Gemini Models',windows:{seven_day:{used:.04}}}
      ]
    }
  };
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{rates}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await expect(antiRow).toContainText('Online');
  await expect(antiRow).toContainText('Gemini Models');
  await expect(antiRow).toContainText('4%');
  await antiRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Usage'}).click();
  const panel=page.getByRole('tabpanel');
  await expect(panel).toContainText('Other Models');
  await expect(panel).toContainText('Gemini Models');
  await expect(panel).toContainText('100%');
});

test('renew usage only in visible view',async({page,companyURL})=>{
  let rateCall=0;
  const rates10={codex:{windows:{seven_day:{used:.10}}}};
  const rates19={codex:{windows:{seven_day:{used:.19}}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['codex'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:rates10}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    rateCall++;
    if(rateCall===1){
      await route.fulfill({json:{rates:rates10,pending:true}});
    }else{
      await route.fulfill({json:{rates:rates19,pending:false}});
    }
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const codexRow=rows.filter({hasText:'Codex'});
  await expect(codexRow).toContainText('10%');
  await page.evaluate(()=>{
    Object.defineProperty(document,'hidden',{value:true,configurable:true});
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await page.waitForTimeout(500);
  await expect(codexRow).toContainText('10%');
  await page.evaluate(()=>{
    Object.defineProperty(document,'hidden',{value:false,configurable:true});
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await expect(codexRow).toContainText('19%');
});

test('renewal in progress',async({page,companyURL})=>{
  let rateCall=0;
  const rates={codex:{windows:{seven_day:{used:.19}}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['codex'];
    json.ready=[];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    rateCall++;
    if(rateCall===1){
      await route.fulfill({json:{rates:{},pending:true}});
    }else{
      await route.fulfill({json:{rates,pending:false}});
    }
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const codexRow=rows.filter({hasText:'Codex'});
  await expect(codexRow).toContainText('Checking the connection');
  await expect(codexRow).toContainText('Online');
  await expect(codexRow).toContainText('19%');
  await codexRow.locator('.rowbtn').click();
  await expect(page.getByRole('tabpanel')).toContainText('cannot run the orchestrator');
});
