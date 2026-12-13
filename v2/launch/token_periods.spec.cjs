const {test,expect}=require('./launch-fixture.cjs');

test('token periods and empty reading',async({page,companyURL})=>{
  const periods={
    today:{total:12,turns:3,noData:0,input:6,output:4,cacheRead:1,cacheWrite:1,reasoning:0},
    week:{total:45,turns:10,noData:0,input:20,output:20,cacheRead:4,cacheWrite:1,reasoning:0},
    month:{total:45,turns:10,noData:0,input:20,output:20,cacheRead:4,cacheWrite:1,reasoning:0},
    all:{total:45,turns:10,noData:0,input:20,output:20,cacheRead:4,cacheWrite:1,reasoning:0}
  };
  const usageData={
    total:45,
    periods,
    days:{'2026-12-10':45},
    models:{orbit:45}
  };
  let usageCalls=0;
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    json.connected=['local_model','custom_api'];
    json.ready=['local_model'];
    await route.fulfill({json});
  });
  await page.route('**/api/team/connections',async route=>{
    await route.fulfill({json:{assignments:{},rates:{}}});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({json:{rates:{}}});
  });
  await page.route('**/local_model/usage',async route=>{
    usageCalls++;
    await route.fulfill({json:usageData});
  });
  await page.route('**/custom_api/usage',async route=>{
    await route.fulfill({status:204,body:''});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const localRow=rows.filter({hasText:'Local model'});
  await expect(localRow).toContainText('Online');
  await localRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Usage'}).click();
  const panel=page.getByRole('tabpanel');
  await expect(panel.locator('.tk-sum')).toHaveCount(4);
  await expect(panel).toContainText('Input');
  await expect(panel).toContainText('Output');
  await expect(panel).toContainText('Cache');
  await expect(panel).toContainText('orbit');
  await localRow.locator('.rowbtn').click();
  const apiRow=rows.filter({hasText:'API key'});
  await apiRow.locator('.rowbtn').click();
  await page.getByRole('tab',{name:'Usage'}).click();
  const apiPanel=page.getByRole('tabpanel');
  await expect(apiPanel).toContainText('No turns yet.');
  expect(usageCalls).toBe(1);
});
