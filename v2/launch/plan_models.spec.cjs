const {test,expect}=require('./launch-fixture.cjs');

test('inspect account models without spending',async({page,companyURL})=>{
  let modelsCall=0;
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity','codex','local_model'];
    json.ready=['local_model'];
    json.modelCatalogues={antigravity:true};
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{},modelCatalogues:{antigravity:true}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{rates:{},modelCatalogues:{antigravity:true}}});
  });
  await page.route('**/api/team/connections/antigravity/models',async route=>{
    modelsCall++;
    if(modelsCall===1){
      await route.fulfill({status:503,json:{error:'unavailable'}});
    }else{
      await route.fulfill({json:{models:[
        {id:'neon',name:'Gemini Neon',efforts:['low','high']},
        {id:'m1',name:'Alpha One',efforts:['low']},
        {id:'m2',name:'Beta Two',efforts:['high']},
        {id:'m3',name:'Gamma Three',efforts:['low']},
        {id:'m4',name:'Delta Four',efforts:['high']},
        {id:'m5',name:'Epsilon Five',efforts:['low']},
        {id:'m6',name:'Zeta Six',efforts:['high']},
        {id:'m7',name:'Eta Seven',efforts:['low']},
        {id:'m8',name:'Theta Eight',efforts:['high']},
        {id:'m9',name:'Iota Nine',efforts:['low']}
      ]}});
    }
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await expect(page.locator('.plan-models')).toHaveCount(0);
  const rows=page.locator('#company-sheet tr.rm');
  const antiRow=rows.filter({hasText:'Antigravity'});
  await antiRow.locator('.rowbtn').click();
  await expect(page.locator('.plan-models')).toHaveCount(0);
  await page.getByRole('tab',{name:'Settings'}).click();
  await expect(page.locator('.plan-models')).toHaveCount(1);
  expect(modelsCall).toBe(0);
  await page.locator('.plan-models summary').filter({hasText:'Models'}).click();
  await expect(page.getByRole('button',{name:'Retry'})).toBeVisible();
  await page.getByRole('button',{name:'Retry'}).click();
  await expect(page.locator('.plan-models')).toContainText('Gemini Neon');
  await expect(page.locator('.plan-models')).toContainText('High');
  expect(modelsCall).toBe(2);
  const searchInput=page.locator('.plan-models input[type=search]');
  await searchInput.fill('Iota');
  await expect(page.locator('.plan-models')).toContainText('Iota Nine');
  await searchInput.fill('zzz');
  await expect(page.locator('.plan-models')).not.toContainText('Gemini Neon');
  await searchInput.fill('');
  await expect(page.locator('.plan-models')).toContainText('Gemini Neon');
  await page.getByRole('tab',{name:'Employees'}).click();
  await expect(page.locator('.plan-models')).toHaveCount(0);
  await antiRow.locator('.rowbtn').click();
  const localRow=rows.filter({hasText:'Local model'});
  await localRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Settings'}).click();
  await expect(page.locator('.plan-models')).toHaveCount(0);
  expect(modelsCall).toBe(2);
});
