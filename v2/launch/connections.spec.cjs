const {test,expect}=require('./launch-fixture.cjs');
test('local model connection flow',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(page.locator('#connection-add')).toBeHidden();
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    json.connected=['local_model'];
    json.ready=['local_model'];
    await route.fulfill({response:resp,json});
  });
  await page.reload();
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await page.locator('#connection-add summary').click();
  await page.locator('#connection-name').fill('my-local');
  await page.locator('#new-connection button').click();
  await expect(page.locator('#model-providers input:checked')).toHaveValue(/^local_model[.][0-9a-f]{24}$/);
  const fullId=await page.locator('#model-providers input:checked').getAttribute('value');
  const keyInput=page.locator('#model-setup input[name=key]');
  await expect(keyInput).toHaveJSProperty('required',false);
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await page.locator('#connection-add summary').click();
  await page.locator('#connection-name').fill('my-local');
  const [res]=await Promise.all([page.waitForResponse(r=>r.url().includes('/api/connections')&&r.status()===409),page.locator('#new-connection button').click()]);
  expect(res.status()).toBe(409);
  await expect(page.locator('#connection-result')).not.toBeEmpty();
  await expect(page.locator('#connection-name')).toHaveValue('my-local');
  await page.locator('#model-providers label:has(input[value="custom_api"])').click();
  await expect(keyInput).toHaveJSProperty('required',true);
  await expect(page.locator('#connection-add')).toHaveJSProperty('open',false);
  await page.reload();
  const rows=page.locator('#company-sheet tr.rm').filter({hasText:'my-local'});
  await expect(rows).toHaveCount(0);
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(page.locator('#model-providers input[value="'+fullId+'"]')).toHaveCount(1);
  await expect(page.locator('#model-providers input:checked')).toHaveValue('local_model');
  const overflow=await page.locator('#company-sheet').evaluate(el=>el.scrollWidth-el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);
});

test('Kimi starts once and preserves empty subscription table',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await expect(page.locator('#company-sheet .empty-row')).toBeVisible();
  let postCount=0;
  await page.route('**/api/device/kimi',route=>{
    if(route.request().method()==='POST'){postCount++;return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://www.kimi.ai/activate',code:'QA-CODE'})});}
    if(route.request().method()==='GET'){return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://www.kimi.ai/activate',code:'QA-CODE'})});}
    if(route.request().method()==='DELETE'){return route.fulfill({status:204});}
    route.abort();
  });
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await expect(page.locator('.connect-form input[type=radio]')).toHaveCount(5);
  await page.locator('.connect-form input[value="codex"]').check();
  await page.locator('.connect-form input[value="kimi"]').check();
  await expect(page.locator('.connect-form input:checked')).toHaveCount(1);
  await expect(page.locator('.connect-form input[value="kimi"]')).toBeChecked();
  await expect(page.locator('.connect-form input[value="codex"]')).not.toBeChecked();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#device-code')).toBeVisible();
  await expect(page.locator('#verification-site')).toHaveAttribute('href','https://www.kimi.ai/activate');
  expect(postCount).toBe(1);
  await expect(page.locator('#provider-actions .ghost')).toBeVisible();
});
