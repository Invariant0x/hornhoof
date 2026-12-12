const {test,expect}=require('./launch-fixture.cjs');

test.beforeEach(async({page,companyURL})=>{
  await page.goto(companyURL);
  await page.locator('#create').click();
  await page.locator('#next').click();
  await expect(page.locator('#name-step')).toBeVisible();
});

test('a company can use 80 Unicode code points without silent truncation',async({page,companyURL,request})=>{
  const eightyOneAscii='A'.repeat(81);
  await page.locator('#company-name').fill(eightyOneAscii);
  await page.locator('#name-step button').click();
  await expect(page.locator('#company-name')).toBeFocused();
  expect(await page.locator('#company-name').evaluate(el=>el.validity.customError)).toBe(true);

  const eightyGlobes='\u{1F30D}'.repeat(80);
  await page.locator('#company-name').fill(eightyGlobes);
  await expect(page.locator('#company-name')).toHaveValue(eightyGlobes);
  await page.locator('#name-step button').click();
  await expect(page.locator('#types-step')).toBeVisible();
  await page.locator('#types-step button').click();
  await page.locator('#finish').click();
  await expect(page.locator('#company-title')).toHaveText(eightyGlobes);
  const {company}=await (await request.get(companyURL+'api/company')).json();
  expect(company.name).toBe(eightyGlobes);
});

test('a private draft stays private across reloads with a retained template',async({page,companyURL,request})=>{
  let writes=0,checks=0;
  await page.route('**/api/company/access',route=>{
    writes++;
    return route.fulfill({status:503});
  });
  await page.route('**/api/link-name?*',route=>{
    checks++;
    return route.fulfill({json:{free:true}});
  });
  await page.locator('#company-name').fill('North Test Co');
  await page.locator('#share-company').check();
  await page.locator('#share-name').fill('north-test');
  await page.locator('#owner-email').fill('owner@example.test');

  const password=page.locator('#owner-password');
  await password.fill('д'.repeat(40));
  await page.locator('#name-step button').click();
  await expect(password).toBeFocused();
  expect(checks).toBe(0);

  const validPassword='д'.repeat(36);
  await page.locator('#owner-password').fill(validPassword);
  await page.locator('#name-step button').click();
  await expect(page.locator('#types-step')).toBeVisible();

  await page.locator('#template-grid label:has(input[value="startup"])').click();
  await page.locator('#types-step button').click();
  await expect(page.locator('#finish')).toBeVisible();
  await page.reload();
  await expect(page.locator('#name-step')).toBeVisible();
  await expect(page.locator('#share-company')).toBeChecked();
  await expect(page.locator('#share-name')).toHaveValue('north-test');
  await expect(page.locator('#owner-password')).toHaveValue('');

  const stored=await page.evaluate(()=>JSON.stringify([localStorage,sessionStorage]));
  expect(stored).not.toContain(validPassword);
  expect(stored).not.toContain('owner@example.test');
  await page.locator('#share-company').uncheck();
  await page.reload();
  await expect(page.locator('#share-company')).not.toBeChecked();
  await page.locator('#name-step button').click();
  await expect(page.locator('#template-grid input:checked')).toHaveValue('startup');
  await page.locator('#types-step button').click();
  await page.locator('#finish').click();
  await expect(page.locator('#scene-step')).toBeVisible();
  expect((await (await request.get(companyURL+'api/company')).json()).company.template).toBe('startup');
  expect(writes).toBe(0);
});
