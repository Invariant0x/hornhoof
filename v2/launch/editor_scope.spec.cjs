const {test,expect}=require('./launch-fixture.cjs');
test('API editor isolates account notices',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    json.connected=['claude','custom_api','local_model'];
    json.ready=['custom_api','local_model'];
    json.limits={claude:{window:'seven_day',resetsAt:Math.floor(Date.now()/1000)+3600}};
    await route.fulfill({response:resp,json});
  });
  await page.goto(companyURL+'#plans');
  const claudeRow=page.locator('#company-sheet tr.rm').filter({hasText:'Claude'});
  await expect(claudeRow).toContainText(/100%|Limit reached/);
  await page.locator('#company-sheet .head-actions .ghost').click();
  await expect(page.locator('.connection-editor')).toBeVisible();
  await expect(page.locator('#plan-status')).toBeEmpty();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(page.locator('#plan-status')).not.toContainText('Claude');
  await page.locator('#model-providers label:has(input[value="custom_api"])').click();
  await expect(page.locator('#plan-status')).not.toContainText('Claude');
});
