const {test,expect}=require('./launch-fixture.cjs');

test('remote sign-out reports failure and recovers',async({page,request,companyURL})=>{
  const created=await request.post(companyURL+'api/company',{data:{name:'Orbit',world:'cyberpunk',template:'startup'}});
  expect(created.ok()).toBeTruthy();
  let expired=false,logouts=0;
  await page.route('**/api/company',async route=>{
    if(expired){await route.fulfill({status:401,body:''});return;}
    const response=await route.fetch();
    const body=await response.json();
    await route.fulfill({status:response.status(),body:JSON.stringify({...body,remote:true})});
  });
  await page.route('**/auth/logout',async route=>{
    expect(route.request().method()).toBe('POST');
    logouts++;
    if(logouts>1)expired=true;
    await route.fulfill(logouts===1?{status:503,body:''}:{status:204});
  });
  await page.goto(companyURL);
  await expect(page.locator('#scene-step')).toHaveAttribute('data-state','ready');
  const viewport=await page.locator('#map-host .world-viewport').elementHandle();
  await page.click('#workspace-account');
  const signOut=page.locator('#account-menu button:not([disabled])').last();
  await signOut.click();
  await expect(page.locator('#account-menu [role="alert"]')).toBeVisible();
  await expect(signOut).toBeEnabled();
  expect(await viewport.evaluate(node=>node===document.querySelector('#map-host .world-viewport'))).toBe(true);
  await signOut.click();
  await expect(page.locator('#guest-entry')).toBeVisible();
  expect(logouts).toBe(2);
});
