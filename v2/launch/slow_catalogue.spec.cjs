const {test,expect}=require('./launch-fixture.cjs');
test('slow catalogue waits before sign in',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  const base=await (await request.get(companyURL+'api/plans')).json();
  let releasePlans;
  const plansGate=new Promise(r=>{releasePlans=r;});
  await page.route('**/api/plans',async route=>{
    await plansGate;
    await route.fulfill({json:{...base,browserLogin:true}});
  });
  let postCount=0;
  await page.route('**/api/device/codex',route=>{
    if(route.request().method()==='POST'){
      postCount++;
      return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({session:'fixture',stage:'waiting',url:'https://example.com/auth',code:'FAKE-CODE'})});
    }
    if(route.request().method()==='GET'){
      return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://example.com/auth',code:'FAKE-CODE'})});
    }
    route.abort();
  });
  await page.goto(companyURL+'#plans');
  const buttons=page.locator('#company-sheet .head-actions .btn:not(.ghost)');
  await expect(buttons.first()).toBeDisabled();
  releasePlans();
  await expect(buttons.first()).toBeEnabled();
  await buttons.first().click();
  await page.locator('.connect-form input[value="codex"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#device-code')).toBeVisible();
  expect(postCount).toBe(1);
});
