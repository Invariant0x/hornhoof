const {test,expect}=require('./launch-fixture.cjs');

test('review assigned agents before disconnect',async({page,request,companyURL})=>{
  const cr=await request.post(companyURL+'api/company',{data:{name:'QA',world:'cyberpunk',template:'startup'}});
  expect(cr.ok()).toBeTruthy();
  let removed=false,deleteCount=0;
  const plans=await (await request.get(companyURL+'api/plans')).json();
  await page.route('**/api/plans',route=>route.fulfill({json:{...plans,connected:removed?[]:['claude']}}));
  await page.route('**/api/team/connections/claude',async route=>{
    if(route.request().method()==='GET'){
      await route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({confirmation:'qa',agents:[{id:'head-operations',name:'Test agent'}]})});
    }else if(route.request().method()==='DELETE'){
      deleteCount++;
      if(deleteCount===1){await route.fulfill({status:409,body:''});}
      else{removed=true;await route.fulfill({status:204,body:''});}
    }
  });
  await page.goto(companyURL+'#plans');
  await expect(page.locator('#agent-window')).toHaveCSS('display','none');
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await page.click('.connect-form input[value="claude"]');
  await page.click('.connect-form button[type="submit"]');
  await page.click('#disconnect-open');
  await expect(page.locator('#disconnect-target')).toHaveText('Claude');
  await expect(page.locator('#plan-instructions')).toBeHidden();
  await expect(page.locator('#disconnect-cancel')).toBeFocused();
  await expect(page.locator('#disconnect-list')).toContainText('Test agent');
  await expect(page.locator('#disconnect-open')).toBeHidden();
  await page.click('#disconnect-cancel');
  await expect(page.locator('#disconnect-review')).toBeHidden();
  expect(deleteCount).toBe(0);
  await page.click('#disconnect-open');
  await expect(page.locator('#disconnect-review')).toBeVisible();
  await page.click('#disconnect-confirm');
  await expect(page.locator('#disconnect-message')).toContainText('changed');
  await expect(page.locator('#disconnect-review')).toBeHidden();
  expect(deleteCount).toBe(1);
  await page.click('#disconnect-open');
  await expect(page.locator('#disconnect-review')).toBeVisible();
  await page.click('#disconnect-confirm');
  await expect(page.locator('#disconnect')).toBeHidden();
  await expect(page.locator('#plan-providers label:has(input[value="claude"])')).toContainText('Not connected');
  expect(deleteCount).toBe(2);
});

test('remove from Settings requires confirmation',async({page,request,companyURL})=>{
  const cr=await request.post(companyURL+'api/company',{data:{name:'QA',world:'cyberpunk',template:'startup'}});
  expect(cr.ok()).toBeTruthy();
  let deleteCount=0;
  const plans=await (await request.get(companyURL+'api/plans')).json();
  await page.route('**/api/plans',route=>route.fulfill({json:{...plans,connected:deleteCount?[]:['claude']}}));
  await page.route('**/api/team/connections/claude',async route=>{
    if(route.request().method()==='GET'){
      await route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({confirmation:'qa',agents:[{id:'head-operations',name:'Test agent'}]})});
    }else if(route.request().method()==='DELETE'){
      deleteCount++;
      await route.fulfill({status:204,body:''});
    }
  });
  await page.goto(companyURL+'#plans');
  await page.click('#company-sheet tr.rm .rowbtn');
  const sheet=page.locator('#company-sheet');
  await sheet.getByRole('tab').nth(3).click();
  await sheet.getByRole('button',{name:'Remove from Hornhoof'}).click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await expect(page.locator('#disconnect-review')).toBeVisible();
  await expect(page.locator('#disconnect-target')).toHaveText('Claude');
  await expect(page.locator('#disconnect-list')).toContainText('Test agent');
  await expect(page.locator('#disconnect-cancel')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('#disconnect-review')).toBeHidden();
  expect(deleteCount).toBe(0);
  await sheet.getByRole('button',{name:'Remove from Hornhoof'}).click();
  await expect(page.locator('#disconnect-cancel')).toBeFocused();
  await page.click('#disconnect-confirm');
  await expect(sheet.locator('.empty-row')).toBeVisible();
  expect(deleteCount).toBe(1);
});
