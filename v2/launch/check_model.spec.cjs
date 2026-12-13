const {test,expect}=require('./launch-fixture.cjs');

async function setupCompany(page,companyURL){
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['antigravity'];
    json.ready=[];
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
    await route.fulfill({json:{models:[
      {id:'neon',name:'Neon',efforts:['low','high']},
      {id:'extra',name:'Extra'}
    ]}});
  });
  await page.route('**/api/device/**',async route=>{
    await route.fulfill({status:200,json:{}});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const antiRow=page.locator('#company-sheet tr.rm').filter({hasText:'Antigravity'});
  await antiRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Settings'}).click();
  await page.locator('details.plan-models summary').filter({hasText:'Models'}).click();
  await expect(page.locator('details.plan-models')).toContainText('Neon');
  await expect(page.locator('details.plan-models')).toContainText('Extra');
}

test('preview model quota leaves assignment intact',async({page,companyURL})=>{
  let quotaCall=0;
  let quotaBody=null;
  let deviceCall=0;
  let assignmentPut=0;
  page.on('request',req=>{
    if(req.method()==='PUT'&&req.url().includes('/api/agents/orchestrator/connection'))assignmentPut++;
    if(req.url().includes('/api/device/'))deviceCall++;
  });
  await page.route('**/api/team/connections/antigravity/models/check',async route=>{
    quotaCall++;
    quotaBody=JSON.parse(route.request().postData());
    if(quotaCall===1){
      await route.fulfill({status:204});
    }else if(quotaCall===2){
      await route.fulfill({status:409,json:{error:'quota exhausted'}});
    }else{
      await route.fulfill({status:422,json:{error:'model no longer listed'}});
    }
  });
  await setupCompany(page,companyURL);
  await page.getByRole('button',{name:'Neon'}).click();
  await page.locator('.model-quota select').selectOption('high');
  expect(quotaCall).toBe(0);
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect(page.locator('.model-quota')).toContainText('Quota available');
  expect(quotaCall).toBe(1);
  expect(quotaBody).toEqual({model:'neon',effort:'high'});
  await page.locator('.model-quota select').selectOption('low');
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect(page.locator('.model-quota')).toContainText('No confirmed quota');
  expect(quotaCall).toBe(2);
  expect(quotaBody).toEqual({model:'neon',effort:'low'});
  await page.getByRole('button',{name:'Extra'}).click();
  await expect(page.locator('.model-quota select')).toHaveCount(0);
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect(page.locator('.model-quota')).toContainText('no longer listed');
  expect(quotaCall).toBe(3);
  await expect(page.locator('.model-quota')).toHaveCount(1);
  await expect(page.locator('details.plan-models dd .model-quota')).toHaveCount(1);
  expect(deviceCall).toBe(0);
  expect(assignmentPut).toBe(0);
});

test('quota check stays with selected model',async({page,companyURL})=>{
  let releaseFirst;
  const firstGate=new Promise(r=>{releaseFirst=r;});
  let quotaCall=0;
  let quotaBody=null;
  let extraChecked=false;
  let assignmentPut=0;
  let fulfillDone;
  const fulfillGate=new Promise(r=>{fulfillDone=r;});
  page.on('request',req=>{
    if(req.method()==='PUT'&&req.url().includes('/api/agents/orchestrator/connection'))assignmentPut++;
  });
  await page.route('**/api/team/connections/antigravity/models/check',async route=>{
    quotaCall++;
    quotaBody=JSON.parse(route.request().postData());
    if(quotaCall===1){
      await firstGate;
      await route.fulfill({status:204}).catch(()=>undefined);
      fulfillDone();
    }else if(quotaCall===2){
      extraChecked=true;
      await route.fulfill({status:409,json:{error:'quota exhausted'}});
    }else{
      await route.fulfill({status:422,json:{error:'model no longer listed'}});
    }
  });
  await setupCompany(page,companyURL);
  await page.getByRole('button',{name:'Neon'}).click();
  await page.locator('.model-quota select').selectOption('high');
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect.poll(()=>quotaCall).toBe(1);
  await page.getByRole('button',{name:'Extra'}).click();
  await expect(page.getByRole('button',{name:'Extra'})).toHaveAttribute('aria-pressed','true');
  await expect(page.locator('.model-quota')).not.toContainText('Quota available');
  releaseFirst();
  await fulfillGate;
  await expect(page.locator('.model-quota')).not.toContainText('Quota available');
  expect(extraChecked).toBe(false);
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect(page.locator('.model-quota')).toContainText('No confirmed quota');
  expect(quotaCall).toBe(2);
  expect(extraChecked).toBe(true);
  expect(assignmentPut).toBe(0);
  expect(quotaBody).toEqual({model:'extra',effort:''});
});

test('quota preview expires without making another request',async({page,companyURL})=>{
  let quotaCall=0;
  await page.route('**/api/team/connections/antigravity/models/check',async route=>{
    quotaCall++;
    await route.fulfill({status:204,headers:{'X-Hornhoof-Quota-Ms':'1500'}});
  });
  await setupCompany(page,companyURL);
  await page.getByRole('button',{name:'Neon'}).click();
  await page.getByRole('button',{name:'Check quota'}).click();
  await expect(page.locator('.model-quota')).toContainText('Quota available');
  await expect(page.locator('.model-quota [role=status]')).toHaveCount(0,{timeout:4500});
  await expect(page.getByRole('button',{name:'Check quota'})).toBeEnabled();
  expect(quotaCall).toBe(1);
});
